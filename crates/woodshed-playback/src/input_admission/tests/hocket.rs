use super::*;
use hocket_engine::EngineAudio;
use hocket_recorder::Recorder;

fn mount(audio: &CpalBackend) -> (Recorder, EngineAudio) {
    let mut recorder = Recorder::default();
    recorder.session.master_clock_enabled = false;
    recorder.click = false;
    let guest = audio.mount_hocket(&mut recorder).unwrap();
    recorder.arm(0);
    (recorder, guest)
}

fn service(audio: &mut CpalBackend, recorder: &mut Recorder, guest: &mut EngineAudio) {
    audio.service_with(|health| guest.tick(health));
    recorder.service(guest, 0, 0.016);
    audio.service_hocket_input(recorder, guest);
}

#[test]
fn record_alone_prompts_and_a_denial_waits_for_explicit_retry() {
    let (mut t, prompted, answer) = permission_trial();
    let host = t.audio.audio_host().unwrap().clone();
    let generation = host.generation();
    let (mut recorder, mut guest) = mount(&t.audio);
    service(&mut t.audio, &mut recorder, &mut guest);
    assert!(!recorder.input_available());
    assert!(recorder.can_record());
    let record = hocket_views::recorder_projection(&recorder)
        .transport
        .record
        .unwrap();
    assert!(record.enabled);
    assert_eq!(record.label, "Record");
    assert!(!t.audio.input_admission_pending());
    assert_eq!(t.authorized.load(Ordering::SeqCst), 0);
    recorder.toggle_record();
    service(&mut t.audio, &mut recorder, &mut guest);
    prompted.recv_timeout(Duration::from_secs(2)).unwrap();
    service(&mut t.audio, &mut recorder, &mut guest);
    assert_eq!(
        t.audio.availability().input,
        AudioStreamStatus::AwaitingPermission
    );
    assert!(recorder.input_request().is_some());
    let record = hocket_views::recorder_projection(&recorder)
        .transport
        .record
        .unwrap();
    assert!(record.enabled);
    assert_eq!(record.label, "Cancel microphone request");
    assert!(!recorder.is_recording());
    answer
        .send(Err("microphone permission refused".into()))
        .unwrap();
    settle_worker(&mut t.audio);
    for _ in 0..3 {
        service(&mut t.audio, &mut recorder, &mut guest);
    }
    assert!(recorder.audio_status_label().contains("permission refused"));
    assert!(recorder.input_request().is_none());
    assert_eq!(t.authorized.load(Ordering::SeqCst), 1);
    assert_eq!(t.opened.load(Ordering::SeqCst), 0);
    recorder.toggle_record();
    service(&mut t.audio, &mut recorder, &mut guest);
    prompted.recv_timeout(Duration::from_secs(2)).unwrap();
    answer.send(Ok(())).unwrap();
    t.release.send(()).unwrap();
    settle_worker(&mut t.audio);
    service(&mut t.audio, &mut recorder, &mut guest);
    assert!(recorder.is_recording());
    assert!(t.audio.input.as_ref().unwrap().hocket.is_enabled());
    assert!(!t.audio.input.as_ref().unwrap().capture.is_enabled());
    t.audio.loop_arm_record(plan(1).segments[0].id).unwrap();
    assert!(t.audio.input.as_ref().unwrap().capture.is_enabled());
    assert_eq!(t.opened.load(Ordering::SeqCst), 1);
    assert_eq!(host.generation(), generation);
    drop(guest);
    assert!(!t.audio.input.as_ref().unwrap().hocket.is_enabled());
    assert!(t.audio.input.as_ref().unwrap().capture.is_enabled());
}

#[test]
fn cancellation_before_consent_never_arms_on_a_late_reply() {
    let (mut t, prompted, answer) = permission_trial();
    let (mut recorder, mut guest) = mount(&t.audio);
    recorder.toggle_record();
    service(&mut t.audio, &mut recorder, &mut guest);
    prompted.recv_timeout(Duration::from_secs(2)).unwrap();
    recorder.stop_all();
    service(&mut t.audio, &mut recorder, &mut guest);
    answer.send(Ok(())).unwrap();
    t.release.send(()).unwrap();
    settle_worker(&mut t.audio);
    service(&mut t.audio, &mut recorder, &mut guest);
    assert!(recorder.input_request().is_none());
    assert!(!recorder.is_recording());
    assert!(!t.audio.input.as_ref().unwrap().hocket.is_enabled());
    recorder.toggle_record();
    service(&mut t.audio, &mut recorder, &mut guest);
    assert!(recorder.is_recording());
    assert_eq!(t.authorized.load(Ordering::SeqCst), 1);
}

