//! Set-owned musical arrangements. Retention is independent of the optional
//! scene exporter and of the live Stage's navigation or graph presentation.
use crate::{StageState, storage::PersistedSession};
use music_domain::arrangement::validate_alignment;
use serde::{Deserialize, Serialize};
use woodshedding::{
    rehearsal::{
        Set,
        arrangement::{ProgressionArrangement, SavedProgressionArrangement},
    },
    tuning::Tuning,
};

/// A working Set and a retained snapshot own distinct occurrences.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionSet {
    Working(crate::working_sets::WorkingSetId),
    Retained(crate::retained_sets::SavedSetId),
}
impl SessionSet {
    pub fn get(self, session: &PersistedSession) -> Option<&Set> {
        match self {
            Self::Working(id) => session.working_sets.get(id, &session.set),
            Self::Retained(id) => session.retained_sets.get(id).map(|s| &s.set),
        }
    }
    /// Retained snapshots can be read/exported; author on a working copy.
    pub fn working_mut(self, session: &mut PersistedSession) -> Option<&mut Set> {
        match self {
            Self::Working(id) => session.working_sets.get_mut(id, &mut session.set),
            Self::Retained(_) => None,
        }
    }
}

/// Explicitly author or replace this Set's alignment. Failed validation leaves
/// the previous attachment and the Set's instructions unchanged.
pub fn save_progression_arrangement(
    stage: &StageState,
    set: &mut Set,
    alignment: ProgressionArrangement,
) -> Result<(), String> {
    let progression = stage
        .progression_idx
        .and_then(|i| stage.progressions().get(i))
        .ok_or("Select a progression before saving its arrangement")?;
    let tuning = stage.tuning();
    let saved = SavedProgressionArrangement {
        version: 1,
        progression: progression.name.into(),
        roles: progression.roles.to_vec(),
        root_pc: stage.root().pitch_class(),
        instrument: tuning.instrument.to_string(),
        tuning: tuning.name.into(),
        open_midi: tuning.strings.iter().map(|p| p.midi()).collect(),
        fret_start: stage.fret_start,
        fret_end: stage.fret_count,
        alignment,
    };
    validate_alignment(set, &saved)?;
    set.progression_arrangement = Some(saved);
    Ok(())
}

