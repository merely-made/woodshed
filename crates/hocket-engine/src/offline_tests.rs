use super::*;
use firewheel::nodes::stream::ReadStatus;

pub(crate) struct Offline {
    pub(crate) engine: Engine,
    pub(crate) frames: u64,
    input_channels: u32,
}

impl Offline {
    pub(crate) fn new(sample_rate: u32) -> Self {
        Self::with_input_channels(sample_rate, 1)
    }

    pub(crate) fn with_input_channels(sample_rate: u32, input_channels: u32) -> Self {
        let host = AudioHost::offline(graph_config(), sample_rate, input_channels, 2).unwrap();
        let mut engine = Engine::mount(&host).unwrap();
        engine.set_click_enabled(false).unwrap();
        engine.host().service().unwrap();
        let mut offline = Self {
            engine,
            frames: 0,
            input_channels,
        };
        if input_channels > 0 {
            offline.block(&[0.0; 256]);
        }
        offline
    }

    pub(crate) fn process(&mut self, input: &[f32]) -> Vec<f32> {
        let mut output = vec![0.0; input.len() * 2];
        let input_frames = if self.input_channels == 0 {
            &[][..]
        } else {
            input
        };
        self.engine
            .host()
            .render(input_frames, &mut output)
            .unwrap();
        self.frames += input.len() as u64;
        output
    }

    pub(crate) fn block(&mut self, input: &[f32]) -> Vec<f32> {
        let output = self.process(input);
        self.tick().unwrap();
        output
    }

    fn tick(&mut self) -> Result<(), EngineError> {
        let result = self.engine.tick();
        self.engine.host().service().unwrap();
        result
    }

    pub(crate) fn fast_bar(&mut self) {
        self.engine.set_tempo(600.0, 1, 4).unwrap();
        self.engine.set_click_enabled(false).unwrap();
        self.engine.host().service().unwrap();
        self.block(&[0.0; 256]);
        assert_eq!(self.engine.samples_per_bar(), 4800);
    }

    fn key(index: u16) -> LayerKey {
        LayerKey::new(TrackId::new(), index)
    }
}

fn assert_level(output: &[f32], expected: f32) {
    assert!(
        output[output.len() / 2..]
            .iter()
            .all(|v| (v - expected).abs() < 1e-5),
        "expected stereo level {expected}, tail {:?}",
        &output[output.len() - 8..]
    );
}

#[test]
fn input_only_reader_captures_without_monitor_and_keeps_silence() {
    let mut offline = Offline::new(48_000);
    offline.engine.start_free_capture().unwrap();
    assert_level(&offline.block(&[0.25; 128]), 0.0);
    assert_level(&offline.block(&[0.0; 64]), 0.0);
    offline.engine.stop_free_capture();
    let capture = offline.engine.take_bar_aligned_capture().unwrap();
    assert_eq!(capture, [vec![0.25; 128], vec![0.0; 64]].concat());
    assert_eq!(
        offline
            .engine
            .reader_state
            .stats()
            .unwrap()
            .latency_output_frames,
        0
    );
}

#[test]
fn stem_handoff_follows_the_render_clock_through_wraps_and_repeated_separation() {
    let mut audio = Offline::new(48_000);
    let source = Offline::key(0);
    let first = Offline::key(1);
    let second = Offline::key(2);
    let pcm: Vec<_> = (0..1003).map(|i| (i % 13) as f32 / 16.0).collect();
    let full_rate: Vec<_> = (0..pcm.len() * 3)
        .map(|i| {
            let a = pcm[i / 3];
            let b = pcm[(i / 3 + 1) % pcm.len()];
            a + (b - a) * (i % 3) as f32 / 3.0
        })
        .collect();
    audio
        .engine
        .play_layer_at_sample_rate(source, pcm, 16_000, 1.0, true)
        .unwrap();
    audio.engine.host().service().unwrap();
    let mut played = 4151;
    audio.process(&vec![0.0; played]);

    for (from, to) in [(source, first), (first, second)] {
        audio
            .engine
            .play_stem_following(to, full_rate.clone(), 48_000, 1.0, Some(from))
            .unwrap();
        audio.engine.stop_layer(from).unwrap();
        audio.process(&[0.0; 377]);
        played += 377;
        audio.engine.host().service().unwrap();
        let output = audio.process(&[0.0; 1703]);
        for (i, frame) in output.as_chunks::<2>().0.iter().enumerate() {
            let expected = full_rate[(played + i) % full_rate.len()];
            assert!(
                frame.iter().all(|sample| (sample - expected).abs() < 1e-5),
                "frame {i} of handoff to {to:?}: got {}, expected {expected}",
                frame[0]
            );
        }
        played += output.len() / 2;
    }
}

