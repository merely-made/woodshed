//! The persisted session document: what survives a restart, and its decoder.

use serde::{Deserialize, Serialize};

use crate::arpeggio::ArpeggioDirection;
use crate::guitar_links::GuitarLinks;
use crate::loop_capture::LoopCaptureManifest;
use crate::saved_arrangements::SessionSet;
use crate::settings::AppSettings;
use crate::{Lens, StageState};

/// The top-level product section. Legacy Practice and Song values migrate at
/// deserialization into Stage and Looper respectively.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AppSection {
    #[default]
    #[serde(alias = "Practice")]
    Stage,
    Rehearsal,
    #[serde(alias = "Song")]
    Looper,
    /// The guitar remote: Ringdown's shared screens (GUI plan R3).
    Guitar,
    Tools,
    Settings,
}

impl AppSection {
    pub const ALL: [AppSection; 6] = [
        AppSection::Stage,
        AppSection::Rehearsal,
        AppSection::Looper,
        AppSection::Guitar,
        AppSection::Tools,
        AppSection::Settings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AppSection::Stage => "Stage",
            AppSection::Rehearsal => "Rehearsal",
            AppSection::Looper => "Looper",
            AppSection::Guitar => "Guitar",
            AppSection::Tools => "Tools",
            AppSection::Settings => "Settings",
        }
    }
}

/// The assembled practice state used by live views and flat file exchange.
/// Local saves partition it into an authored music record and its device
/// presentation. Application preferences use their own checkpoint.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedSession {
    /// Exact kit assets and the editable sequencer pattern, not an installation path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_pack: Option<audio_packs::PackSelection>,
    #[serde(alias = "tab")]
    pub section: AppSection,
    pub lens: Lens,
    pub root_idx: usize,
    pub scale_idx: usize,
    pub chord_idx: usize,
    pub arpeggio_idx: usize,
    pub arpeggio_position_idx: usize,
    pub arpeggio_direction: ArpeggioDirection,
    pub arpeggio_inversion: u8,
    pub progression_idx: Option<usize>,
    pub progression_expanded: usize,
    pub exercise_idx: usize,
    pub exercise_starting_fret: u8,
    /// The rehearsal set (cards + cursor + loop mode).
    pub set: woodshedding::rehearsal::Set,
    /// Explicit retained instruction snapshots, distinct from the working Set.
    pub retained_sets: crate::retained_sets::RetainedSets,
    #[serde(default = "crate::working_sets::WorkingSets::legacy")]
    pub working_sets: crate::working_sets::WorkingSets,
    pub catalog_explorations: crate::catalog_explorations::CatalogExplorations,
    /// Authored nearby catalog material, separate from view presentation.
    pub musical_context: crate::musical_context::MusicalContext,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_exploration: Option<crate::catalog_explorations::CatalogExplorationState>,
    /// The song lane: bars + song-level flags.
    pub song: crate::song::SongDoc,
    /// Source selection and explicit clock; derived plans are transient.
    /// Absent on legacy saves, which retain their backing song.
    #[serde(
        default,
        skip_serializing_if = "crate::loop_plan::LooperConfig::is_default"
    )]
    pub looper: crate::loop_plan::LooperConfig,
    /// Owner-qualified Set takes whose exact PCM lives in companion blobs.
    /// Missing/corrupt references remain authored data until explicitly cleared.
    #[serde(default, skip_serializing_if = "LoopCaptureManifest::is_empty")]
    pub loop_captures: LoopCaptureManifest,
    /// Links from Cards to takes owned by the hosted Hocket session, plus
    /// Woodshed's timing and the active take per Card. Legacy `loop_captures`
    /// entries migrate here on open and that manifest shrinks to empty.
    #[serde(default, skip_serializing_if = "crate::loop_capture::TakeLinks::is_empty")]
    pub recorder_links: crate::loop_capture::TakeLinks,
    /// Session-local links from Card occurrences to this machine's setups.
    #[serde(default, skip_serializing_if = "GuitarLinks::is_empty")]
    pub guitar_links: GuitarLinks,
    /// Typed catalog engagement used by Related ranking and future history
    /// views. Defaults empty for sessions written before the field existed.
    pub practice_history: crate::history::PracticeHistory,
    /// Provenance of accepted practice suggestions. Replay bytes live in sealed companions.
    #[serde(default, skip_serializing_if = "crate::suggestions::SuggestionLedger::is_empty")]
    pub suggestions: crate::suggestions::SuggestionLedger,
    /// Desktop-host workspace presentation policy, encoded by Woodshed's view
    /// layer. The portable core retains these opaque bytes in the existing
    /// session slot without learning the shared Workbench schema.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_json: Option<String>,
    /// Woodshed-owned contextual route history. The core preserves this opaque
    /// payload so the view layer can validate durable owner and Card ids.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_navigation_json: Option<String>,
    /// Shared relational recipe snapshot plus its bounded disclosed evidence.
    /// An embedding validates this payload through the shared compiler when
    /// mounting it. Persistence retains the opaque bytes beside the owner's
    /// Sets and does not acquire any foreign source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relationship_reading_json: Option<String>,
    /// View-owned Overview camera, arrangement and presentation roles. This payload
    /// cannot mutate the retained musical material.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overview_presentation_json: Option<String>,
    /// Session-owned personal relation assertions. The journal, not a cached
    /// graph projection, is the authority for retained assertion lifecycle.
    /// Missing in legacy sessions; the trusted host assigns and persists a
    /// source UUID before enabling personal relation writes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal_relations: Option<crate::personal_relations::PersistedPersonalRelationJournal>,
}

