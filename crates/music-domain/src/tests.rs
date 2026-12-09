use super::*;
use capture::{LoopCaptureCodec, LoopCaptureManifest, LoopCaptureRef, LoopSegmentId};
use woodshedding::{
    identity::CardId,
    rehearsal::{Card, LoopMode, Material},
};

fn riff() -> Set {
    Set::from_cards(
        [Card {
            id: CardId::UNASSIGNED,
            label: "Turnaround".into(),
            material: Material::Riff {
                name: "Turnaround".into(),
            },
            setting: Default::default(),
            touch: Default::default(),
            timing: Default::default(),
            from: None,
            guitar_setup: None,
        }],
        LoopMode::Off,
    )
}

struct Records {
    working: working_sets::WorkingSets,
    set: Set,
    retained: retained_sets::RetainedSets,
    captures: LoopCaptureManifest,
    take_links: capture::TakeLinks,
}

impl Records {
    fn new() -> Self {
        let working = working_sets::WorkingSets::default();
        let set = riff();
        let mut retained = retained_sets::RetainedSets::default();
        retained.save_snapshot_from(&set, "Saved riff", working.active_id);
        let captures = capture(working.active_id, set.cards[0].id);
        Self {
            working,
            set,
            retained,
            captures,
            take_links: Default::default(),
        }
    }

    fn candidate(&self) -> WoodshedCandidate<'_> {
        WoodshedCandidate {
            active: &self.set,
            working: &self.working,
            retained: &self.retained,
            looper_source: Some(self.working.active_id),
            song_bars: vec![BarId::fresh()],
            captures: &self.captures,
            take_links: &self.take_links,
            audio_pack: None,
        }
    }
}

fn capture(owner: WorkingSetId, card: CardId) -> LoopCaptureManifest {
    LoopCaptureManifest {
        namespace: Some("ab".repeat(16)),
        takes: vec![LoopCaptureRef {
            id: LoopSegmentId { set: owner, card },
            bpm: 120.,
            beats: 4,
            bars: 1,
            sample_rate: 8_000,
            frames: 16_000,
            digest: "cd".repeat(32),
            codec: LoopCaptureCodec::RawF32V1,
            clock: Some(capture::PER_BEAT_CLOCK.into()),
            seconds: None,
        }],
        ..Default::default()
    }
}

#[test]
fn joint_snapshot_validates_both_product_owners_and_retained_occurrences() {
    let records = Records::new();
    let woodshed = records.candidate();
    let mut project = ProjectBundle::new(
        hocket_model::Session::new_default(),
        hocket_model::History::new(),
    );
    validate_candidate(Some(&woodshed), std::slice::from_ref(&project)).unwrap();
    project.history.head = hocket_model::NodeId::new();
    assert!(
        validate_candidate(Some(&woodshed), &[project])
            .unwrap_err()
            .contains("history")
    );
}

#[test]
fn historical_source_and_take_survive_removal_without_rebinding() {
    let mut records = Records::new();
    let historical = WorkingSetId::fresh();
    records.captures.takes[0].id.set = historical;
    records.captures.takes[0].codec = LoopCaptureCodec::Unsupported("future-codec".into());
    records.retained.entries[0].source_working_set_id = Some(historical);
    validate_candidate(Some(&records.candidate()), &[]).unwrap();
    assert_eq!(records.captures.takes[0].id.set, historical);
    assert!(records.captures.takes[0].validate_header(&[]).is_err());
    records.captures.takes[0].clock = Some("future-clock".into());
    validate_checkpoint(&records.candidate()).unwrap();
    assert!(
        validate_candidate(Some(&records.candidate()), &[])
            .unwrap_err()
            .contains("clock policy")
    );
}

#[test]
fn missing_duplicate_and_over_budget_records_are_refused_without_repair() {
    let mut records = Records::new();
    let mut woodshed = records.candidate();
    woodshed.song_bars.push(woodshed.song_bars[0]);
    assert!(
        validate_candidate(Some(&woodshed), &[])
            .unwrap_err()
            .contains("bar identity")
    );
    records.working.inactive.push(working_sets::WorkingSet {
        id: records.working.active_id,
        name: "Duplicate".into(),
        set: Set::default(),
    });
    assert!(
        validate_candidate(Some(&records.candidate()), &[])
            .unwrap_err()
            .contains("working Set identity")
    );
    records.working.inactive.pop();
    records.retained.entries[0].source_working_set_id = Some(WorkingSetId::UNASSIGNED);
    assert!(
        validate_candidate(Some(&records.candidate()), &[])
            .unwrap_err()
            .contains("source working Set")
    );
    records.retained.entries[0].source_working_set_id = None;
    records.captures.takes[0].frames = capture::MAX_CAPTURE_FRAMES + 1;
    assert!(
        validate_candidate(Some(&records.candidate()), &[])
            .unwrap_err()
            .contains("frame budget")
    );
}

#[test]
fn repeated_occurrences_fail_in_either_store_before_any_card_is_changed() {
    let mut records = Records::new();
    let first = records.set.cards[0].clone();
    records.set.cards.push(first.clone());
    for result in [
        validate_checkpoint(&records.candidate()),
        validate_candidate(Some(&records.candidate()), &[]),
    ] {
        assert!(result.unwrap_err().contains("Duplicate Card identity"));
    }
    assert_eq!(records.set.cards[0].id, first.id);
    assert_eq!(records.set.cards[1].id, first.id);
}

#[test]
fn companion_header_is_checked_without_fetching_or_decoding_samples() {
    let owner = WorkingSetId::fresh();
    let mut take = capture(owner, CardId::fresh()).takes.remove(0);
    let mut bytes = Vec::new();
    bytes.extend_from_slice(capture::PCM_MAGIC);
    bytes.extend_from_slice(&capture::PCM_VERSION.to_le_bytes());
    bytes.extend_from_slice(&take.sample_rate.to_le_bytes());
    bytes.extend_from_slice(&(take.frames as u64).to_le_bytes());
    bytes.resize(capture::PCM_HEADER_BYTES + take.frames * 4, 0);
    take.validate_header(&bytes).unwrap();
    assert!(take.validate_header(&bytes[..bytes.len() - 1]).is_err());
    bytes[16..24].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(take.validate_header(&bytes).is_err());
    take.codec = LoopCaptureCodec::WavpackF32V1;
    bytes[0..8].copy_from_slice(capture::WAVPACK_MAGIC);
    bytes[16..24].copy_from_slice(&(take.frames as u64).to_le_bytes());
    assert!(take.validate_header(&bytes).is_err());
    take.validate_header(&bytes[..capture::PCM_HEADER_BYTES + 1])
        .unwrap();
}
