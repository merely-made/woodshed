use super::*;

#[test]
fn a_later_record_reuses_the_live_microphone_after_output_loss() {
    let opens = Rc::new(Cell::new(0));
    let count = opens.clone();
    let mut audio = backend(Box::new(move || {
        count.set(count.get() + 1);
        successful_input()
    }));
    audio.set_tuner_enabled(true);
    audio.recorder_arm_saved(0).unwrap();
    render(&mut audio, 64);
    let host = audio.output.as_ref().unwrap().host().clone();
    host.close();
    audio.service();
    assert!(!audio.loop_capture_busy());
    let input = audio.input.as_ref().unwrap();
    assert!(input.tuner.is_enabled() && !input.capture.is_enabled());
    audio.recorder_arm_saved(0).unwrap();
    render(&mut audio, 64);
    assert!(audio.loop_capture_busy());
    assert!(audio.input.as_ref().unwrap().capture.is_enabled());
    assert_eq!(opens.get(), 1);
}

#[test]
fn desktop_recovery_leaves_a_supplied_host_for_its_owner() {
    let owner = OutputRuntime::offline(48_000).unwrap();
    let host = owner.host().clone();
    let mut audio = CpalBackend::with_runtime(OutputRuntime::mount(&host));
    host.close();
    let generation = host.generation();
    assert!(audio.admit_card_preview(&(vec![440.0], 1.0, 0.0)).is_err());
    assert_eq!(host.generation(), generation);
    assert!(host.sample_rate().is_none());
}

#[test]
fn desktop_play_reopens_the_same_host_only_on_demand_and_restores_backing() {
    let mut audio = CpalBackend::offline_for_test();
    let mut song = Song::new();
    song.name = "Retained backing".into();
    song.bars[0].audio_buffer = Some(woodshed_audio::SampleBuffer {
        data: Arc::new(vec![
            0.25;
            song.bars[0].checked_duration_frames(48_000).unwrap()
                as usize
        ]),
        sample_rate_hz: 48_000,
    });
    audio.output.as_mut().unwrap().set_song(song).unwrap();
    audio.set_output_gain(0.5).unwrap();
    render(&mut audio, 128);
    let host = audio.output.as_ref().unwrap().host().clone();
    let id = audio.output_observation_id();
    host.close();
    audio.service();
    audio.service();
    assert!(host.sample_rate().is_none());
    audio.set_song_transport(true);
    assert_eq!(host.sample_rate(), Some(48_000));
    assert_ne!(audio.output_observation_id(), id);
    assert_eq!(host.mount_labels().len(), 1);
    let pcm = audio.advance_receipt_frames(128).unwrap();
    assert!(pcm.iter().any(|s| s.abs() > 0.01));
    assert_eq!(
        audio.output_snapshot().unwrap().output_gain_bits,
        0.5f32.to_bits()
    );
    assert_eq!(
        audio.output.as_ref().unwrap().song().name,
        "Retained backing"
    );
    assert!(audio.error().is_none());
}

#[test]
fn failed_kit_restoration_keeps_the_output_closed_and_allows_a_retry() {
    let mut audio = CpalBackend::offline_for_test();
    let host = audio.output.as_ref().unwrap().host().clone();
    let id = audio.output_observation_id();
    host.close();
    audio.pack_pattern = Some(("unavailable kit".into(), click_pattern(f32::NAN)));
    assert!(audio.retry_output().is_err());
    assert!(host.sample_rate().is_none());
    assert_eq!(audio.output_observation_id(), id);
    audio.pack_pattern = None;
    audio.retry_output().unwrap();
    assert_ne!(audio.output_observation_id(), id);
    assert_eq!(host.sample_rate(), Some(48_000));
}