#[test]
fn sampler_resource_events_restart_existing_voice_and_swap_click_in_place() {
    let mut offline = Offline::new(48_000);
    let key = Offline::key(0);
    offline
        .engine
        .play_layer(key, vec![0.25; 32], 1.0, true)
        .unwrap();
    offline.engine.host().service().unwrap();
    assert_level(&offline.block(&[0.0; 2048]), 0.25);
    let id = offline.engine.voice_nodes[&key].node;
    offline
        .engine
        .play_layer(key, vec![-0.5; 64], 0.5, true)
        .unwrap();
    offline.engine.host().service().unwrap();
    assert_eq!(offline.engine.voice_nodes[&key].node, id);
    assert_eq!(offline.engine.voice_count(), 1);
    assert_level(&offline.block(&[0.0; 2048]), -0.25);
    offline.engine.set_layer_gain(key, 0.25).unwrap();
    offline.engine.host().service().unwrap();
    assert_level(&offline.block(&[0.0; 2048]), -0.125);
    offline.engine.stop_layer(key).unwrap();
    offline.engine.host().service().unwrap();
    assert_level(&offline.block(&[0.0; 2048]), 0.0);

    let click_id = offline.engine.click_id;
    offline.engine.set_tempo(240.0, 3, 8).unwrap();
    offline.engine.host().service().unwrap();
    let click = offline.block(&[0.0; 2048]);
    assert_eq!(offline.engine.click_id, click_id);
    assert_eq!(offline.engine.samples_per_bar(), 18_000);
    assert!(click.iter().any(|v| v.abs() > 0.1));
    assert!(offline.engine.click_in_bar_phase().unwrap() > 0);
}

#[test]
fn count_in_waits_a_full_bar_then_captures_exact_phrase_length() {
    let mut offline = Offline::new(48_000);
    offline.fast_bar();
    offline.engine.arm_bar_aligned_capture(1, 1).unwrap();
    let armed_at = offline.frames;
    let mut started_at = None;
    for _ in 0..65 {
        offline.block(&[0.25; 256]);
        if matches!(
            offline.engine.pending_capture_progress(),
            CapturePhase::Recording { .. }
        ) {
            started_at.get_or_insert(offline.frames - armed_at);
        }
        if matches!(
            offline.engine.pending_capture_progress(),
            CapturePhase::Complete
        ) {
            break;
        }
    }
    let started_at = started_at.expect("capture must start after the count-in");
    assert_eq!(started_at, 9472);
    let captured = offline.engine.take_bar_aligned_capture().unwrap();
    assert_eq!(captured, vec![0.25; 4800]);
    assert_eq!(
        offline.engine.pending_capture_progress(),
        CapturePhase::Idle
    );
    offline.engine.arm_bar_aligned_capture(1, 0).unwrap();
    assert!(offline.engine.arm_bar_aligned_capture(1, 0).is_err());
}

#[test]
fn queued_replay_waits_for_boundary_then_loops() {
    let mut offline = Offline::new(48_000);
    offline.fast_bar();
    let key = Offline::key(0);
    offline
        .engine
        .play_layer_at_next_bar(key, vec![0.2; 48], 1.0, true)
        .unwrap();
    for _ in 0..15 {
        assert_level(&offline.block(&[0.0; 256]), 0.0);
        assert!(!offline.engine.is_layer_assigned(key));
    }
    for _ in 0..10 {
        offline.block(&[0.0; 256]);
    }
    assert!(offline.engine.is_layer_assigned(key));
    assert_level(&offline.block(&[0.0; 2048]), 0.2);
    assert_level(&offline.block(&[0.0; 2048]), 0.2);
}