impl Default for PersistedSession {
    fn default() -> Self {
        Self::capture(
            &StageState::new(),
            AppSection::Stage,
            &woodshedding::rehearsal::Set::default(),
            &crate::song::SongDoc::default(),
            &crate::history::PracticeHistory::default(),
        )
    }
}

impl PersistedSession {
    /// Validate the full music snapshot at the authored-record boundary. Local
    /// recovery may still display an unavailable optional take for repair.
    pub fn validate_music_candidate(
        &self,
        projects: &[music_domain::ProjectBundle],
    ) -> Result<(), String> {
        music_domain::validate_candidate(Some(&self.music_candidate()), projects)
    }

    pub fn validate_music_checkpoint(&self) -> Result<(), String> {
        music_domain::validate_checkpoint(&self.music_candidate())
    }

    pub(crate) fn music_candidate(&self) -> music_domain::WoodshedCandidate<'_> {
        let looper_source = match self.looper.source {
            crate::loop_plan::LooperSource::SavedSong => None,
            crate::loop_plan::LooperSource::Set(id) => Some(id),
        };
        music_domain::WoodshedCandidate {
            active: &self.set,
            working: &self.working_sets,
            retained: &self.retained_sets,
            looper_source,
            song_bars: self.song.bars.iter().map(|bar| bar.id).collect(),
            captures: &self.loop_captures,
            take_links: &self.recorder_links,
            audio_pack: self.audio_pack.as_ref(),
        }
    }

    /// Prune links to removed Cards from the save snapshot, not the live table.
    pub fn retain_guitar_links(&mut self) {
        if self.guitar_links.is_empty() {
            return;
        }
        let active = (SessionSet::Working(self.working_sets.active_id), &self.set);
        let inactive = self
            .working_sets
            .inactive
            .iter()
            .map(|entry| (SessionSet::Working(entry.id), &entry.set));
        let retained = self
            .retained_sets
            .entries
            .iter()
            .map(|entry| (SessionSet::Retained(entry.id), &entry.set));
        let live: std::collections::BTreeSet<_> = std::iter::once(active)
            .chain(inactive)
            .chain(retained)
            .flat_map(|(owner, set)| set.cards.iter().map(move |card| (owner, card.id)))
            .collect();
        self.guitar_links = self
            .guitar_links
            .retained(|owner, id| live.contains(&(owner, id)));
    }

    /// Snapshot the persistable subset of the app state.
    pub fn capture(
        stage: &StageState,
        section: AppSection,
        set: &woodshedding::rehearsal::Set,
        song: &crate::song::SongDoc,
        practice_history: &crate::history::PracticeHistory,
    ) -> Self {
        Self {
            set: set.clone(),
            retained_sets: crate::retained_sets::RetainedSets::default(),
            working_sets: crate::working_sets::WorkingSets::default(),
            catalog_explorations: crate::catalog_explorations::CatalogExplorations::default(),
            musical_context: crate::musical_context::MusicalContext::default(),
            active_exploration: None,
            song: song.clone(),
            audio_pack: None,
            looper: crate::loop_plan::LooperConfig::default(),
            loop_captures: LoopCaptureManifest::default(),
            recorder_links: Default::default(),
            guitar_links: Default::default(),
            practice_history: practice_history.clone(),
            suggestions: Default::default(),
            workspace_json: None,
            scope_navigation_json: None,
            relationship_reading_json: None,
            overview_presentation_json: None,
            personal_relations: None,
            section,
            lens: stage.lens,
            root_idx: stage.root_idx,
            scale_idx: stage.scale_idx,
            chord_idx: stage.chord_idx,
            arpeggio_idx: stage.arpeggio_idx,
            arpeggio_position_idx: stage.arpeggio_position_idx,
            arpeggio_direction: stage.arpeggio_direction,
            arpeggio_inversion: stage.arpeggio_inversion,
            progression_idx: stage.progression_idx,
            progression_expanded: stage.progression_expanded,
            exercise_idx: stage.exercise_idx,
            exercise_starting_fret: stage.exercise_starting_fret,
        }
    }

    /// Restore the persisted subset onto a fresh state. Indices route
    /// through the clamping setters so a session written against a larger
    /// future catalog degrades instead of panicking.
    pub fn restore(&self, stage: &mut StageState, settings: &AppSettings) {
        stage.set_lens(self.lens);
        stage.set_tuning(settings.tuning.tuning_idx);
        stage.set_root(self.root_idx);
        stage.select_scale(self.scale_idx);
        stage.select_chord(self.chord_idx);
        stage.select_arpeggio(self.arpeggio_idx);
        stage.arpeggio_position_idx = self.arpeggio_position_idx;
        stage.arpeggio_direction = self.arpeggio_direction;
        stage.arpeggio_inversion = self.arpeggio_inversion;
        if let Some(i) = self.progression_idx {
            stage.select_progression(i);
            stage.progression_expand(self.progression_expanded);
        }
        stage.select_exercise(self.exercise_idx);
        stage.exercise_starting_fret = self.exercise_starting_fret;
    }
}