#[test]
fn mismatched_rates_leave_playback_and_the_input_session_intact() {
    let mut t = trial(44_100);
    let (mut recorder, mut guest) = mount(&t.audio);
    let host = t.audio.audio_host().unwrap().clone();
    let generation = host.generation();
    recorder.toggle_record();
    service(&mut t.audio, &mut recorder, &mut guest);
    t.release.send(()).unwrap();
    settle_worker(&mut t.audio);
    service(&mut t.audio, &mut recorder, &mut guest);
    let message = recorder.audio_status_label();
    assert!(
        message.contains("44100") && message.contains("48000"),
        "{message}"
    );
    assert!(!recorder.is_recording());
    assert!(!t.audio.input.as_ref().unwrap().hocket.is_enabled());
    t.audio.set_tuner_enabled(true);
    assert!(t.audio.availability().tuner_active);
    assert_eq!(host.generation(), generation);
    assert_eq!(t.opened.load(Ordering::SeqCst), 1);
}

// Keep the actual prepared analyzers, replacing just the device callback.
type MonoCallback = Box<dyn FnMut(&[f32])>;

fn microphone() -> CpalBackend {
    CpalBackend::offline_with_input(Box::new(|| {
        InputSession::open_with(|builder| {
            let callback: MonoCallback = Box::new(builder.into_mono_callback(48_000));
            Ok(InputStream::TestOwner {
                _owner: Box::new(callback),
            })
        })
    }))
}

fn push(audio: &mut CpalBackend, samples: &[f32]) {
    let InputStream::TestOwner { _owner } = &mut audio.input.as_mut().unwrap()._stream else {
        panic!("expected the offline microphone")
    };
    _owner.downcast_mut::<MonoCallback>().unwrap()(samples);
}

#[test]
fn the_shared_microphone_delivers_only_the_requested_frames_and_returns_the_queue() {
    let mut audio = microphone();
    audio.set_tuner_enabled(true);
    audio.set_tuner_enabled(false);
    let (mut recorder, mut guest) = mount(&audio);
    service(&mut audio, &mut recorder, &mut guest);
    let handle = audio.input.as_ref().unwrap().hocket.clone();
    assert!(!handle.is_enabled());
    push(&mut audio, &[0.75; 128]);
    for pass in 1..=2 {
        recorder.toggle_record();
        service(&mut audio, &mut recorder, &mut guest);
        assert!(recorder.is_recording());
        assert!(handle.is_enabled());
        push(&mut audio, &[0.25; 128]);
        service(&mut audio, &mut recorder, &mut guest);
        push(&mut audio, &[-0.5; 32]);
        recorder.toggle_record();
        recorder.service(&mut guest, 2, 0.016);
        push(&mut audio, &[0.875; 48]);
        service(&mut audio, &mut recorder, &mut guest);
        assert!(!handle.is_enabled());
        assert!(!recorder.is_recording());
        assert_eq!(recorder.session.tracks[0].layers.len(), pass);
        let take = recorder.store.iter().next().unwrap().1;
        assert_eq!(take.sample_rate, 48_000);
        assert_eq!(take.samples, [vec![0.25; 128], vec![-0.5; 32]].concat());
    }
}

#[test]
fn queue_overflow_and_stream_loss_discard_partial_takes_until_record_is_pressed_again() {
    let mut audio = microphone();
    let (mut recorder, mut guest) = mount(&audio);
    recorder.toggle_record();
    service(&mut audio, &mut recorder, &mut guest);
    let handle = audio.input.as_ref().unwrap().hocket.clone();
    push(&mut audio, &[0.125; 32]);
    service(&mut audio, &mut recorder, &mut guest);
    push(
        &mut audio,
        &vec![0.25; woodshed_audio::input::LOOPER_CAPTURE_RING_LIMIT + 7],
    );
    for _ in 0..2 {
        service(&mut audio, &mut recorder, &mut guest);
        assert!(!recorder.is_recording());
        assert!(!handle.is_enabled());
        assert!(recorder.session.phrases.is_empty());
        let message = recorder.audio_status_label();
        assert!(
            message.contains("overflow") && message.contains("7 source frames"),
            "{message}"
        );
    }
    recorder.toggle_record();
    service(&mut audio, &mut recorder, &mut guest);
    assert!(recorder.is_recording());
    push(&mut audio, &[0.375; 64]);
    audio
        .input
        .as_ref()
        .unwrap()
        .health
        .report_failure("microphone disconnected");
    service(&mut audio, &mut recorder, &mut guest);
    assert!(!recorder.is_recording());
    assert!(
        recorder
            .audio_status_label()
            .contains("microphone disconnected")
    );
    assert!(!handle.is_enabled());
    assert!(recorder.session.phrases.is_empty());
    recorder.toggle_record();
    service(&mut audio, &mut recorder, &mut guest);
    assert!(recorder.is_recording());
    push(&mut audio, &[0.5; 64]);
    recorder.toggle_record();
    service(&mut audio, &mut recorder, &mut guest);
    service(&mut audio, &mut recorder, &mut guest);
    assert_eq!(recorder.store.iter().next().unwrap().1.samples, [0.5; 64]);
}