#[test]
fn tempo_requeue_keeps_current_voice_until_keyed_replacement_boundary() {
    let mut offline = Offline::new(48_000);
    offline.fast_bar();
    let key = Offline::key(0);
    offline
        .engine
        .play_layer(key, vec![0.125; 48], 1.0, true)
        .unwrap();
    offline.engine.host().service().unwrap();
    assert_level(&offline.block(&[0.0; 2048]), 0.125);

    offline.engine.set_tempo(480.0, 1, 4).unwrap();
    offline.engine.set_click_enabled(false).unwrap();
    for level in [0.75, 0.375] {
        offline
            .engine
            .play_layer_at_next_bar_at_sample_rate(key, vec![level; 44], 44_100, 0.5, true)
            .unwrap();
    }
    assert_eq!(offline.engine.pending_layers.len(), 1);
    offline.engine.host().service().unwrap();
    let mut waiting_blocks = 0;
    while !offline.engine.pending_layers.is_empty() {
        assert!(
            waiting_blocks < 64,
            "replacement must reach the new clock boundary"
        );
        assert_level(&offline.block(&[0.0; 256]), 0.125);
        waiting_blocks += 1;
    }
    assert!(waiting_blocks > 1);
    assert_eq!(offline.engine.voice_count(), 1);
    assert_level(&offline.block(&[0.0; 2048]), 0.1875);
    assert_level(&offline.block(&[0.0; 2048]), 0.1875);
}

#[test]
fn reader_finish_drains_and_restart_discards_old_generation() {
    let mut offline = Offline::new(48_000);
    offline.engine.reader_state.stop_stream();
    let event = offline
        .engine
        .reader_state
        .start_stream(
            NonZeroU32::new(48_000).unwrap(),
            NonZeroU32::new(48_000).unwrap(),
            media_channel_config(0.01),
        )
        .unwrap();
    offline
        .engine
        .mount
        .with(|m| {
            m.context()
                .queue_event_for(offline.engine.reader_id.unwrap(), event.into())
        })
        .unwrap();
    offline.engine.host().service().unwrap();
    let input: Vec<f32> = (0..17).map(|i| i as f32 / 32.0).collect();
    offline.process(&input);
    offline.engine.reader_state.finish_stream();
    offline.process(&[0.75; 8]);
    let stats = offline.engine.reader_state.stats().unwrap();
    assert!(stats.finished);
    assert!(!stats.drained);
    assert_eq!(stats.accepted_source_frames, 17);
    let mut captured = vec![0.0; 17];
    assert_eq!(
        offline.engine.reader_state.read_interleaved(&mut captured),
        Some(ReadStatus::Ok)
    );
    assert_eq!(captured, input);
    assert!(offline.engine.reader_state.stats().unwrap().drained);
    offline.engine.reader_state.stop_stream();
    let event = offline
        .engine
        .reader_state
        .start_stream(
            NonZeroU32::new(48_000).unwrap(),
            NonZeroU32::new(48_000).unwrap(),
            media_channel_config(0.01),
        )
        .unwrap();
    offline
        .engine
        .mount
        .with(|m| {
            m.context()
                .queue_event_for(offline.engine.reader_id.unwrap(), event.into())
        })
        .unwrap();
    offline.engine.host().service().unwrap();
    offline.process(&[-0.25; 5]);
    let mut restarted = [0.0; 5];
    assert_eq!(
        offline.engine.reader_state.read_interleaved(&mut restarted),
        Some(ReadStatus::Ok)
    );
    assert_eq!(restarted, [-0.25; 5]);
    assert_eq!(
        offline
            .engine
            .reader_state
            .stats()
            .unwrap()
            .accepted_source_frames,
        5
    );
}

#[test]
fn reader_overflow_aborts_capture_and_next_capture_is_clean() {
    let mut offline = Offline::new(48_000);
    offline.engine.start_free_capture().unwrap();
    for _ in 0..4 {
        offline.process(&[0.25; 8192]);
    }
    let rejected = offline
        .engine
        .reader_state
        .stats()
        .unwrap()
        .rejected_source_frames;
    assert!(rejected > 0);
    assert!(matches!(offline.tick(), Err(EngineError::InputOverflow(n)) if n == rejected));
    assert_eq!(
        offline.engine.pending_capture_progress(),
        CapturePhase::Idle
    );
    assert!(offline.engine.take_bar_aligned_capture().is_none());
    offline.engine.start_free_capture().unwrap();
    offline.block(&[-0.25; 128]);
    offline.engine.stop_free_capture();
    assert_eq!(
        offline.engine.take_bar_aligned_capture().unwrap(),
        vec![-0.25; 128]
    );
}

