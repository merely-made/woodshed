use super::*;
use hocket_model::SessionId;

#[test]
fn next_bar_layer_is_audible_in_the_first_render_after_the_due_poll() {
    let graph = Engine::runtime_config(&AudioDeviceSelection::default()).graph;
    let host = AudioHost::offline(graph, 48_000, 1, 2).unwrap();
    let mut audio = EngineAudio::from_owned(Ok(Engine::mount(&host).unwrap()));
    audio.set_clock(600.0, 1, 4, false).unwrap();
    for _ in 0..4 {
        assert!(audio.poll().error.is_none());
        host.render(&[0.0; 256], &mut [0.0; 512]).unwrap();
    }
    let remaining = audio.engine().unwrap().samples_to_next_bar().unwrap();
    let key = LayerKey {
        track_id: hocket_model::TrackId::new(),
        layer_index: 0,
    };
    audio
        .play_layer(key, vec![0.25; 32], 48_000, 1.0, true)
        .unwrap();
    let frames = remaining + 128;
    let mut before = vec![0.0; frames * 2];
    host.render(&vec![0.0; frames], &mut before).unwrap();
    assert!(before.iter().all(|sample| sample.abs() < 1e-5));
    assert_eq!(audio.engine().unwrap().pending_layer_count(), 1);

    assert!(audio.poll().error.is_none());
    assert_eq!(audio.engine().unwrap().voice_count(), 1);
    let mut after = [0.0; 2048];
    host.render(&[0.0; 1024], &mut after).unwrap();
    assert!(
        after[1024..]
            .iter()
            .all(|sample| (sample - 0.25).abs() < 1e-5)
    );
}

#[test]
fn sounding_source_hands_off_to_both_stems_together_even_if_reservations_straddle_a_bar() {
    let length = 7512;
    let ramp = |frame: usize| 0.1 + (frame % length) as f32 / length as f32 * 0.4;
    let pcm: Vec<_> = (0..length).map(ramp).collect();
    let graph = Engine::runtime_config(&AudioDeviceSelection::default()).graph;
    let host = AudioHost::offline(graph, 48_000, 1, 2).unwrap();
    let mut audio = EngineAudio::from_owned(Ok(Engine::mount(&host).unwrap()));
    let mut recorder = hocket_recorder::Recorder::default();
    recorder.session.bpm = 600.0;
    recorder.session.time_signature.numerator = 1;
    recorder.click = false;
    let track = recorder.session.tracks[0].id;
    recorder
        .append_imported_audio(track, &pcm, 48_000, 0)
        .unwrap();
    recorder.session.track_mut(track).unwrap().layers[0].gain = 0.5;
    recorder.service(&mut audio, 1, 0.016);
    let occurrence = recorder.newest_layer_source(track).unwrap();
    let source = LayerKey {
        track_id: track,
        layer_index: 0,
    };
    audio
        .play_layer(source, pcm.clone(), 48_000, 0.5, false)
        .unwrap();
    for _ in 0..4 {
        assert!(audio.poll().error.is_none());
        host.render(&[0.0; 256], &mut [0.0; 512]).unwrap();
    }
    let stems = vec![
        ("vocals".into(), pcm.clone(), 48_000),
        (
            "drums".into(),
            pcm.iter().step_by(2).copied().collect(),
            24_000,
        ),
    ];
    let ids = recorder
        .append_stem_tracks_with_audio(occurrence, &stems, 2, &mut audio)
        .unwrap();
    let stem = LayerKey {
        track_id: ids[0],
        layer_index: 0,
    };
    let second = LayerKey {
        track_id: ids[1],
        layer_index: 0,
    };
    recorder.service(&mut audio, 3, 0.016);
    let frames = audio.engine().unwrap().samples_to_next_bar().unwrap() + 64;
    let mut before = vec![0.0; frames * 2];
    host.render(&vec![0.0; frames], &mut before).unwrap();
    let source_position = 1024 + frames;
    assert!((before[before.len() - 1] - ramp(source_position - 1) * 0.5).abs() < 1e-5);
    audio
        .engine_mut()
        .unwrap()
        .play_layer_at_next_bar_at_sample_rate(key(second), vec![0.0], 48_000, 0.0, true)
        .unwrap();
    assert!(audio.poll().error.is_none());
    assert!(!audio.engine().unwrap().is_layer_assigned(key(source)));
    assert!(audio.engine().unwrap().is_layer_assigned(key(stem)));
    assert!(audio.engine().unwrap().is_layer_assigned(key(second)));
    assert_eq!(audio.engine().unwrap().pending_layer_count(), 0);
    let mut after = vec![0.0; length * 2];
    host.render(&vec![0.0; length], &mut after).unwrap();
    for (i, channels) in after.as_chunks::<2>().0.iter().enumerate().skip(256) {
        let position = (source_position + i) % length;
        if position + 1 != length {
            assert!(
                (channels[0] - ramp(position)).abs() < 0.0001,
                "handoff frame {i}: got {}, expected {}",
                channels[0],
                ramp(position)
            );
        }
    }
}

