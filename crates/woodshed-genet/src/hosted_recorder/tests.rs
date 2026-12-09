use super::*;
use muniment::MemoryBackend;
use woodshed_core::loop_capture::PER_BEAT_CLOCK;
use woodshedding::identity::{CardId, WorkingSetId};

fn card(n: u128) -> LoopSegmentId {
    LoopSegmentId {
        set: WorkingSetId(1),
        card: CardId(n),
    }
}

fn timing() -> TakeTiming {
    TakeTiming {
        bpm: 120.0,
        beats: 4,
        bars: 1,
        seconds: None,
        clock: Some(PER_BEAT_CLOCK.into()),
    }
}

fn tone(value: f32, frames: usize) -> Vec<f32> {
    vec![value; frames]
}

/// Apply a planned commit to `backend` as one batch, like the host does.
fn commit(recorder: &HostedRecorder, backend: &MemoryBackend) {
    let ops = recorder.plan_commit(backend, &BTreeMap::new()).unwrap();
    pollster::block_on(backend.apply(&ops)).unwrap();
}

#[test]
fn prefixed_backend_keeps_to_its_prefix() {
    let inner = MemoryBackend::new();
    pollster::block_on(inner.put("session", b"woodshed")).unwrap();
    pollster::block_on(inner.put("media/outside.wv", b"other")).unwrap();
    let prefixed = Prefixed::new(&inner, "hocket/a/".into());
    pollster::block_on(prefixed.put("media/x.wv", b"x")).unwrap();
    pollster::block_on(prefixed.apply(&[
        WriteOp::Put {
            key: "manifest.cbor".into(),
            value: b"m".to_vec(),
        },
        WriteOp::Delete {
            key: "media/outside.wv".into(),
        },
    ]))
    .unwrap();
    let mut listed = pollster::block_on(prefixed.list("")).unwrap();
    listed.sort();
    assert_eq!(listed, vec!["manifest.cbor", "media/x.wv"]);
    assert_eq!(
        pollster::block_on(prefixed.scan("media/", "media0")).unwrap(),
        vec!["media/x.wv"]
    );
    assert_eq!(
        pollster::block_on(inner.get("hocket/a/media/x.wv"))
            .unwrap()
            .unwrap(),
        b"x"
    );
    // The prefixed delete did not reach the unprefixed key.
    assert!(
        pollster::block_on(inner.get("media/outside.wv"))
            .unwrap()
            .is_some()
    );
    assert!(pollster::block_on(inner.get("session")).unwrap().is_some());
    assert_eq!(
        prefixed.prefix_ops(vec![WriteOp::Delete { key: "k".into() }]),
        vec![WriteOp::Delete {
            key: "hocket/a/k".into()
        }]
    );
}

#[test]
fn takes_layer_on_one_track_per_card_and_reopen() {
    let backend = MemoryBackend::new();
    pollster::block_on(backend.put("session", b"woodshed")).unwrap();
    let mut recorder = HostedRecorder::default();
    recorder
        .accept_take(card(1), "Verse", &tone(0.1, 100), 48_000, timing(), 1)
        .unwrap();
    let second = recorder
        .accept_take(card(1), "Verse", &tone(0.2, 100), 48_000, timing(), 2)
        .unwrap();
    let session = &recorder.bundle().session;
    assert_eq!(session.tracks.len(), 1);
    assert_eq!(session.tracks[0].name, "Verse");
    assert_eq!(session.tracks[0].layers.len(), 2);
    assert_eq!(session.tracks[0].playback_mode.active_layer(), Some(1));
    assert_eq!(recorder.links().links.len(), 2);
    assert_eq!(recorder.links().active_phrase(card(1)), Some(second));
    commit(&recorder, &backend);
    assert!(
        pollster::block_on(backend.get("session"))
            .unwrap()
            .is_some()
    );

    let reopened = HostedRecorder::open(&backend, recorder.links().clone()).unwrap();
    let (samples, rate, timing) = reopened.active(card(1)).unwrap();
    assert_eq!(samples, tone(0.2, 100).as_slice());
    assert_eq!((rate, timing.bars), (48_000, 1));
    assert!(reopened.unavailable_media().is_empty());
}