#[test]
fn hosted_engines_tick_independently_and_stop_only_their_own_audio() {
    let mut offline = Offline::new(48_000);
    let host = offline.engine.host().clone();
    let mut other = Engine::mount(&host).unwrap();
    other.set_click_enabled(false).unwrap();
    let key = Offline::key(0);
    offline
        .engine
        .play_layer(key, vec![0.125; 32], 1.0, true)
        .unwrap();
    other.play_layer(key, vec![0.25; 32], 1.0, true).unwrap();
    offline.engine.tick().unwrap();
    other.tick().unwrap();
    assert_level(&offline.process(&[0.0; 2048]), 0.0);
    host.service().unwrap();
    assert_level(&offline.process(&[0.0; 2048]), 0.375);

    other.stop();
    assert_eq!(host.mount_labels().len(), 1);
    assert!(other.set_click_enabled(true).is_err());
    drop(other);
    host.service().unwrap();
    assert_level(&offline.process(&[0.0; 2048]), 0.125);
}

#[test]
fn stop_clears_capture_and_queued_replay() {
    let mut offline = Offline::new(48_000);
    offline.engine.start_free_capture().unwrap();
    offline.block(&[0.25; 128]);
    offline
        .engine
        .play_layer_at_next_bar(Offline::key(0), vec![0.2; 48], 1.0, true)
        .unwrap();
    offline.engine.stop();
    assert_eq!(
        offline.engine.pending_capture_progress(),
        CapturePhase::Idle
    );
    assert!(!offline.engine.reader_state.is_active());
    assert!(offline.engine.pending_layers.is_empty());
    assert!(offline.engine.take_bar_aligned_capture().is_none());
    drop(offline);
    let mut restarted = Offline::new(44_100);
    restarted.engine.start_free_capture().unwrap();
    restarted.block(&[-0.25; 64]);
    restarted.engine.stop_free_capture();
    assert_eq!(
        restarted.engine.take_bar_aligned_capture().unwrap(),
        vec![-0.25; 64]
    );
    assert_eq!(restarted.engine.sample_rate(), 44_100);
}

#[test]
fn rendered_gain_and_voice_mix_follow_linear_mute_solo_projection() {
    let mut offline = Offline::new(48_000);
    let first = Offline::key(0);
    let second = Offline::key(1);
    offline
        .engine
        .play_layer(first, vec![0.2; 32], 1.0, true)
        .unwrap();
    offline
        .engine
        .play_layer(second, vec![0.3; 32], 1.0, true)
        .unwrap();
    offline.engine.host().service().unwrap();
    assert_level(&offline.block(&[0.0; 2048]), 0.5);
    offline.engine.stop_layer(second).unwrap();
    offline.engine.host().service().unwrap();
    assert_level(&offline.block(&[0.0; 2048]), 0.2);
    offline
        .engine
        .play_layer(second, vec![0.3; 32], 1.0, true)
        .unwrap();
    offline.engine.stop_layer(first).unwrap();
    offline.engine.host().service().unwrap();
    assert_level(&offline.block(&[0.0; 2048]), 0.3);
    offline.engine.set_layer_gain(second, 0.5).unwrap();
    offline.engine.host().service().unwrap();
    assert_level(&offline.block(&[0.0; 2048]), 0.15);
    offline.engine.set_layer_gain(second, 0.0).unwrap();
    offline.engine.host().service().unwrap();
    assert_level(&offline.block(&[0.0; 2048]), 0.0);
    offline.engine.set_layer_gain(second, 1.0).unwrap();
    offline.engine.host().service().unwrap();
    assert_level(&offline.block(&[0.0; 2048]), 0.3);
}

#[test]
fn source_sample_rate_preserves_one_shot_duration_after_device_change() {
    let mut offline = Offline::new(48_000);
    let key = Offline::key(0);
    offline
        .engine
        .play_layer_at_sample_rate(key, vec![0.25; 4410], 44_100, 1.0, false)
        .unwrap();
    offline.engine.host().service().unwrap();
    let mut output = Vec::new();
    for _ in 0..12 {
        output.extend(offline.block(&[0.0; 512]));
    }
    assert!(output[4096 * 2..4352 * 2].iter().all(|v| *v > 0.2));
    assert!(output[5120 * 2..].iter().all(|v| v.abs() < 1e-5));
    offline
        .engine
        .mount
        .with(|m| {
            let state = m
                .context()
                .node_state::<SamplerState>(offline.engine.voice_nodes[&key].node)
                .unwrap();
            assert!(!state.currently_playing());
        })
        .unwrap();
}