#[test]
fn whole_group_refusal_at_voice_limit_preserves_sounding_source_and_history() {
    use hocket_project::media::MediaStore;
    use hocket_recorder::Recorder;
    let graph = Engine::runtime_config(&AudioDeviceSelection::default()).graph;
    let host = AudioHost::offline(graph, 48_000, 1, 2).unwrap();
    let mut audio = EngineAudio::from_owned(Ok(Engine::mount(&host).unwrap()));
    let mut recorder = Recorder::default();
    recorder.click = false;
    let track = recorder.session.tracks[0].id;
    recorder
        .append_imported_audio(track, &[0.125; 64], 48_000, 0)
        .unwrap();
    recorder.service(&mut audio, 1, 0.016);
    let source = recorder.newest_layer_source(track).unwrap();
    let source_key = LayerKey {
        track_id: track,
        layer_index: source.layer_index,
    };
    audio
        .play_layer(source_key, vec![0.125; 64], 48_000, 1.0, false)
        .unwrap();
    for _ in 0..crate::VOICE_POOL_SIZE - 2 {
        let key = LayerKey {
            track_id: hocket_model::TrackId::new(),
            layer_index: 0,
        };
        audio
            .play_layer(key, vec![0.0; 64], 48_000, 1.0, false)
            .unwrap();
    }
    let head = recorder.history.head;
    let count = recorder.session.tracks.len();
    let media = recorder.store.len();
    let stems = vec![
        ("left".into(), vec![0.25; 64], 48_000),
        ("right".into(), vec![0.5; 64], 48_000),
    ];
    assert!(
        recorder
            .append_stem_tracks_with_audio(source, &stems, 2, &mut audio)
            .unwrap_err()
            .contains("voice pool exhausted")
    );
    assert_eq!(recorder.history.head, head);
    assert_eq!(recorder.session.tracks.len(), count);
    assert_eq!(recorder.store.len(), media);
    assert!(!recorder.session.track(track).unwrap().layers[0].muted);
    assert!(audio.stem_handoffs.is_empty());
    assert_eq!(audio.engine().unwrap().pending_layer_count(), 0);
    assert_eq!(
        audio.engine().unwrap().voice_count(),
        crate::VOICE_POOL_SIZE - 1
    );
    assert!(audio.poll().error.is_none());
    let mut after = [0.0; 2048];
    host.render(&[0.0; 1024], &mut after).unwrap();
    assert!(after[1024..].iter().all(|s| (s - 0.125).abs() < 1e-5));
}

#[test]
fn device_loss_retires_capture_and_restart_remounts_on_the_same_host() {
    let selection = AudioDeviceSelection::default();
    let host = AudioHost::offline(Engine::runtime_config(&selection).graph, 48_000, 1, 2).unwrap();
    let mut audio = EngineAudio::from_owned(Ok(Engine::mount(&host).unwrap()));
    assert!(audio.poll().error.is_none());
    host.render(&[0.0; 256], &mut [0.0; 512]).unwrap();
    let token = CaptureToken {
        session: SessionId::new(),
        epoch: SessionId::new(),
        generation: 0,
    };
    let generation = host.generation();
    let peer = host.mount("peer", Default::default()).unwrap();
    peer.with(|_| assert!(audio.restart(&selection).is_err()))
        .unwrap();
    audio.begin_capture(token, CaptureMode::Free).unwrap();
    let busy = peer.with(|_| audio.poll()).unwrap();
    assert!(busy.error.is_some());
    assert!(busy.retired_capture.is_none());
    assert!(audio.take_device_failure().is_none());
    assert!(audio.restart(&selection).is_err());
    assert_eq!(host.generation(), generation);

    host.render(&[0.5; 128], &mut [0.0; 256]).unwrap();
    host.close();
    let loss = audio.poll();
    assert!(loss.error.is_some());
    assert!(loss.completed.is_none());
    assert_eq!(loss.retired_capture, Some(token));
    assert!(audio.take_device_failure().is_some());
    assert!(audio.accepted.is_none());
    assert_eq!(audio.availability().sample_rate, 0);
    audio.restart(&selection).unwrap();
    assert_eq!(host.mount_labels().len(), 1);
    assert_eq!(audio.availability().sample_rate, 48_000);
    assert!(audio.poll().error.is_none());
    host.render(&[0.0; 256], &mut [0.0; 512]).unwrap();
    assert!(audio.availability().input);
    assert!(audio.poll().completed.is_none());

    audio.begin_capture(token, CaptureMode::Free).unwrap();
    host.render(&[0.25; 64], &mut [0.0; 128]).unwrap();
    assert!(audio.poll().error.is_none());
    audio.stop_free_capture(token).unwrap();
    host.close();
    let loss = audio.poll();
    assert!(loss.error.is_some());
    assert!(loss.retired_capture.is_none());
    let complete = loss.completed.unwrap();
    assert_eq!(complete.token, token);
    assert_eq!(complete.samples, [0.25; 64]);
}