#[test]
fn clear_keeps_audio_and_links_until_purge() {
    let backend = MemoryBackend::new();
    let mut recorder = HostedRecorder::default();
    recorder
        .accept_take(card(1), "Verse", &tone(0.1, 100), 48_000, timing(), 1)
        .unwrap();
    recorder
        .accept_take(card(1), "Verse", &tone(0.2, 100), 48_000, timing(), 2)
        .unwrap();
    recorder
        .accept_take(card(2), "Chorus", &tone(0.3, 100), 48_000, timing(), 3)
        .unwrap();
    recorder.clear(card(2), 4);
    assert!(recorder.active(card(2)).is_none());
    assert!(!recorder.active_unavailable(card(2)));
    let chorus = recorder.bundle().session.tracks[1].clone();
    assert_eq!(chorus.playback_mode.active_layer(), None);
    assert_eq!(chorus.layers.len(), 1);
    assert_eq!(recorder.links().links.len(), 3);
    assert_eq!(recorder.purgeable(), 2);
    commit(&recorder, &backend);
    let media_prefix = format!("{}media/", session_prefix(recorder.links().session));
    let media_keys = |backend: &MemoryBackend| {
        pollster::block_on(backend.list(&media_prefix))
            .unwrap()
            .len()
    };
    assert_eq!(media_keys(&backend), 3);

    let verse_track = recorder.links().links[0].track;
    let before_session = recorder.links().session;
    recorder.purge(5);
    assert_eq!(recorder.links().session, before_session);
    assert_eq!(recorder.bundle().session.id, before_session);
    assert_eq!(recorder.links().links.len(), 1);
    assert_eq!(recorder.links().links[0].track, verse_track);
    assert_eq!(recorder.bundle().session.tracks.len(), 1);
    assert_eq!(recorder.bundle().session.tracks[0].id, verse_track);
    assert_eq!(recorder.media().iter().count(), 1);
    assert_eq!(recorder.purgeable(), 0);
    assert_eq!(
        recorder.active(card(1)).unwrap().0,
        tone(0.2, 100).as_slice()
    );
    commit(&recorder, &backend);
    assert_eq!(media_keys(&backend), 1);
    let reopened = HostedRecorder::open(&backend, recorder.links().clone()).unwrap();
    assert_eq!(
        reopened.bundle().history.nodes.len(),
        recorder.bundle().history.nodes.len()
    );

    // Clearing the last take and purging leaves nothing to keep.
    recorder.clear(card(1), 6);
    recorder.purge(7);
    assert!(recorder.links().is_empty());
    commit(&recorder, &backend);
    assert!(
        pollster::block_on(backend.list("hocket/"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn budget_refuses_new_takes_and_purge_frees_it() {
    let mut recorder = HostedRecorder::default();
    let half = MAX_CAPTURE_FRAMES / 2;
    recorder
        .accept_take(card(1), "Verse", &tone(0.1, half), 48_000, timing(), 1)
        .unwrap();
    recorder
        .accept_take(card(1), "Verse", &tone(0.2, half), 48_000, timing(), 2)
        .unwrap();
    let refused = recorder
        .accept_take(card(1), "Verse", &tone(0.3, 10), 48_000, timing(), 3)
        .unwrap_err();
    assert!(refused.contains("Purge unused takes"), "{refused}");
    assert_eq!(recorder.links().links.len(), 2);
    recorder.purge(4);
    recorder
        .accept_take(card(1), "Verse", &tone(0.3, 10), 48_000, timing(), 5)
        .unwrap();
}

#[test]
fn guitar_loops_take_their_own_track() {
    let backend = MemoryBackend::new();
    let mut recorder = HostedRecorder::default();
    recorder
        .accept_take(card(1), "Verse", &tone(0.1, 100), 48_000, timing(), 1)
        .unwrap();
    let guitar_timing = TakeTiming {
        bpm: 100.0,
        beats: 7,
        bars: 0,
        seconds: Some(8.4),
        clock: Some(woodshed_core::loop_capture::SECONDS_CLOCK.into()),
    };
    let (first, layer) = recorder
        .accept_guitar(&tone(0.4, 50), 44_100, 4, 100.0, guitar_timing.clone(), 2)
        .unwrap();
    assert_eq!(layer, 0);
    let (second, layer) = recorder
        .accept_guitar(&tone(0.5, 50), 44_100, 4, 100.0, guitar_timing, 3)
        .unwrap();
    assert_eq!(layer, 1);
    assert_ne!(first, second);
    let session = &recorder.bundle().session;
    assert_eq!(session.tracks.len(), 2);
    assert_eq!(session.tracks[1].name, GUITAR_TRACK);
    // No session-wide clock edits.
    assert_eq!(session.bpm, empty_session().bpm);
    assert_eq!(recorder.links().guitar_active, Some(second));
    assert_eq!(
        recorder.active_guitar().unwrap().0,
        tone(0.5, 50).as_slice()
    );
    commit(&recorder, &backend);
    let reopened = HostedRecorder::open(&backend, recorder.links().clone()).unwrap();
    assert_eq!(reopened.links().guitar.len(), 2);
    recorder.purge(4);
    assert_eq!(recorder.links().guitar.len(), 1);
    assert_eq!(recorder.links().guitar_active, Some(second));
}

#[test]
fn missing_media_stays_linked_and_does_not_block_new_takes() {
    let backend = MemoryBackend::new();
    let mut recorder = HostedRecorder::default();
    recorder
        .accept_take(card(1), "Verse", &tone(0.1, 100), 48_000, timing(), 1)
        .unwrap();
    commit(&recorder, &backend);
    let prefix = session_prefix(recorder.links().session);
    for key in pollster::block_on(backend.list(&format!("{prefix}media/"))).unwrap() {
        pollster::block_on(backend.delete(&key)).unwrap();
    }
    let mut reopened = HostedRecorder::open(&backend, recorder.links().clone()).unwrap();
    assert!(reopened.active_unavailable(card(1)));
    reopened
        .accept_take(card(2), "Chorus", &tone(0.2, 100), 48_000, timing(), 2)
        .unwrap();
    commit(&reopened, &backend);
    let again = HostedRecorder::open(&backend, reopened.links().clone()).unwrap();
    assert!(again.active_unavailable(card(1)));
    assert!(again.active(card(2)).is_some());
}

#[test]
fn rollback_restores_links_and_drops_staged_media() {
    let mut recorder = HostedRecorder::default();
    recorder
        .accept_take(card(1), "Verse", &tone(0.1, 100), 48_000, timing(), 1)
        .unwrap();
    let checkpoint = recorder.checkpoint();
    let before = recorder.links().clone();
    recorder
        .accept_take(card(1), "Verse", &tone(0.2, 100), 48_000, timing(), 2)
        .unwrap();
    recorder.rollback(checkpoint);
    assert_eq!(recorder.links(), &before);
    assert_eq!(recorder.media().iter().count(), 1);
    assert_eq!(
        recorder.active(card(1)).unwrap().0,
        tone(0.1, 100).as_slice()
    );
}

#[test]
fn links_to_absent_takes_open_as_unavailable() {
    let backend = MemoryBackend::new();
    let mut recorder = HostedRecorder::default();
    recorder
        .accept_take(card(1), "Verse", &tone(0.1, 100), 48_000, timing(), 1)
        .unwrap();
    commit(&recorder, &backend);
    let mut links = recorder.links().clone();
    links.links[0].track = TrackId::new();
    let opened = HostedRecorder::open(&backend, links).unwrap();
    assert!(opened.active_unavailable(card(1)));
    let mut other = recorder.links().clone();
    other.session = SessionId::new();
    assert!(HostedRecorder::open(&backend, other).is_err());
}

#[test]
fn export_writes_a_hock_that_hocket_loads() {
    let mut recorder = HostedRecorder::default();
    recorder
        .accept_take(card(1), "Verse", &tone(0.1, 100), 48_000, timing(), 1)
        .unwrap();
    recorder
        .accept_take(card(2), "Chorus", &tone(0.2, 100), 48_000, timing(), 2)
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("takes.hock");
    recorder.export_hock(&path).unwrap();
    assert!(recorder.export_hock(&path).is_err(), "never overwrites");
    let loaded =
        pollster::block_on(ProjectStore::new(muniment::ZipBackend::open(&path).unwrap()).load())
            .unwrap();
    assert_eq!(&loaded.bundle, recorder.bundle());
    assert!(loaded.missing_media.is_empty());
    assert!(loaded.unreadable_media.is_empty());
    let names: Vec<_> = loaded
        .bundle
        .session
        .tracks
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(names, vec!["Verse", "Chorus"]);
}