#[test]
fn active_voice_limit_rejects_queue_at_admission_and_existing_key_can_restart() {
    let mut offline = Offline::new(48_000);
    offline.fast_bar();
    let keys: Vec<_> = (0..VOICE_POOL_SIZE)
        .map(|index| Offline::key(index as u16))
        .collect();
    for &key in &keys {
        offline
            .engine
            .play_layer(key, vec![0.0; 32], 1.0, true)
            .unwrap();
    }
    offline.engine.host().service().unwrap();
    let extra = Offline::key(32);
    assert!(matches!(
        offline.engine.play_layer(extra, vec![0.0; 32], 1.0, true),
        Err(EngineError::NoFreeVoices)
    ));
    assert!(matches!(
        offline
            .engine
            .play_layer_at_next_bar(extra, vec![0.0; 32], 1.0, true),
        Err(EngineError::NoFreeVoices)
    ));
    assert!(offline.engine.pending_layers.is_empty());
    offline
        .engine
        .play_layer_at_next_bar(keys[0], vec![0.1; 32], 1.0, true)
        .unwrap();
    assert_eq!(offline.engine.pending_layers.len(), 1);
    for _ in 0..25 {
        offline.block(&[0.0; 256]);
    }
    assert_eq!(offline.engine.voice_count(), VOICE_POOL_SIZE);
    assert!(!offline.engine.is_layer_assigned(extra));
    assert_level(&offline.block(&[0.0; 2048]), 0.1);
}

#[test]
fn stopping_one_queued_layer_preserves_other_stored_rate_start_without_resurrection() {
    let mut offline = Offline::new(48_000);
    offline.fast_bar();
    let cancelled = Offline::key(0);
    let retained = Offline::key(1);
    offline
        .engine
        .play_layer_at_next_bar(cancelled, vec![0.5; 48], 1.0, true)
        .unwrap();
    offline
        .engine
        .play_layer_at_next_bar_at_sample_rate(retained, vec![0.125; 44], 44_100, 1.0, true)
        .unwrap();
    offline.engine.stop_layer(cancelled).unwrap();
    assert_eq!(offline.engine.pending_layers.len(), 1);
    assert_eq!(offline.engine.pending_layers[0].key, retained);
    assert_eq!(offline.engine.pending_layers[0].sample_rate, 44_100);
    for _ in 0..25 {
        let output = offline.block(&[0.0; 256]);
        assert!(output.iter().all(|sample| sample.abs() <= 0.126));
        assert!(!offline.engine.is_layer_assigned(cancelled));
    }
    assert!(offline.engine.is_layer_assigned(retained));
    assert_level(&offline.block(&[0.0; 2048]), 0.125);
}

#[test]
fn stopping_all_queued_keys_before_boundary_allows_only_replacement_project_to_sound() {
    let mut offline = Offline::new(48_000);
    offline.fast_bar();
    let old = [Offline::key(0), Offline::key(1)];
    for key in old {
        offline
            .engine
            .play_layer_at_next_bar(key, vec![0.5; 48], 1.0, true)
            .unwrap();
    }
    for key in old {
        offline.engine.stop_layer(key).unwrap();
    }
    assert!(offline.engine.pending_layers.is_empty());
    let replacement = Offline::key(2);
    offline
        .engine
        .play_layer_at_next_bar(replacement, vec![-0.25; 48], 1.0, true)
        .unwrap();
    for _ in 0..25 {
        let output = offline.block(&[0.0; 256]);
        assert!(output.iter().all(|sample| *sample <= 1e-5));
        assert!(
            old.iter()
                .all(|key| !offline.engine.is_layer_assigned(*key))
        );
    }
    assert_eq!(offline.engine.voice_count(), 1);
    assert_level(&offline.block(&[0.0; 2048]), -0.25);
}