/// A split checkpoint or flat exchange yields an assembled session. Old
/// combined files may also carry settings for the host's separate slot.
#[derive(Debug)]
pub struct SessionLoad {
    pub session: PersistedSession,
    pub legacy_settings: Option<AppSettings>,
}

/// Decode the current session format and detect the pre-C5 flattened settings
/// payload without making those fields part of the new session type.
pub fn decode_session(contents: &str) -> Result<SessionLoad, serde_json::Error> {
    let mut value: serde_json::Value = serde_json::from_str(contents)?;
    if value.get("woodshed_checkpoint").is_some() {
        let session = super::partition::local_session(value)
            .map_err(<serde_json::Error as serde::de::Error>::custom)?;
        return Ok(SessionLoad {
            session,
            legacy_settings: None,
        });
    }
    super::legacy_card_links::import(&mut value)?;
    let mut session: PersistedSession = serde_json::from_value(value.clone())?;
    session.song.admit_bar_ids().map_err(<serde_json::Error as serde::de::Error>::custom)?;
    if let Some(pack) = &session.audio_pack {
        pack.validate()
            .map_err(|e| <serde_json::Error as serde::de::Error>::custom(e.to_string()))?;
    }
    // Retained snapshots preserve source Card IDs, and legacy owners can share
    // counter values. Within one Set, ambiguity is a decode error
    // so the host retains/quarantines the original instead of adopting it.
    let admit = |set: &mut woodshedding::rehearsal::Set, owner: String| {
        set.admit_card_ids().map_err(|error| {
            <serde_json::Error as serde::de::Error>::custom(format!("{owner}: {error}"))
        })
    };
    admit(
        &mut session.set,
        format!("Active working Set {}", session.working_sets.active_id.0),
    )?;
    for entry in &mut session.working_sets.inactive {
        admit(
            &mut entry.set,
            format!("Inactive working Set {}", entry.id.0),
        )?;
    }
    for entry in &mut session.retained_sets.entries {
        admit(&mut entry.set, format!("Retained saved Set {}", entry.id.0))?;
    }
    let has_legacy_settings = [
        "theme",
        "tuning_idx",
        "bpm",
        "settings_page",
        "reduce_motion",
        "board_layout",
        "show_set_sequence_edges",
    ]
    .iter()
    .any(|key| value.get(key).is_some());
    let legacy_settings = has_legacy_settings
        .then(|| serde_json::from_value(value))
        .transpose()?;
    Ok(SessionLoad {
        session,
        legacy_settings,
    })
}
