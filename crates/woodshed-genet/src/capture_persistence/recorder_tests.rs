//! Recorder requests and preservation against the real shared backend.

use std::sync::Arc;

use woodshed_core::audio::AudioBackend as _;
use woodshed_core::song::SongDoc;
use woodshed_playback::{CpalBackend, InputFactory, successful_input};

fn backend(factory: InputFactory) -> CpalBackend {
    CpalBackend::offline_with_input(factory)
}

fn render(audio: &mut CpalBackend, frames: usize) {
    audio.process_for_test(frames);
}

#[test]
fn preservation_refuses_an_armed_capture_without_retiring_its_token() {
    use woodshed_core::storage::SessionStore;
    use woodshed_views::stage::UiState;
    let store = SessionStore::new(
        Box::new(muniment::MemoryBackend::default()) as crate::storage::HostBackend
    );
    let shared = crate::shared::Shared::with_store(Some(store), None, None);
    let mut shared = shared.borrow_mut();
    let mut ui = UiState::new();
    shared.backend = Some(backend(Box::new(successful_input)));
    crate::capture_persistence::begin_session(&mut shared, &ui).unwrap();
    let audio = shared.backend.as_mut().unwrap();
    audio.try_set_song(&ui.song).unwrap();
    audio.song_arm_record(0);
    assert!(audio.loop_capture_busy());
    let epoch = ui.audio_session.clone();
    assert!(matches!(
        crate::capture_persistence::preserve_request(&mut shared, &mut ui),
        crate::capture_persistence::Preservation::Blocked(_)
    ));
    assert!(shared.backend.as_ref().unwrap().loop_capture_busy());
    assert!(Arc::ptr_eq(&epoch, &ui.audio_session));
    assert!(crate::capture_persistence::close_request(
        &mut shared,
        &mut ui
    ));
    assert!(ui.practice_close_pending);
    ui.practice_discard_close = true;
    assert!(!crate::capture_persistence::close_request(
        &mut shared,
        &mut ui
    ));
}

#[test]
fn frozen_saved_bar_queue_clears_distinct_pcm_and_refuses_replaced_source_or_session() {
    use woodshed_core::audio::{RecorderBacking, RecorderCommand, RecorderRequest};
    let mut audio = backend(Box::new(|| panic!("clear opened input")));
    let mut doc = SongDoc::default();
    doc.bars = vec![Default::default(), Default::default()];
    audio.try_set_song(&doc).unwrap();
    audio.install_saved_takes_for_test(|index| 0.1 + index as f32 * 0.1);
    render(&mut audio, 32);
    assert!(audio.song_loop_bars().iter().all(|value| *value));
    let session = Arc::new(());
    let mut persistence = crate::capture_persistence::CapturePersistence::default();
    let requests: Vec<_> = (0..2)
        .map(|index| RecorderRequest {
            session: session.clone(),
            backing: RecorderBacking::Saved(doc.clone()),
            command: RecorderCommand::ClearSavedBar(doc.bars[index].id),
        })
        .collect();
    for request in &requests {
        crate::sync::execute_recorder_request(
            request,
            &session,
            &mut audio,
            &mut persistence,
            Some(&doc),
            None,
        )
        .unwrap();
    }
    assert_eq!(audio.song_loop_bars(), [false, false]);
    assert_eq!(audio.capture_source_rate(), None);
    let mut changed = doc.clone();
    changed.bars.reverse();
    changed.bars[0].bpm = 90.0;
    assert!(
        crate::sync::execute_recorder_request(
            &requests[0],
            &session,
            &mut audio,
            &mut persistence,
            Some(&changed),
            None
        )
        .is_err()
    );
    assert!(
        crate::sync::execute_recorder_request(
            &requests[0],
            &Arc::new(()),
            &mut audio,
            &mut persistence,
            Some(&doc),
            None
        )
        .is_err()
    );
}

#[test]
fn two_queued_saved_record_requests_do_not_toggle_or_retarget_the_first_accepted_take() {
    use woodshed_core::audio::{RecorderBacking, RecorderCommand, RecorderRequest};
    let mut audio = backend(Box::new(successful_input));
    let mut doc = SongDoc::default();
    doc.bars = vec![Default::default(), Default::default()];
    audio.try_set_song(&doc).unwrap();
    render(&mut audio, 32);
    let session = Arc::new(());
    let mut persistence = crate::capture_persistence::CapturePersistence::default();
    let requests: Vec<_> = (0..2)
        .map(|index| RecorderRequest {
            session: session.clone(),
            backing: RecorderBacking::Saved(doc.clone()),
            command: RecorderCommand::RecordSavedBar(doc.bars[index].id),
        })
        .collect();
    crate::sync::execute_recorder_request(
        &requests[0],
        &session,
        &mut audio,
        &mut persistence,
        Some(&doc),
        None,
    )
    .unwrap();
    let epoch = audio.recorder_observation(None).capture_epoch;
    assert!(epoch.is_some());
    assert!(
        crate::sync::execute_recorder_request(
            &requests[1],
            &session,
            &mut audio,
            &mut persistence,
            Some(&doc),
            None
        )
        .is_err()
    );
    assert!(audio.loop_capture_busy());
    let observed = audio.recorder_observation(None);
    assert_eq!(observed.capture_epoch, epoch);
    assert_eq!(observed.capture_target, Some(0));
}