#[test]
fn pending_voice_reservations_reject_extra_immediate_or_queued_keys_before_tick() {
    let mut offline = Offline::new(48_000);
    offline.fast_bar();
    let keys: Vec<_> = (0..VOICE_POOL_SIZE)
        .map(|index| Offline::key(index as u16))
        .collect();
    for (index, &key) in keys.iter().enumerate() {
        if index < VOICE_POOL_SIZE / 2 {
            offline
                .engine
                .play_layer(key, vec![0.0; 32], 1.0, true)
                .unwrap();
        } else {
            offline
                .engine
                .play_layer_at_next_bar(key, vec![0.0; 32], 1.0, true)
                .unwrap();
        }
    }
    let extra = Offline::key(32);
    assert!(matches!(
        offline.engine.play_layer(extra, vec![0.5; 32], 1.0, true),
        Err(EngineError::NoFreeVoices)
    ));
    assert!(matches!(
        offline
            .engine
            .play_layer_at_next_bar(extra, vec![0.5; 32], 1.0, true),
        Err(EngineError::NoFreeVoices)
    ));
    let queued = keys[VOICE_POOL_SIZE / 2];
    offline
        .engine
        .play_layer_at_next_bar_at_sample_rate(queued, vec![0.125; 44], 44_100, 1.0, true)
        .unwrap();
    assert_eq!(offline.engine.pending_layers.len(), VOICE_POOL_SIZE / 2);
    let accepted = offline
        .engine
        .pending_layers
        .iter()
        .find(|pending| pending.key == queued)
        .unwrap();
    assert_eq!(accepted.sample_rate, 44_100);
    assert_eq!(accepted.samples, vec![0.125; 44]);
    offline
        .engine
        .stop_layer(keys[VOICE_POOL_SIZE / 2 + 1])
        .unwrap();
    offline
        .engine
        .play_layer(extra, vec![0.0; 32], 1.0, true)
        .unwrap();
    offline.engine.host().service().unwrap();
    for _ in 0..25 {
        offline.block(&[0.0; 256]);
    }
    assert_eq!(offline.engine.voice_count(), VOICE_POOL_SIZE);
    assert!(offline.engine.pending_layers.is_empty());
    assert_level(&offline.block(&[0.0; 2048]), 0.125);
}

#[test]
fn immediate_start_supersedes_older_queued_pcm_for_the_same_key() {
    let mut offline = Offline::new(48_000);
    offline.fast_bar();
    let key = Offline::key(0);
    offline
        .engine
        .play_layer_at_next_bar(key, vec![0.75; 48], 1.0, true)
        .unwrap();
    offline
        .engine
        .play_layer_at_sample_rate(key, vec![0.125; 44], 44_100, 1.0, true)
        .unwrap();
    assert!(offline.engine.pending_layers.is_empty());
    offline.engine.host().service().unwrap();
    for _ in 0..25 {
        offline.block(&[0.0; 256]);
    }
    assert_eq!(offline.engine.voice_count(), 1);
    assert_level(&offline.block(&[0.0; 2048]), 0.125);
}

#[test]
fn completed_capture_survives_later_background_reader_overflow() {
    let mut offline = Offline::new(48_000);
    offline.engine.start_free_capture().unwrap();
    offline.block(&[0.25; 32]);
    offline.engine.stop_free_capture();
    for _ in 0..4 {
        offline.process(&[0.5; 8192]);
    }
    assert!(matches!(offline.tick(), Err(EngineError::InputOverflow(_))));
    assert_eq!(
        offline.engine.pending_capture_progress(),
        CapturePhase::Complete
    );
    assert_eq!(
        offline.engine.take_bar_aligned_capture().unwrap(),
        vec![0.25; 32]
    );
}

#[test]
fn output_only_stream_refuses_both_capture_modes() {
    let mut offline = Offline::with_input_channels(48_000, 0);
    offline
        .engine
        .play_layer(Offline::key(0), vec![0.25; 32], 1.0, true)
        .unwrap();
    offline.engine.host().service().unwrap();
    assert_level(&offline.block(&[0.0; 2048]), 0.25);
    assert!(!offline.engine.input_available());
    assert!(matches!(
        offline.engine.start_free_capture(),
        Err(EngineError::InputUnavailable)
    ));
    assert!(matches!(
        offline.engine.arm_bar_aligned_capture(1, 1),
        Err(EngineError::InputUnavailable)
    ));
    assert_eq!(
        offline.engine.pending_capture_progress(),
        CapturePhase::Idle
    );
    assert!(offline.engine.take_bar_aligned_capture().is_none());
    let mut input = Offline::new(48_000);
    assert!(input.engine.input_available());
    input.engine.stop();
    assert!(!input.engine.input_available());
}

