use super::*;
use crate::{hosted_recorder::HostedRecorder, storage::practice::PracticeBackend};
use domain_store::OtherDevices;
use hocket_project::{media::MediaStore, project_store::ProjectStore};
use woodshed_core::{loop_capture::TakeTiming, loop_plan::LoopSegmentId, storage::SessionStore};

fn seed(mere: &SyntheticMere, samples: &[f32]) {
    publish(mere, working(score()));
    let store = SessionStore::new(
        PracticeBackend::open(muniment::MemoryBackend::new(), mere.clone()).unwrap(),
    );
    let mut practice = reopen(mere);
    let mut recorder = HostedRecorder::default();
    let id = LoopSegmentId {
        set: practice.working_sets.active_id,
        card: practice.set.cards[0].id,
    };
    for sample in samples {
        let timing = TakeTiming {
            bpm: 120.0,
            beats: 4,
            bars: 1,
            seconds: None,
            clock: None,
        };
        recorder
            .accept_take(id, "Test", &vec![*sample; 16_000], 8_000, timing, 10)
            .unwrap();
    }
    let ops = recorder
        .plan_commit(store.backend(), &Default::default())
        .unwrap();
    practice.recorder_links = recorder.links().clone();
    store
        .try_save_batch(&practice.into_local_checkpoint().unwrap(), ops)
        .unwrap();
}

fn opened(mere: &SyntheticMere) -> HostedRecorder {
    let backend = PracticeBackend::open(muniment::MemoryBackend::new(), mere.clone()).unwrap();
    let receiver = backend.practice();
    assert!(receiver.waiting().unwrap());
    receiver.admit(&mut || Ok(())).unwrap();
    let recorder = HostedRecorder::open(&backend, reopen(mere).recorder_links).unwrap();
    assert!(recorder.unavailable_media().is_empty());
    recorder
}

#[test]
fn attaching_one_to_fresh_cards_reopens_and_exports_the_chosen_audio_only() {
    let libraries = fixture(score());
    seed(&libraries.source, &[0.0, 0.25]);
    seed(&libraries.destination, &[0.125]);
    let previous = opened(&libraries.destination);
    let source = libraries.source.head();
    let before = libraries.destination.head();
    let key = key(&libraries);
    let review = libraries.plan(&OWNER, &key, &[]).unwrap();
    assert!(review.selected.is_empty());
    assert_eq!(review.optional.len(), 2);
    let selected = libraries
        .plan(&OWNER, &key, &[review.optional[0].key.clone()])
        .unwrap();
    assert_ne!(selected.version, review.version);
    assert!(
        selected
            .required
            .iter()
            .any(|row| row.contains("inactive on the copied Cards"))
    );
    let refusal = libraries.install(&OWNER, &selected, Arc::new(|| Err("withdrawn".into())));
    assert_eq!(refusal.unwrap_err(), "withdrawn");
    assert_eq!(libraries.destination.head(), before);
    let saved = libraries
        .install(&OWNER, &selected, Arc::new(|| Ok(())))
        .unwrap();
    let after = libraries.destination.head();
    let copied = copies::entries(&after)
        .unwrap()
        .into_iter()
        .find(|entry| entry.key == saved.key)
        .unwrap();
    let mut reopened = opened(&libraries.destination);
    assert_eq!(libraries.source.head(), source);
    assert_eq!(reopened.links().active, previous.links().active);
    assert_eq!(reopened.links().links.len(), 2);
    let link = &reopened.links().links[1];
    assert_eq!(link.id.set, copied.working.unwrap());
    assert_eq!(link.id.card, copied.set.cards[0].id);
    assert!(reopened.active(link.id).is_none());
    assert_eq!(reopened.purgeable(), 1);
    assert_eq!(reopened.media().len(), 2);
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("takes.hock");
    reopened.export_hock(&path).unwrap();
    let store = ProjectStore::new(muniment::ZipBackend::open(&path).unwrap());
    let imported = pollster::block_on(store.load()).unwrap();
    assert!(imported.missing_media.is_empty());
    let reference = imported.bundle.session.phrases[&link.phrase].media;
    assert_eq!(
        imported.media.get(&reference).unwrap().samples,
        vec![0.0; 16_000]
    );
    reopened.purge(1);
    assert_eq!(reopened.purgeable(), 0);
    assert_eq!(reopened.media().len(), 1);
    assert_eq!(reopened.links().active, previous.links().active);
}

#[test]
fn saved_snapshot_does_not_inherit_its_source_working_sets_takes() {
    let libraries = fixture(score());
    seed(&libraries.source, &[0.25]);
    let mut session = reopen(&libraries.source);
    session.retained_sets.save_snapshot_from(
        &session.set,
        "Snapshot",
        session.working_sets.active_id,
    );
    let check = session.into_local_checkpoint().unwrap();
    let saved = records::save(&libraries.source.head(), Slot::Session, &check).unwrap();
    publish(&libraries.source, saved.records);
    let entries = libraries.catalog(&OWNER).unwrap();
    let working = entries
        .iter()
        .find(|e| e.key.starts_with("working-set/"))
        .unwrap();
    let saved = entries
        .iter()
        .find(|e| e.key.starts_with("saved-set/"))
        .unwrap();
    let take = libraries
        .plan(&OWNER, &working.key, &[])
        .unwrap()
        .optional
        .remove(0);
    let plan = libraries.plan(&OWNER, &saved.key, &[]).unwrap();
    assert!(plan.optional.is_empty());
    assert!(libraries.plan(&OWNER, &saved.key, &[take.key]).is_err());
    libraries
        .install(&OWNER, &plan, Arc::new(|| Ok(())))
        .unwrap();
    assert!(reopen(&libraries.destination).recorder_links.is_empty());
    assert_eq!(
        music_records::recording::media(&libraries.destination.head()).count(),
        0
    );
}

#[test]
fn a_missing_companion_is_named_but_only_blocks_its_selected_take() {
    let libraries = fixture(score());
    seed(&libraries.source, &[0.25]);
    let mut from = libraries.source.head();
    from.0.retain(|key, _| !key.starts_with("recording-media/"));
    publish(&libraries.source, from);
    let entry = libraries.catalog(&OWNER).unwrap().remove(0);
    assert!(entry.title.contains("Card 1 take 1"));
    let review = libraries.plan(&OWNER, &entry.key, &[]).unwrap();
    let reason = libraries
        .plan(&OWNER, &entry.key, &[review.optional[0].key.clone()])
        .unwrap_err();
    assert!(reason.contains("Card 1") && reason.contains("Take 1"));
    libraries
        .install(&OWNER, &review, Arc::new(|| Ok(())))
        .unwrap();
    assert!(reopen(&libraries.destination).recorder_links.is_empty());
}