#[test]
fn clocked_record_uses_the_real_analyzer_and_releases_it_after_one_bar() {
    let mut audio = microphone();
    let host = audio.audio_host().unwrap().clone();
    let generation = host.generation();
    let (mut recorder, mut guest) = mount(&audio);
    recorder.session.master_clock_enabled = true;
    recorder.session.bpm = 600.0;
    recorder.session.time_signature.numerator = 1;
    recorder.session.count_in_bars = 1;
    recorder.session.bars_per_phrase = 1;
    for _ in 0..3 {
        service(&mut audio, &mut recorder, &mut guest);
        host.render(&[], &mut [0.0; 512]).unwrap();
    }
    assert!(audio.input.is_none());
    recorder.toggle_record();
    service(&mut audio, &mut recorder, &mut guest);
    assert!(recorder.is_recording());
    for _ in 0..70 {
        push(&mut audio, &[0.375; 256]);
        host.render(&[], &mut [0.0; 512]).unwrap();
        service(&mut audio, &mut recorder, &mut guest);
        if !recorder.is_recording() {
            break;
        }
    }
    assert!(!recorder.is_recording());
    assert_eq!(
        recorder.store.iter().next().unwrap().1.samples,
        [0.375; 4_800]
    );
    assert!(!audio.input.as_ref().unwrap().hocket.is_enabled());
    assert!(recorder.can_record());
    assert_eq!(host.generation(), generation);
}

#[test]
fn remount_while_waiting_for_permission_requires_a_new_record_command() {
    let (mut t, prompted, answer) = permission_trial();
    let (mut recorder, mut guest) = mount(&t.audio);
    recorder.toggle_record();
    service(&mut t.audio, &mut recorder, &mut guest);
    prompted.recv_timeout(Duration::from_secs(2)).unwrap();
    drop(guest);
    answer.send(Ok(())).unwrap();
    t.release.send(()).unwrap();
    settle_worker(&mut t.audio);
    let mut guest = t.audio.mount_hocket(&mut recorder).unwrap();
    service(&mut t.audio, &mut recorder, &mut guest);
    assert!(recorder.input_request().is_none());
    assert!(!recorder.is_recording());
    assert!(!t.audio.input.as_ref().unwrap().hocket.is_enabled());
    assert_eq!(t.audio.audio_host().unwrap().mount_labels().len(), 2);
}

#[test]
fn a_later_tuner_grant_cannot_replace_a_denied_record_request() {
    let (mut t, prompted, answer) = permission_trial();
    let (mut recorder, mut guest) = mount(&t.audio);
    recorder.toggle_record();
    service(&mut t.audio, &mut recorder, &mut guest);
    prompted.recv_timeout(Duration::from_secs(2)).unwrap();
    answer.send(Err("record permission denied".into())).unwrap();
    settle_worker(&mut t.audio);
    // The panel has not polled yet. A different consumer can now retry.
    t.audio.set_tuner_enabled(true);
    prompted.recv_timeout(Duration::from_secs(2)).unwrap();
    answer.send(Ok(())).unwrap();
    t.release.send(()).unwrap();
    settle_worker(&mut t.audio);
    service(&mut t.audio, &mut recorder, &mut guest);
    assert!(t.audio.availability().tuner_active);
    assert!(!recorder.is_recording());
    assert!(!t.audio.input.as_ref().unwrap().hocket.is_enabled());
    assert!(
        recorder
            .audio_status_label()
            .contains("record permission denied")
    );
}