fn ramp(start_frame: u64, frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|i| (start_frame + i as u64) as f32)
        .collect()
}

#[test]
fn tempo_change_rearms_waiting_capture_on_the_restarted_grid() {
    let mut offline = Offline::new(48_000);
    offline.engine.set_tempo(300.0, 1, 4).unwrap();
    offline.engine.set_click_enabled(false).unwrap();
    offline.block(&[0.0; 256]);
    offline.block(&[0.0; 256]);
    assert_eq!(offline.engine.samples_per_bar(), 9600);
    while offline.engine.click_in_bar_phase().unwrap() < 8000 {
        offline.block(&[0.0; 256]);
    }
    offline.engine.arm_bar_aligned_capture(1, 0).unwrap();
    offline.engine.set_tempo(600.0, 1, 4).unwrap();
    offline.engine.set_click_enabled(false).unwrap();
    let changed_at = offline.frames;
    let mut started_at = None;
    for _ in 0..80 {
        let batch = ramp(offline.frames, 256);
        offline.block(&batch);
        if matches!(
            offline.engine.pending_capture_progress(),
            CapturePhase::Recording { .. } | CapturePhase::Complete
        ) {
            started_at.get_or_insert(offline.frames - changed_at);
        }
        if offline.engine.pending_capture_progress() == CapturePhase::Complete {
            break;
        }
    }
    let started_at = started_at.expect("capture must start on the new grid");
    assert!(
        started_at >= 4800,
        "re-armed capture started {started_at} frames after the tempo change; \
         a stale pre-restart phase was read as a bar wrap"
    );
    let captured = offline.engine.take_bar_aligned_capture().unwrap();
    assert_eq!(captured.len(), 4800, "phrase length follows the new bar");
}

fn click_origin(offline: &Offline) -> u64 {
    offline.frames - offline.engine.click_in_bar_phase().unwrap() as u64
}

#[test]
fn drained_input_start_feeds_the_whole_overshooting_batch() {
    let mut offline = Offline::new(48_000);
    offline.fast_bar();
    assert_eq!(click_origin(&offline), 256);
    assert_eq!(offline.frames, 512);
    offline.engine.arm_bar_aligned_capture(1, 0).unwrap();
    let boundary = 5056;
    let mut started_batch = None;
    while started_batch.is_none() {
        let batch_start = offline.frames;
        offline.block(&ramp(batch_start, 1000));
        if !matches!(
            offline.engine.pending_capture_progress(),
            CapturePhase::Waiting { .. }
        ) {
            started_batch = Some(batch_start);
        }
        assert!(offline.frames <= 8000, "capture never started");
    }
    let batch_start = started_batch.unwrap();
    assert_eq!(batch_start, 4512);
    assert_eq!(
        boundary - batch_start,
        544,
        "frames of pre-boundary overshoot"
    );
    assert_eq!(
        offline.engine.pending_capture_progress(),
        CapturePhase::Recording {
            progress: 1000.0 / 4800.0
        }
    );
    while offline.engine.pending_capture_progress() != CapturePhase::Complete {
        let start = offline.frames;
        offline.block(&ramp(start, 1000));
    }
    let captured = offline.engine.take_bar_aligned_capture().unwrap();
    assert_eq!(captured.len(), 4800);
    assert_eq!(captured[0], 4512.0, "phrase begins at the observing batch");
    assert_eq!(captured[4799], 4512.0 + 4799.0);
}