#[test]
fn borrowed_poll_never_services_the_host_and_lost_capture_retires_once() {
    let selection = AudioDeviceSelection::default();
    let host = AudioHost::offline(Engine::runtime_config(&selection).graph, 48_000, 1, 2).unwrap();
    let mut audio = EngineAudio::borrowed(&host);
    let generation = host.generation();
    assert!(audio.restart(&selection).is_err());
    assert_eq!(host.generation(), generation);
    host.service_with(|health| {
        audio.tick(health);
        // The host rejects a nested service call. A guest poll only reads observations.
        assert!(audio.poll().error.is_none());
    })
    .unwrap();
    host.render(&[0.0; 256], &mut [0.0; 512]).unwrap();
    let token = CaptureToken {
        session: SessionId::new(),
        epoch: SessionId::new(),
        generation: 1,
    };
    audio.begin_capture(token, CaptureMode::Free).unwrap();
    host.render(&[0.25; 128], &mut [0.0; 256]).unwrap();
    host.close();
    let closed = host.generation();
    let loss = audio.poll();
    assert_eq!(loss.retired_capture, Some(token));
    assert!(loss.completed.is_none());
    assert!(audio.take_device_failure().is_none());
    assert!(audio.poll().retired_capture.is_none());
    assert!(audio.engine().is_err());
    assert_eq!(host.generation(), closed);
    assert!(host.sample_rate().is_none());

    host.reopen(Engine::runtime_config(&selection)).unwrap();
    host.service_with(|health| audio.tick(health)).unwrap();
    assert!(audio.poll().restarted);
    assert!(!audio.poll().restarted);
    assert_eq!(host.mount_labels().len(), 1);
    host.render(&[0.0; 256], &mut [0.0; 512]).unwrap();
    audio.begin_capture(token, CaptureMode::Free).unwrap();
    host.render(&[0.5; 64], &mut [0.0; 128]).unwrap();
    host.service_with(|health| audio.tick(health)).unwrap();
    // More samples arrived after the owner's last tick but before Stop.
    host.render(&[-0.25; 32], &mut [0.0; 64]).unwrap();
    audio.stop_free_capture(token).unwrap();

    // The owner can also replace the stream between two guest polls.
    host.reopen(Engine::runtime_config(&selection)).unwrap();
    host.service_with(|health| audio.tick(health)).unwrap();
    let resumed = audio.poll();
    assert!(resumed.restarted);
    assert_eq!(resumed.retired_capture, None);
    let take = resumed.completed.unwrap();
    assert_eq!(take.token, token);
    assert_eq!(take.samples, [vec![0.5; 64], vec![-0.25; 32]].concat());
    assert!(audio.poll().completed.is_none());
    assert_eq!(host.mount_labels().len(), 1);
}

#[test]
fn a_finished_take_survives_reopen_before_the_recorder_collects_it() {
    use hocket_project::media::MediaStore;
    use hocket_recorder::Recorder;

    let config = Engine::runtime_config(&AudioDeviceSelection::default());
    let host = AudioHost::offline(config.graph, 48_000, 1, 2).unwrap();
    let mut audio = EngineAudio::borrowed(&host);
    let mut recorder = Recorder::default();
    recorder.session.master_clock_enabled = false;
    recorder.click = false;
    recorder.arm(0);
    recorder.service(&mut audio, 0, 0.0);
    host.service_with(|health| audio.tick(health)).unwrap();
    host.render(&[0.0; 256], &mut [0.0; 512]).unwrap();
    recorder.toggle_record();
    recorder.service(&mut audio, 1, 0.016);
    assert!(recorder.active_capture_token().is_some());
    host.render(&[0.375; 128], &mut [0.0; 256]).unwrap();
    recorder.toggle_record();
    recorder.service(&mut audio, 2, 0.016);
    assert!(recorder.session.phrases.is_empty());

    host.reopen(config).unwrap();
    recorder.service(&mut audio, 3, 0.016);
    assert!(!recorder.is_recording());
    assert_eq!(recorder.session.phrases.len(), 1);
    let media = recorder.session.phrases.values().next().unwrap().media;
    assert_eq!(recorder.store.get(&media).unwrap().samples, [0.375; 128]);
    // Reconciliation queues the new layer once on the replacement clock.
    assert_eq!(audio.engine().unwrap().voice_count(), 0);
    assert_eq!(audio.engine().unwrap().pending_layer_count(), 1);
    let head = recorder.history.head;
    recorder.service(&mut audio, 4, 0.016);
    assert_eq!(recorder.history.head, head);
    assert_eq!(audio.engine().unwrap().pending_layer_count(), 1);
}