/// Re-resolve names and compare exact roles and tuning pitches. A changed or
/// unavailable catalog leaves the authored attachment intact and refuses export.
/// Live Stage selection and application settings cannot retarget this reading.
pub fn saved_arrangement_stage(set: &Set) -> Result<StageState, String> {
    let saved = set
        .progression_arrangement
        .as_ref()
        .ok_or("This Set has no saved progression arrangement")?;
    validate_alignment(set, saved)?;
    let mut stage = StageState::new();
    let progression = stage
        .progressions()
        .iter()
        .position(|p| p.name == saved.progression)
        .ok_or("Saved progression is unavailable; attachment retained for repair")?;
    if stage.progressions()[progression].roles != saved.roles {
        return Err(
            "Saved progression roles have changed; explicit realignment is required".into(),
        );
    }
    let tuning_index = crate::tunings()
        .iter()
        .position(|t| t.name == saved.tuning && t.instrument.to_string() == saved.instrument)
        .ok_or("Saved instrument/tuning is unavailable; attachment retained for repair")?;
    let tuning = Tuning::from_spec(&crate::tunings()[tuning_index]);
    if tuning.strings.iter().map(|p| p.midi()).collect::<Vec<_>>() != saved.open_midi {
        return Err("Saved tuning pitches have changed; explicit setup review is required".into());
    }
    stage.set_tuning(tuning_index);
    stage.set_root(usize::from((saved.root_pc + 3) % 12));
    stage.select_progression(progression);
    stage.fret_start = saved.fret_start;
    stage.fret_count = saved.fret_end;
    Ok(stage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use woodshedding::rehearsal::arrangement::{CardAlignment, Placement, Span};
    fn arranged_set() -> (StageState, Set) {
        let mut stage = StageState::new();
        stage.select_progression(
            stage
                .progressions()
                .iter()
                .position(|p| p.name == "ii-V-I (Jazz)")
                .unwrap(),
        );
        let mut set = Set::default();
        set.push(stage.card_from_lens().unwrap());
        let a = ProgressionArrangement {
            name: "Portable Set attachment".into(),
            extent: 24,
            role_spans: (0..3)
                .map(|i| Span {
                    start: i * 8,
                    length: 8,
                })
                .collect(),
            cards: vec![CardAlignment {
                card: set.cards[0].id,
                role: Some(0),
                placement: Some(Placement {
                    lane: 0,
                    span: Span {
                        start: 0,
                        length: 8,
                    },
                }),
            }],
            rests: vec![],
            time_signatures: vec![],
            bar_groups: vec![],
        };
        save_progression_arrangement(&stage, &mut set, a).unwrap();
        (stage, set)
    }

    #[test]
    fn retained_alignment_is_available_without_scene_feature() {
        let (stage, set) = arranged_set();
        let bytes = serde_json::to_vec(&set).unwrap();
        let reopened: Set = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            set.progression_arrangement,
            reopened.progression_arrangement
        );
        assert_eq!(
            saved_arrangement_stage(&reopened).unwrap().root_name(),
            stage.root_name()
        );
    }

    #[test]
    fn deleted_occurrence_reopens_with_its_original_alignment_take_and_snapshot_provenance() {
        use crate::loop_capture::{LoopCaptureCodec, LoopCaptureRef};
        use crate::loop_plan::LoopSegmentId;
        use crate::storage::{SessionStore, decode_session};
        use crate::working_sets::WorkingSetId;

        let (_, set) = arranged_set();
        let mut session = PersistedSession {
            set,
            ..Default::default()
        };
        let card = session.set.cards[0].id;
        let owner = session.working_sets.active_id;
        let historical = WorkingSetId::fresh();
        session
            .retained_sets
            .save_snapshot_from(&session.set, "Before removal", historical);
        session.loop_captures.namespace = Some("ab".repeat(16));
        session.loop_captures.takes.push(LoopCaptureRef {
            id: LoopSegmentId { set: owner, card },
            bpm: 120.,
            beats: 4,
            bars: 1,
            sample_rate: 8_000,
            frames: 16_000,
            digest: "cd".repeat(32),
            codec: LoopCaptureCodec::Unsupported("unavailable-future-codec".into()),
            clock: None,
            seconds: None,
        });
        session.set.remove(0);
        session.validate_music_candidate(&[]).unwrap();
        // A local Looper can display an unavailable selection until the
        // player chooses another source. A newly admitted domain cannot.
        session.looper.source = crate::loop_plan::LooperSource::Set(historical);
        assert!(session.validate_music_candidate(&[]).is_err());
        let store = SessionStore::new(muniment::MemoryBackend::default());
        store
            .try_save(&session.into_local_checkpoint().unwrap())
            .unwrap();
        let reopened = decode_session(&store.try_load().unwrap().unwrap())
            .unwrap()
            .session;
        assert!(reopened.set.cards.is_empty());
        assert_eq!(
            reopened.looper.source,
            crate::loop_plan::LooperSource::Set(historical)
        );
        assert!(
            saved_arrangement_stage(&reopened.set)
                .err()
                .unwrap()
                .contains("is missing")
        );
        assert_eq!(
            reopened
                .set
                .progression_arrangement
                .unwrap()
                .alignment
                .cards[0]
                .card,
            card
        );
        let take = &reopened.loop_captures.takes[0];
        assert_eq!(take.id, LoopSegmentId { set: owner, card });
        assert!(
            matches!(&take.codec, LoopCaptureCodec::Unsupported(name) if name == "unavailable-future-codec")
        );
        assert_eq!(
            reopened.retained_sets.entries[0].source_working_set_id,
            Some(historical)
        );
    }
}