#[test]
fn wait_only_start_begins_with_an_empty_capture() {
    let mut offline = Offline::new(48_000);
    offline.fast_bar();
    offline.engine.arm_bar_aligned_capture(1, 0).unwrap();
    loop {
        let batch_start = offline.frames;
        let batch = ramp(batch_start, 1000);
        offline.process(&batch);
        if batch_start == 4512 {
            offline.engine.reader_state.discard_frames();
            assert_eq!(offline.engine.reader_state.available_frames(), 0);
        }
        offline.tick().unwrap();
        if batch_start == 4512 {
            break;
        }
        assert!(matches!(
            offline.engine.pending_capture_progress(),
            CapturePhase::Waiting { .. }
        ));
    }
    assert_eq!(
        offline.engine.pending_capture_progress(),
        CapturePhase::Recording { progress: 0.0 }
    );
    while offline.engine.pending_capture_progress() != CapturePhase::Complete {
        let start = offline.frames;
        offline.block(&ramp(start, 1000));
    }
    let captured = offline.engine.take_bar_aligned_capture().unwrap();
    assert_eq!(captured.len(), 4800);
    assert_eq!(
        captured[0], 5512.0,
        "first frame drained after the observing tick"
    );
    assert_eq!(captured[4799], 5512.0 + 4799.0);
}

#[test]
fn queued_replay_starts_when_sparse_ticks_miss_the_bar_wrap() {
    let mut offline = Offline::new(48_000);
    offline.fast_bar();
    for _ in 0..4 {
        offline.block(&[0.0; 256]);
    }
    let key = Offline::key(0);
    offline
        .engine
        .play_layer_at_next_bar(key, vec![0.2; 48], 1.0, true)
        .unwrap();
    offline.block(&[0.0; 3600]);
    offline.block(&[0.0; 3600]);
    assert!(offline.engine.is_layer_assigned(key));
    assert_eq!(offline.engine.pending_layer_count(), 0);
    assert_level(&offline.block(&[0.0; 2048]), 0.2);
}

#[test]
fn queued_replay_rearms_deadline_after_tempo_restart() {
    let mut offline = Offline::new(48_000);
    offline.fast_bar();
    for _ in 0..4 {
        offline.block(&[0.0; 256]);
    }
    let key = Offline::key(0);
    offline
        .engine
        .play_layer_at_next_bar(key, vec![0.2; 48], 1.0, true)
        .unwrap();
    offline.engine.set_tempo(300.0, 1, 4).unwrap();
    offline.engine.set_click_enabled(false).unwrap();
    offline.engine.host().service().unwrap();
    for _ in 0..4 {
        offline.block(&[0.0; 256]);
    }
    offline.block(&[0.0; 4800]);
    assert!(!offline.engine.is_layer_assigned(key));
    offline.block(&[0.0; 4800]);
    assert!(offline.engine.is_layer_assigned(key));
    assert_level(&offline.block(&[0.0; 2048]), 0.2);
}

#[test]
fn repeated_input_overflow_still_services_playback_and_stop_graph_changes() {
    let mut offline = Offline::new(48_000);
    let key = Offline::key(0);
    offline
        .engine
        .play_layer(key, vec![0.375; 48_000], 1.0, true)
        .unwrap();
    for _ in 0..4 {
        offline.process(&[0.25; 8192]);
    }
    assert!(matches!(offline.tick(), Err(EngineError::InputOverflow(_))));
    let audible = offline.process(&[0.0; 4096]);
    assert_level(&audible, 0.375);
    offline.engine.stop_layer(key).unwrap();
    for _ in 0..4 {
        offline.process(&[0.25; 8192]);
    }
    assert!(matches!(offline.tick(), Err(EngineError::InputOverflow(_))));
    let stopped = offline.process(&[0.0; 4096]);
    assert_level(&stopped, 0.0);
}

#[test]
fn an_output_only_graph_plays_layers_and_refuses_capture() {
    let mut graph = graph_config();
    graph.num_graph_inputs = ChannelCount::ZERO;
    let host = AudioHost::offline(graph, 48_000, 0, 2).unwrap();
    let mut engine = Engine::mount(&host).unwrap();
    assert!(engine.reader_id.is_none());
    engine.set_click_enabled(false).unwrap();
    engine
        .play_layer(Offline::key(0), vec![0.25; 32], 1.0, true)
        .unwrap();
    host.service_with(|_| engine.tick().unwrap()).unwrap();
    let mut out = [0.0; 1024];
    host.render(&[], &mut out).unwrap();
    assert_level(&out, 0.25);
    assert!(!engine.input_available());
    assert!(matches!(
        engine.start_free_capture(),
        Err(EngineError::InputUnavailable)
    ));
    assert!(matches!(
        engine.arm_bar_aligned_capture(1, 0),
        Err(EngineError::InputUnavailable)
    ));
}
