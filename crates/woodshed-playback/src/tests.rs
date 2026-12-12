use super::*;
use std::sync::atomic::Ordering;
use std::cell::Cell;
use std::rc::Rc;

/// Production graph/control and analyzer construction with device opens
/// replaced. Request routes still run; no native devices are needed.
fn backend(factory: InputFactory) -> CpalBackend {
    CpalBackend::offline_with_input(factory)
}

mod output_recovery;

fn render(audio: &mut CpalBackend, frames: usize) {
    audio.process_for_test(frames);
}

#[test]
fn admitted_card_silence_retires_the_previous_preview_and_requires_output() {
    let mut audio = CpalBackend::offline_for_test();
    audio.admit_card_preview(&(vec![440.0], 1.0, 0.0)).unwrap();
    let began = std::time::Instant::now();
    while audio.preview_voice_count() == 0 {
        assert!(began.elapsed() < std::time::Duration::from_secs(2));
        render(&mut audio, 128);
        std::thread::yield_now();
    }
    audio.admit_card_preview(&(Vec::new(), 0.0, 0.0)).unwrap();
    render(&mut audio, 128);
    assert_eq!(audio.preview_voice_count(), 0);
    assert!(!audio.preview_busy());
    audio.output = None;
    assert!(audio.admit_card_preview(&(Vec::new(), 0.0, 0.0)).is_err());
}

#[test]
fn observed_audition_credits_only_actual_complete_admission_and_preserves_output_on_refusal() {
    use woodshed_core::audio::AudioRequest;
    use woodshed_views::stage::UiState;
    fn request(ui: &mut UiState) -> woodshed_core::audio::AuditionRequest {
        ui.request_preview();
        match ui.audio_requests.pop().unwrap() {
            AudioRequest::Audition(request) => request,
            _ => panic!("observed catalog audition"),
        }
    }
    let mut ui = UiState::new();
    let mut audio = CpalBackend::offline_for_test();
    let runtime = audio.output_observation_id();
    let accepted = request(&mut ui);
    assert!(ui.practice_history.is_empty());
    crate::service_audition_request(&mut ui, &mut audio, &accepted);
    assert_eq!(ui.practice_history.len(), 1);
    let began = std::time::Instant::now();
    while audio.preview_voice_count() == 0 {
        assert!(began.elapsed() < std::time::Duration::from_secs(2));
        render(&mut audio, 128);
        std::thread::yield_now();
    }
    let starts = audio.output_snapshot().unwrap().preview_starts;
    for pitches in [
        vec![],
        vec![f32::NAN],
        vec![440.0, -1.0],
        vec![f32::INFINITY],
    ] {
        let mut refused = request(&mut ui);
        refused.preview.0 = pitches;
        crate::service_audition_request(&mut ui, &mut audio, &refused);
        assert_eq!(ui.practice_history.len(), 1);
        assert!(ui.audition_notice.is_some());
        assert!(audio.preview_voice_count() > 0);
        assert_eq!(audio.output_snapshot().unwrap().preview_starts, starts);
    }
    let mut too_large = request(&mut ui);
    too_large.preview.1 = 1.0e10;
    crate::service_audition_request(&mut ui, &mut audio, &too_large);
    assert_eq!(ui.practice_history.len(), 1);
    assert!(
        ui.audition_notice
            .as_ref()
            .unwrap()
            .contains("resource bounds")
    );
    assert_eq!(audio.output_observation_id(), runtime);
    assert!(audio.preview_voice_count() > 0);
    let retry = request(&mut ui);
    crate::service_audition_request(&mut ui, &mut audio, &retry);
    assert_eq!(ui.practice_history.len(), 2);
    assert!(ui.audition_notice.is_none());
    crate::service_audition_request(&mut ui, &mut audio, &retry);
    assert_eq!(ui.practice_history.len(), 2);
    let stale = request(&mut ui);
    let stored = ui.to_persisted();
    ui.apply_persisted(&stored, ui.app_settings.clone());
    crate::service_audition_request(&mut ui, &mut audio, &stale);
    assert_eq!(ui.practice_history.len(), 2);
    assert!(ui.audition_notice.is_none());
    let unavailable = request(&mut ui);
    audio.output = None;
    crate::service_audition_request(&mut ui, &mut audio, &unavailable);
    assert_eq!(ui.practice_history.len(), 2);
    assert!(ui.audition_notice.as_ref().unwrap().contains("unavailable"));
}

#[test]
fn ordinary_synchronization_and_polls_do_not_open_microphone() {
    let mut audio = backend(Box::new(|| panic!("unexpected microphone open")));
    for _ in 0..10 {
        // These are the backend operations ordinary UI dispatch and frame
        // polling perform, including an appearance edit with tuner off.
        audio.set_metronome(TransportState::default());
        audio.set_tuner_enabled(false);
        audio.set_song(&SongDoc::default());
        audio.set_song_transport(false);
        audio.song_set_record_replace(false);
        audio.preview_note(440.0, 0.1);
        audio.preview_pitches(&[440.0], 0.1, 0.0);
        assert!(audio.tuner_reading().is_none());
        assert_eq!(audio.calibration_poll(), CalibrationStatus::Unavailable);
        audio.calibration_cancel();
        audio.song_stop_record();
        render(&mut audio, 256);
    }
    assert!(audio.input.is_none());
    assert!(audio.error().is_none());
}

#[test]
fn each_input_feature_can_open_the_one_shared_session() {
    for first in 0..3 {
        let attempts = Rc::new(Cell::new(0));
        let counter = Rc::clone(&attempts);
        let mut audio = backend(Box::new(move || {
            counter.set(counter.get() + 1);
            successful_input()
        }));
        match first {
            0 => audio.set_tuner_enabled(true),
            1 => audio.calibration_start(),
            _ => audio.song_arm_record(0),
        }
        assert_eq!(attempts.get(), 1);
        let input = audio.input.as_ref().unwrap();
        let tuner = input.tuner.clone();
        let capture = input.capture.clone();
        audio.set_tuner_enabled(true);
        audio.calibration_start();
        audio.song_arm_record(0);
        assert_eq!(attempts.get(), 1);
        assert!(tuner.is_enabled());
        assert!(capture.is_enabled());
        assert_eq!(capture.source_rate(), 48_000);
        assert!(audio.capture_attached);
        assert!(
            audio
                .input
                .as_ref()
                .unwrap()
                .capture
                .take_consumer()
                .is_none()
        );
        audio.set_tuner_enabled(false);
        assert!(!tuner.is_enabled());
        assert!(capture.is_enabled());
        audio.song_stop_record();
        render(&mut audio, 32);
        assert!(!capture.is_enabled());
        audio.set_tuner_enabled(true);
        assert_eq!(attempts.get(), 1);
        assert!(tuner.is_enabled());
    }
}

#[test]
fn availability_keeps_stream_facts_independent_of_input_and_operation_failures() {
    let attempts = Rc::new(Cell::new(0));
    let count = attempts.clone();
    let mut audio = backend(Box::new(move || {
        count.set(count.get() + 1);
        if count.get() == 1 {
            Err("microphone permission refused".into())
        } else {
            successful_input()
        }
    }));
    assert_eq!(
        audio.availability(),
        AudioAvailability {
            output: AudioStreamStatus::Offline,
            input: AudioStreamStatus::Unopened,
            tuner_active: false
        }
    );
    audio.set_tuner_enabled(true);
    assert_eq!(audio.availability().output, AudioStreamStatus::Offline);
    assert!(
        matches!(audio.availability().input, AudioStreamStatus::Failed(ref reason) if reason.contains("permission refused"))
    );
    for _ in 0..10 {
        audio.set_tuner_enabled(true);
        audio.service();
    }
    assert_eq!(attempts.get(), 1);
    audio.set_tuner_enabled(false);
    audio.set_tuner_enabled(true);
    assert_eq!(audio.availability().input, AudioStreamStatus::Admitted);
    assert!(audio.availability().tuner_active);
    audio.set_tuner_enabled(false);
    assert_eq!(audio.availability().input, AudioStreamStatus::Admitted);
    assert!(!audio.availability().tuner_active);
    // This is an operation refusal on a still-present software output,
    // rather than a device-stream failure.
    audio.preview_note(440.0, f32::NAN);
    assert!(
        audio
            .error()
            .is_some_and(|reason| reason.contains("finite duration"))
    );
    assert_eq!(audio.availability().output, AudioStreamStatus::Offline);
    audio.native_output = true;
    assert!(
        matches!(audio.availability().output, AudioStreamStatus::Failed(_)),
        "a retired native stream cannot be claimed admitted"
    );
}

#[test]
fn post_admission_input_failure_wakes_and_requires_fresh_explicit_reenable() {
    use std::sync::atomic::AtomicUsize;
    let attempts = Rc::new(Cell::new(0));
    let count = attempts.clone();
    let mut audio = backend(Box::new(move || {
        count.set(count.get() + 1);
        successful_input()
    }));
    audio.set_tuner_enabled(true);
    let old_health = audio.input.as_ref().unwrap().health.clone();
    let wakes = Arc::new(AtomicUsize::new(0));
    let wake_count = wakes.clone();
    // Install the same native health wake without creating an output
    // heartbeat; input callbacks must independently wake an idle host.
    old_health.set_wake(Arc::new(move || {
        wake_count.fetch_add(1, Ordering::SeqCst);
    }));
    old_health.report_failure("microphone disconnected");
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert!(
        !audio.availability().tuner_active,
        "known failure blocks listening before service"
    );
    assert!(
        matches!(audio.availability().input, AudioStreamStatus::Failed(ref reason) if reason.contains("disconnected"))
    );
    assert!(audio.tuner_reading().is_none());
    for _ in 0..10 {
        audio.service();
        audio.set_tuner_enabled(true);
    }
    assert_eq!(attempts.get(), 1);
    assert_eq!(audio.availability().output, AudioStreamStatus::Offline);
    audio.set_tuner_enabled(false);
    audio.set_tuner_enabled(true);
    assert_eq!(attempts.get(), 2);
    assert!(audio.availability().tuner_active);
    assert_eq!(audio.availability().input, AudioStreamStatus::Admitted);
    assert!(
        old_health.failure().is_some(),
        "retired health never becomes valid again"
    );
    assert!(audio.input.as_ref().unwrap().health.failure().is_none());
}

#[test]
fn input_failure_retires_a_running_calibration_without_reopening() {
    let attempts = Rc::new(Cell::new(0));
    let count = attempts.clone();
    let mut audio = backend(Box::new(move || {
        count.set(count.get() + 1);
        successful_input()
    }));
    audio.calibration_start();
    render(&mut audio, 32);
    assert_eq!(
        audio.calib.phase(),
        woodshed_audio::calibration::CalibrationPhase::Running
    );
    assert!(audio.output_snapshot().unwrap().click_playing);
    audio
        .input
        .as_ref()
        .unwrap()
        .health
        .report_failure("microphone disconnected during calibration");
    // Poll must refuse retained onset history even before ordinary service.
    assert_eq!(audio.calibration_poll(), CalibrationStatus::Unavailable);
    assert_eq!(
        audio.calib.phase(),
        woodshed_audio::calibration::CalibrationPhase::Idle
    );
    assert!(!audio.input.as_ref().unwrap().onset.is_enabled());
    render(&mut audio, 32);
    assert!(!audio.output_snapshot().unwrap().click_playing);
    for _ in 0..5 {
        audio.service();
        assert_eq!(audio.calibration_poll(), CalibrationStatus::Unavailable);
    }
    assert_eq!(attempts.get(), 1);
    assert_eq!(audio.availability().output, AudioStreamStatus::Offline);
    assert!(matches!(
        audio.availability().input,
        AudioStreamStatus::Failed(_)
    ));
}

#[test]
fn failed_tuner_enable_is_visible_and_only_explicit_reenable_retries() {
    let attempts = Rc::new(Cell::new(0));
    let counter = Rc::clone(&attempts);
    let mut audio = backend(Box::new(move || {
        counter.set(counter.get() + 1);
        if counter.get() == 1 {
            Err("audio input: no microphone".into())
        } else {
            successful_input()
        }
    }));
    audio.set_tuner_enabled(true);
    assert_eq!(audio.error(), Some("audio input: no microphone"));
    assert!(audio.tuner_reading().is_none());
    for _ in 0..10 {
        audio.set_tuner_enabled(true);
        audio.set_metronome(TransportState::default());
    }
    assert_eq!(attempts.get(), 1);
    audio.set_tuner_enabled(false);
    assert_eq!(attempts.get(), 1);
    audio.set_tuner_enabled(true);
    assert_eq!(attempts.get(), 2);
    assert!(audio.input.as_ref().unwrap().tuner.is_enabled());
    assert!(audio.error().is_none());
}

#[test]
fn explicit_calibration_and_recording_requests_retry_without_losing_output_error() {
    let attempts = Rc::new(Cell::new(0));
    let counter = Rc::clone(&attempts);
    let mut audio = backend(Box::new(move || {
        counter.set(counter.get() + 1);
        if counter.get() <= 2 {
            Err("audio input: unavailable".into())
        } else {
            successful_input()
        }
    }));
    audio.initial_error = Some("audio output: unavailable".into());
    audio.error = audio.initial_error.clone();
    audio.calibration_start();
    assert_eq!(attempts.get(), 1);
    assert_eq!(audio.calibration_poll(), CalibrationStatus::Unavailable);
    audio.song_arm_record(0);
    assert_eq!(attempts.get(), 2);
    assert!(audio.input.is_none());
    assert!(!audio.song_recording());
    assert_eq!(
        audio.error(),
        Some("audio output: unavailable; audio input: unavailable")
    );
    audio.song_arm_record(0);
    assert_eq!(attempts.get(), 3);
    assert!(audio.input.as_ref().unwrap().capture.is_enabled());
    assert_eq!(audio.error(), Some("audio output: unavailable"));
}

#[test]
fn recording_retry_restores_pending_tuner_enable_on_same_session() {
    let attempts = Rc::new(Cell::new(0));
    let counter = Rc::clone(&attempts);
    let mut audio = backend(Box::new(move || {
        counter.set(counter.get() + 1);
        if counter.get() == 1 {
            Err("audio input: unavailable".into())
        } else {
            successful_input()
        }
    }));
    audio.set_tuner_enabled(true);
    assert!(audio.input.is_none());
    audio.song_arm_record(0);
    let input = audio.input.as_ref().unwrap();
    assert!(input.tuner.is_enabled());
    assert!(input.capture.is_enabled());
    audio.set_tuner_enabled(true);
    assert_eq!(attempts.get(), 2);
    assert!(audio.error().is_none());
}

fn owned_plan(owner: u64) -> LoopPlan {
    LoopPlan {
        owner: woodshed_core::working_sets::WorkingSetId(owner.into()),
        name: "Owned backing".into(),
        one_shot: false,
        click: false,
        segments: vec![woodshed_core::loop_plan::LoopSegment {
            seconds: None,
            id: LoopSegmentId {
                set: woodshed_core::working_sets::WorkingSetId(owner.into()),
                card: woodshedding::rehearsal::CardId(7),
            },
            label: "Authored Card".into(),
            bpm: 113.5,
            beats: 5,
            bars: 3,
            pitches_hz: vec![217.3, 281.6, 336.2],
            phrase: None,
        }],
    }
}

fn stored_take(owner: u64, rate: u32, value: f32) -> CaptureSnapshot {
    let plan = owned_plan(owner);
    let segment = &plan.segments[0];
    let bar = Bar {
        bpm: segment.bpm,
        time_signature: TimeSignature::new(segment.beats, 4),
        length: segment.bars,
        ..Bar::default()
    };
    CaptureSnapshot {
        seconds: None,
        legacy_clock: false,
        id: segment.id,
        bpm: segment.bpm,
        beats: segment.beats,
        bars: segment.bars,
        buffer: woodshed_audio::SampleBuffer::new(
            vec![value; bar.duration_samples(rate as f32) as usize],
            rate,
        ),
    }
}

#[test]
fn wav_snapshot_retains_completed_pcm_and_refuses_armed_capture() {
    let mut audio = backend(Box::new(successful_input));
    let take = stored_take(1, 48_000, 0.25);
    audio.restore_loop_captures(vec![take.clone()]).unwrap();
    audio.set_loop_plan(&owned_plan(1)).unwrap();
    render(&mut audio, 32);
    let (frozen, rate) = audio.export_backing().unwrap();
    assert_eq!(rate, 48_000);
    assert!(Arc::ptr_eq(
        &frozen.bars[0].audio_buffer.as_ref().unwrap().data,
        &take.buffer.data
    ));
    assert!(audio.input.is_none());
    audio.clear_stored_capture(take.id).unwrap();
    assert_eq!(frozen.bars[0].audio_buffer.as_ref().unwrap().data[0], 0.25);
    assert!(
        audio.output.as_ref().unwrap().song().bars[0]
            .audio_buffer
            .is_none()
    );
    render(&mut audio, 32);
    audio.loop_arm_record(take.id).unwrap();
    assert!(audio.export_backing().unwrap_err().contains("armed"));
    assert_eq!(frozen.bars[0].audio_buffer.as_ref().unwrap().data[0], 0.25);
}

#[test]
fn selected_card_recording_stays_on_its_owner_and_preserves_neighbor_takes() {
    use woodshed_audio::{Analyzer, LooperCaptureAnalyzer, PitchAnalyzer};
    let mut producer = LooperCaptureAnalyzer::new();
    producer.prepare(48_000);
    let capture = producer.handle();
    let mut audio = backend(Box::new(move || {
        Ok(InputSession {
            _stream: InputStream::Test,
            health: InputHealth::default(),
            tuner: PitchAnalyzer::new().handle(),
            onset: OnsetAnalyzer::new().handle(),
            capture: capture.clone(),
        })
    }));
    let mut plan = owned_plan(1);
    let base = plan.segments[0].clone();
    plan.segments = (0..3)
        .map(|index| {
            let mut segment = base.clone();
            segment.id.card = woodshedding::rehearsal::CardId((index + 7) as u128);
            // Accelerated deterministic musical clocks keep this host-route
            // test small; the processor suite covers authored Bars/Seconds.
            segment.bpm = 6_000.0;
            segment.beats = index as u8 + 1;
            segment.bars = 1;
            segment
        })
        .collect();
    let old: Vec<_> = [0usize, 2]
        .into_iter()
        .map(|index| {
            let segment = &plan.segments[index];
            let bar = Bar {
                bpm: segment.bpm,
                time_signature: TimeSignature::new(segment.beats, 4),
                length: segment.bars,
                ..Default::default()
            };
            CaptureSnapshot {
                id: segment.id,
                bpm: segment.bpm,
                beats: segment.beats,
                bars: segment.bars,
                seconds: None,
                legacy_clock: false,
                buffer: woodshed_audio::SampleBuffer::new(
                    vec![
                        if index == 0 { 0.25 } else { -0.25 };
                        bar.duration_samples(48_000.0) as usize
                    ],
                    48_000,
                ),
            }
        })
        .collect();
    audio.restore_loop_captures(old.clone()).unwrap();
    audio.set_loop_plan(&plan).unwrap();
    render(&mut audio, 32);
    audio.loop_arm_record(plan.segments[1].id).unwrap();
    audio.set_song_transport(true);
    for _ in 0..4_000 {
        producer.process(&[0.0625], 48_000.0, std::time::Instant::now());
        render(&mut audio, 1);
        let observed = audio.recorder_observation(None);
        if observed.recording_bar.is_some() {
            assert_eq!(observed.recording_bar, Some(1));
            assert_eq!(observed.capture_target, Some(1));
        }
    }
    assert_eq!(audio.recorder_observation(None).recording_bar, Some(1));
    assert!(!audio.output_snapshot().unwrap().capture_invalid);
    audio.loop_stop_record();
    render(&mut audio, 32);
    let takes = audio.capture_snapshot();
    assert_eq!(takes.len(), 3);
    let selected = takes
        .iter()
        .find(|take| take.id == plan.segments[1].id)
        .unwrap();
    assert_eq!(selected.buffer.len(), 960);
    assert!(selected.buffer.data.iter().all(|sample| *sample > 0.0));
    for prior in old {
        let retained = takes.iter().find(|take| take.id == prior.id).unwrap();
        assert!(Arc::ptr_eq(&retained.buffer.data, &prior.buffer.data));
    }
}

#[test]
fn recorder_observation_uses_completed_pcm_without_input_or_export_and_freezes_arm_target() {
    let mut audio = backend(Box::new(|| successful_input()));
    let take = stored_take(1, 48000, 0.25);
    audio.restore_loop_captures(vec![take.clone()]).unwrap();
    let plan = owned_plan(1);
    audio.set_loop_plan(&plan).unwrap();
    render(&mut audio, 32);
    let first = audio.recorder_observation(None);
    assert_eq!(first.plan, Some(plan.clone()));
    assert!(Arc::ptr_eq(
        &first.buffers[0].as_ref().unwrap().samples,
        &take.buffer.data
    ));
    assert_eq!(first.input_rate, None);
    assert!(audio.input.is_none());
    assert_eq!(audio.recorder_observation(None), first);
    audio.loop_arm_record(plan.segments[0].id).unwrap();
    let armed = audio.recorder_observation(None);
    assert_eq!(armed.capture_target, Some(0));
    assert!(armed.capture_busy);
    assert!(armed.recording_bar.is_none());
    assert_eq!(armed.input_rate, Some(48000));
    assert!(audio.export_backing().is_err());
    // A failed or pending stop is not an invented idle observation.
    audio.loop_stop_record();
    let pending = audio.recorder_observation(None);
    assert!(pending.capture_busy);
    assert_eq!(pending.capture_target, Some(0));
}

#[test]
fn reordering_saved_bars_keeps_pcm_on_its_original_occurrence() {
    let mut audio = backend(Box::new(|| panic!("reordering opened input")));
    let mut doc = SongDoc::default();
    doc.bars = vec![Default::default(), Default::default()];
    audio.try_set_song(&doc).unwrap();
    let mut accepted = audio.output.as_ref().unwrap().song();
    let captured = woodshed_audio::SampleBuffer::new(
        vec![0.1; accepted.bars[0].duration_samples(48_000.0) as usize],
        48_000,
    );
    accepted.bars[0].audio_buffer = Some(captured.clone());
    audio.output.as_mut().unwrap().set_song(accepted).unwrap();
    render(&mut audio, 32);
    doc.move_bar(0, 1);
    doc.duplicate(1);
    audio.try_set_song(&doc).unwrap();
    render(&mut audio, 32);
    let reopened = audio.output.as_ref().unwrap().song();
    assert!(reopened.bars[0].audio_buffer.is_none());
    assert!(Arc::ptr_eq(
        &reopened.bars[1].audio_buffer.as_ref().unwrap().data,
        &captured.data
    ));
    assert!(reopened.bars[2].audio_buffer.is_none());
}

#[test]
fn stale_stop_epoch_cannot_cancel_a_new_take_on_the_same_start_bar() {
    let mut audio = backend(Box::new(successful_input));
    let plan = owned_plan(1);
    audio.set_loop_plan(&plan).unwrap();
    render(&mut audio, 32);
    audio.loop_arm_record(plan.segments[0].id).unwrap();
    let first = audio.recorder_capture_epoch;
    assert!(
        audio
            .recorder_stop_capture(0, first.wrapping_sub(1))
            .is_err()
    );
    assert!(audio.loop_capture_busy());
    assert!(audio.recorder_stop_capture(0, first).is_ok());
    assert!(audio.loop_capture_busy());
    render(&mut audio, 32);
    assert!(!audio.loop_capture_busy());
    audio.loop_arm_record(plan.segments[0].id).unwrap();
    let second = audio.recorder_capture_epoch;
    assert_ne!(first, second);
    assert!(audio.recorder_stop_capture(0, first).is_err());
    assert!(audio.loop_capture_busy());
    assert_eq!(audio.recorder_observation(None).capture_epoch, Some(second));
    assert!(audio.recorder_stop_capture(0, second).is_ok());
}

fn quota_bank(count: u64, frames: usize, rate: u32) -> Vec<CaptureSnapshot> {
    let buffer = woodshed_audio::SampleBuffer::new(vec![0.25; frames], rate);
    (1..=count)
        .map(|card| CaptureSnapshot {
            seconds: None,
            legacy_clock: false,
            id: LoopSegmentId {
                set: woodshed_core::working_sets::WorkingSetId(2),
                card: woodshedding::rehearsal::CardId(card as u128),
            },
            bpm: 60.0 * rate as f32 / frames as f32,
            beats: 1,
            bars: 1,
            buffer: buffer.clone(),
        })
        .collect()
}

#[test]
fn set_arm_quota_refuses_count_and_frames_before_either_route_opens_input() {
    for frame_quota in [false, true] {
        for song_route in [false, true] {
            let attempts = Rc::new(Cell::new(0));
            let observed = attempts.clone();
            let mut audio = backend(Box::new(move || {
                observed.set(observed.get() + 1);
                successful_input()
            }));
            let takes = if frame_quota {
                quota_bank(255, 65536, 48000)
            } else {
                quota_bank(256, 500, 1000)
            };
            audio.restore_loop_captures(takes).unwrap();
            let plan = owned_plan(1);
            audio.set_loop_plan(&plan).unwrap();
            render(&mut audio, 32);
            let snapshots = audio.capture_snapshot();
            let before = audio.output_snapshot().unwrap();
            let error = if song_route {
                audio.song_arm_record(0);
                audio.error().unwrap().to_owned()
            } else {
                audio.loop_arm_record(plan.segments[0].id).unwrap_err()
            };
            assert!(error.contains(if frame_quota { "16777216" } else { "256" }));
            assert_eq!(attempts.get(), 0);
            assert!(audio.input.is_none());
            assert!(!audio.capture_attached);
            assert!(!audio.loop_capture_busy());
            assert_eq!(audio.captures.plan, Some(plan));
            assert_eq!(audio.output_snapshot().unwrap(), before);
            let after = audio.capture_snapshot();
            assert_eq!(after.len(), snapshots.len());
            for (old, new) in snapshots.iter().zip(&after) {
                assert_eq!(old.id, new.id);
                assert!(Arc::ptr_eq(&old.buffer.data, &new.buffer.data));
            }
            assert!(
                audio.output.as_ref().unwrap().song().bars[0]
                    .audio_buffer
                    .is_none()
            );
        }
    }
}

#[test]
fn set_arm_can_replace_the_same_id_at_the_exact_stored_quota() {
    let attempts = Rc::new(Cell::new(0));
    let observed = attempts.clone();
    let mut audio = backend(Box::new(move || {
        observed.set(observed.get() + 1);
        successful_input()
    }));
    let mut takes = quota_bank(255, 65536, 48000);
    let mut plan = owned_plan(1);
    plan.segments[0].bpm = 60.0 * 48000.0 / 65536.0;
    plan.segments[0].beats = 1;
    plan.segments[0].bars = 1;
    let pcm = takes[0].buffer.clone();
    takes.push(CaptureSnapshot {
        seconds: None,
        legacy_clock: false,
        id: plan.segments[0].id,
        bpm: plan.segments[0].bpm,
        beats: 1,
        bars: 1,
        buffer: pcm.clone(),
    });
    audio.restore_loop_captures(takes).unwrap();
    audio.set_loop_plan(&plan).unwrap();
    render(&mut audio, 32);
    audio.loop_arm_record(plan.segments[0].id).unwrap();
    assert_eq!(attempts.get(), 1);
    assert!(audio.loop_capture_busy());
    assert_eq!(audio.capture_snapshot().len(), 256);
    let stored = audio
        .capture_snapshot()
        .into_iter()
        .find(|take| take.id == plan.segments[0].id)
        .unwrap();
    assert!(Arc::ptr_eq(&stored.buffer.data, &pcm.data));
    audio.loop_stop_record();
    render(&mut audio, 32);
}

#[test]
fn restoring_set_custody_leaves_saved_output_and_compatibility_pcm_untouched() {
    let mut audio = backend(Box::new(|| panic!("capture hydration opened input")));
    let mut saved = Song::new();
    let id = woodshed_core::song::BarId::fresh();
    audio.captures.saved_bar_order = vec![id];
    saved.name = "Saved backing".into();
    let legacy = woodshed_audio::SampleBuffer::new(
        vec![0.1; saved.bars[0].duration_samples(48000.0) as usize],
        48000,
    );
    saved.bars[0].audio_buffer = Some(legacy.clone());
    audio.output.as_mut().unwrap().set_song(saved).unwrap();
    render(&mut audio, 32);
    let incoming = stored_take(1, 48000, 0.6);
    audio.restore_loop_captures(vec![incoming.clone()]).unwrap();
    let snapshots = audio.capture_snapshot();
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0].id, incoming.id);
    assert!(Arc::ptr_eq(
        &snapshots[0].buffer.data,
        &incoming.buffer.data
    ));
    let current = audio.output.as_ref().unwrap().song();
    assert_eq!(current.name, "Saved backing");
    assert!(Arc::ptr_eq(
        &current.bars[0].audio_buffer.as_ref().unwrap().data,
        &legacy.data
    ));
    assert!(Arc::ptr_eq(
        &audio.captures.saved_song[&id].data,
        &legacy.data
    ));
    audio.clear_stored_capture(incoming.id).unwrap();
    assert!(audio.capture_snapshot().is_empty());
    assert!(Arc::ptr_eq(
        &audio.output.as_ref().unwrap().song().bars[0]
            .audio_buffer
            .as_ref()
            .unwrap()
            .data,
        &legacy.data
    ));
    assert!(audio.input.is_none());
}

#[test]
fn hydration_rejects_busy_capture_before_replacing_any_completed_take() {
    let mut audio = backend(Box::new(successful_input));
    let old = stored_take(1, 48000, 0.2);
    audio.restore_loop_captures(vec![old.clone()]).unwrap();
    let plan = owned_plan(1);
    audio.set_loop_plan(&plan).unwrap();
    render(&mut audio, 32);
    audio.loop_arm_record(old.id).unwrap();
    assert!(
        audio
            .restore_loop_captures(vec![stored_take(2, 48000, 0.8)])
            .unwrap_err()
            .contains("armed")
    );
    assert!(audio.clear_stored_capture(old.id).is_err());
    let snapshots = audio.capture_snapshot();
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0].id, old.id);
    assert!(Arc::ptr_eq(&snapshots[0].buffer.data, &old.buffer.data));
    assert_eq!(audio.captures.plan, Some(plan));
}

#[test]
fn hydration_finishes_pending_identity_reset_before_installing_reused_ids() {
    let mut audio = backend(Box::new(|| panic!("hydration opened input")));
    let old = stored_take(1, 48000, 0.2);
    audio.restore_loop_captures(vec![old.clone()]).unwrap();
    let plan = owned_plan(1);
    audio.set_loop_plan(&plan).unwrap();
    render(&mut audio, 32);
    for _ in 0..64 {
        audio.output.as_mut().unwrap().set_output_gain(0.5).unwrap();
    }
    audio.clear_loop_session();
    assert!(audio.session_reset_pending);
    // Pending identity resets must not export the old session's takes.
    assert!(audio.capture_snapshot().is_empty());
    let incoming = stored_take(1, 48000, 0.7);
    assert!(audio.restore_loop_captures(vec![incoming.clone()]).is_err());
    render(&mut audio, 32);
    audio.restore_loop_captures(vec![incoming.clone()]).unwrap();
    assert!(!audio.session_reset_pending);
    assert!(audio.captures.plan.is_none());
    audio.set_loop_plan(&plan).unwrap();
    render(&mut audio, 32);
    let snapshots = audio.capture_snapshot();
    assert_eq!(snapshots.len(), 1);
    assert!(Arc::ptr_eq(
        &snapshots[0].buffer.data,
        &incoming.buffer.data
    ));
    assert!(!Arc::ptr_eq(&snapshots[0].buffer.data, &old.buffer.data));
    audio.clear_loop_session();
    render(&mut audio, 32);
    assert!(audio.capture_snapshot().is_empty());
}

#[test]
fn hydrated_pcm_rate_is_preserved_then_refused_by_normal_output_admission() {
    let mut audio = backend(Box::new(|| panic!("hydration opened input")));
    let incoming = stored_take(1, 44100, 0.5);
    audio.restore_loop_captures(vec![incoming.clone()]).unwrap();
    let current = audio.output.as_ref().unwrap().song();
    assert!(
        audio
            .set_loop_plan(&owned_plan(1))
            .unwrap_err()
            .contains("rate")
    );
    assert!(audio.captures.plan.is_none());
    assert_eq!(audio.output.as_ref().unwrap().song().name, current.name);
    let snapshots = audio.capture_snapshot();
    assert_eq!(snapshots[0].buffer.sample_rate_hz, 44100);
    assert_eq!(snapshots[0].buffer.len(), incoming.buffer.len());
    assert!(Arc::ptr_eq(
        &snapshots[0].buffer.data,
        &incoming.buffer.data
    ));
}

#[test]
fn explicit_unadmitted_clear_recovers_an_edited_clock_and_keeps_other_owners() {
    let mut audio = backend(Box::new(|| panic!("stored clear opened input")));
    let old = stored_take(1, 48000, 0.2);
    let inactive = stored_take(2, 48000, 0.6);
    audio
        .restore_loop_captures(vec![old.clone(), inactive.clone()])
        .unwrap();
    let mut edited = owned_plan(1);
    edited.segments[0].bpm = 90.0;
    assert!(
        audio
            .set_loop_plan(&edited)
            .unwrap_err()
            .contains("Clear the captured loop")
    );
    assert!(audio.captures.plan.is_none());
    let before = audio.output_snapshot().unwrap();
    audio.clear_stored_capture(old.id).unwrap();
    assert_eq!(audio.output_snapshot().unwrap(), before);
    let snapshots = audio.capture_snapshot();
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0].id, inactive.id);
    audio.set_loop_plan(&edited).unwrap();
    assert!(
        audio.output.as_ref().unwrap().song().bars[0]
            .audio_buffer
            .is_none()
    );
    audio
        .clear_stored_capture(LoopSegmentId {
            set: woodshed_core::working_sets::WorkingSetId(3),
            card: woodshedding::rehearsal::CardId(99),
        })
        .unwrap();
    assert_eq!(audio.capture_snapshot()[0].id, inactive.id);
}

#[test]
fn clearing_an_admitted_stored_capture_updates_output_without_touching_inactive_sets() {
    let mut audio = backend(Box::new(|| panic!("stored clear opened input")));
    let loaded = stored_take(1, 48000, 0.2);
    let inactive = stored_take(2, 48000, 0.6);
    audio
        .restore_loop_captures(vec![loaded.clone(), inactive.clone()])
        .unwrap();
    let plan = owned_plan(1);
    audio.set_loop_plan(&plan).unwrap();
    render(&mut audio, 32);
    assert!(audio.song_loop_bars()[0]);
    audio.clear_stored_capture(loaded.id).unwrap();
    render(&mut audio, 32);
    assert!(!audio.song_loop_bars()[0]);
    assert_eq!(audio.captures.plan, Some(plan));
    let snapshots = audio.capture_snapshot();
    assert_eq!(snapshots.len(), 1);
    assert_eq!(snapshots[0].id, inactive.id);
    assert!(Arc::ptr_eq(
        &snapshots[0].buffer.data,
        &inactive.buffer.data
    ));
}

#[test]
fn queued_capture_blocks_all_backing_replacements_before_the_processor_runs() {
    let mut audio = backend(Box::new(successful_input));
    let plan = owned_plan(1);
    audio.set_loop_plan(&plan).unwrap();
    render(&mut audio, 32);
    let accepted = audio.output.as_ref().unwrap().song();
    audio.loop_arm_record(plan.segments[0].id).unwrap();
    assert!(audio.loop_capture_busy());
    assert!(!audio.output_snapshot().unwrap().capture_armed);
    assert!(
        audio
            .try_set_song(&SongDoc::default())
            .unwrap_err()
            .contains("armed")
    );
    assert!(audio.set_loop_plan(&owned_plan(2)).is_err());
    assert_eq!(audio.captures.plan, Some(plan.clone()));
    let retained = audio.output.as_ref().unwrap().song();
    assert_eq!(retained.name, accepted.name);
    assert_eq!(retained.bars[0].chord_ref, accepted.bars[0].chord_ref);
    assert!(audio.input.as_ref().unwrap().capture.is_enabled());
    audio.loop_stop_record();
    assert!(audio.loop_capture_busy());
    render(&mut audio, 32);
    assert!(!audio.loop_capture_busy());
    audio.try_set_song(&SongDoc::default()).unwrap();
    assert!(audio.captures.plan.is_none());
}

#[test]
fn recording_rate_mismatch_keeps_the_reader_available_and_current_owner_loaded() {
    let mut audio = backend(Box::new(|| {
        InputSession::open_with(|mut builder| {
            builder.prepare_analyzers(44_100);
            Ok(InputStream::Test)
        })
    }));
    let plan = owned_plan(1);
    audio.set_loop_plan(&plan).unwrap();
    let error = audio.loop_arm_record(plan.segments[0].id).unwrap_err();
    assert!(error.contains("44100") && error.contains("48000"));
    assert_eq!(audio.captures.plan, Some(plan));
    assert!(!audio.capture_attached && !audio.loop_capture_busy());
    let capture = &audio.input.as_ref().unwrap().capture;
    assert!(!capture.is_enabled());
    assert!(capture.take_consumer().is_some());
}

#[test]
fn reset_backpressure_cannot_transfer_old_pcm_into_incoming_session_ids() {
    let mut audio = backend(Box::new(successful_input));
    let old = owned_plan(1);
    audio.set_loop_plan(&old).unwrap();
    let mut captured = audio.output.as_ref().unwrap().song();
    let frames = captured.bars[0].duration_samples(48_000.0) as usize;
    captured.bars[0].audio_buffer = Some(woodshed_audio::SampleBuffer::new(
        vec![0.25; frames],
        48_000,
    ));
    audio.output.as_mut().unwrap().set_song(captured).unwrap();
    render(&mut audio, 32);
    assert!(audio.song_loop_bars()[0]);
    for _ in 0..128 {
        if audio.output.as_mut().unwrap().set_output_gain(0.5).is_err() {
            break;
        }
    }
    audio.clear_loop_session();
    assert!(audio.session_reset_pending);
    assert!(audio.set_loop_plan(&old).is_err());
    render(&mut audio, 32);
    audio.set_loop_plan(&old).unwrap();
    assert!(!audio.session_reset_pending);
    assert!(
        audio
            .output
            .as_ref()
            .unwrap()
            .song()
            .bars
            .iter()
            .all(|bar| bar.audio_buffer.is_none())
    );
}

#[test]
fn preview_completion_wakes_control_and_services_the_real_graph_without_input() {
    let mut audio = backend(Box::new(|| panic!("preview opened the microphone")));
    let (sent, received) = mpsc::channel();
    audio.set_wake(Arc::new(move || {
        let _ = sent.send(());
    }));
    audio.preview_pitches(&[217.3, 281.6, 336.2], 0.2, 0.0);
    received
        // Complete before the one-second idle heartbeat can mask a
        // missing worker notification.
        .recv_timeout(Duration::from_millis(750))
        .expect("preview completion did not wake control");
    audio.service();
    assert!(!audio.preview_busy());
    render(&mut audio, 32);
    let snapshot = audio.output_snapshot().unwrap();
    assert!(snapshot.device_frames >= 32 && snapshot.processing_blocks > 0);
    assert!(snapshot.preview_voices > 0);
    assert_eq!(audio.output_stream_count(), 0);
    assert!(audio.input.is_none());
}

#[test]
fn failed_calibration_stop_invalidates_cache_and_retries_ordinary_click_atomically() {
    let mut audio = backend(Box::new(successful_input));
    let ordinary = TransportState {
        bpm: 137.0,
        playing: false,
    };
    audio.set_metronome(ordinary);
    render(&mut audio, 32);
    audio.calibration_start();
    render(&mut audio, 32);
    assert!(audio.output_snapshot().unwrap().click_playing);
    assert!(audio.input.as_ref().unwrap().onset.is_enabled());
    // Refuse both the session's terminal stop and the host restoration.
    // Neither may leave the old cached ordinary request suppressing retry.
    while audio.output.as_mut().unwrap().set_output_gain(0.5).is_ok() {}
    audio.calibration_cancel();
    assert!(audio.error().is_some());
    assert!(audio.last_metronome.is_none());
    assert!(!audio.input.as_ref().unwrap().onset.is_enabled());
    render(&mut audio, 32);
    assert!(audio.output_snapshot().unwrap().click_playing);
    audio.set_metronome(ordinary);
    render(&mut audio, 32);
    assert_eq!(audio.last_metronome, Some(ordinary));
    assert!(!audio.output_snapshot().unwrap().click_playing);
}

#[test]
fn unsupported_saved_clock_is_refused_without_normalizing_the_authored_payload() {
    let mut audio = CpalBackend::offline_for_test();
    let mut doc = SongDoc::default();
    doc.bars.push(Default::default());
    doc.bars[0].beats = 0;
    doc.bars[0].length = 0;
    let payload = serde_json::to_value(&doc).unwrap();
    let projected = to_song(&doc);
    assert_eq!(projected.bars[0].time_signature.numerator, 0);
    assert_eq!(projected.bars[0].length, 0);
    assert!(audio.try_set_song(&doc).is_err());
    assert_eq!(serde_json::to_value(&doc).unwrap(), payload);
}

#[test]
fn saved_song_silence_omits_only_audio_and_unmute_retains_exact_authored_voicing() {
    let mut doc = SongDoc::default();
    doc.bars.push(Default::default());
    doc.bars[0].formula_name.clear(); // custom imported material, not a catalog lookup
    doc.bars[0].chord_label = "Authored voicing".into();
    doc.bars[0].root_freq_hz = 217.3;
    doc.bars[0].pitches_hz = vec![217.3, 281.6, 336.2];
    doc.bars[0].bpm = 113.5;
    doc.bars[0].beats = 5;
    doc.bars[0].length = 3;
    let original = serde_json::to_value(&doc).unwrap();
    let voiced = to_song(&doc);
    doc.bars[0].toggle_silent();
    let muted = to_song(&doc);
    assert!(muted.bars[0].chord_ref.is_none());
    assert_eq!(
        muted.bars[0].duration_samples(48_000.0),
        voiced.bars[0].duration_samples(48_000.0)
    );
    let mut reopened: SongDoc = serde_json::from_slice(&serde_json::to_vec(&doc).unwrap()).unwrap();
    assert!(to_song(&reopened).bars[0].chord_ref.is_none());
    reopened.bars[0].toggle_silent();
    assert_eq!(serde_json::to_value(&reopened).unwrap(), original);
    let restored = to_song(&reopened);
    let before = voiced.bars[0].chord_ref.as_ref().unwrap();
    let after = restored.bars[0].chord_ref.as_ref().unwrap();
    assert_eq!(after.root_freq_hz.to_bits(), before.root_freq_hz.to_bits());
    assert_eq!(
        after
            .pitches_hz
            .iter()
            .map(|f| f.to_bits())
            .collect::<Vec<_>>(),
        before
            .pitches_hz
            .iter()
            .map(|f| f.to_bits())
            .collect::<Vec<_>>()
    );
}

#[test]
fn legacy_song_keeps_authored_frequencies_meter_tempo_and_lengths() {
    let mut doc = SongDoc::default();
    doc.bars.push(Default::default());
    doc.name = "authored".into();
    doc.one_shot = true;
    doc.click = false;
    doc.bars[0].pitches_hz = vec![261.111, 394.875, 522.333];
    doc.bars[0].root_freq_hz = 258.625;
    doc.bars[0].beats = 7;
    doc.bars[0].bpm = 83.75;
    doc.bars[0].length = 3;
    let song = to_song(&doc);
    assert_eq!(song.name, doc.name);
    assert!(song.one_shot);
    assert!(!song.click_enabled);
    let bar = &song.bars[0];
    let chord = bar.chord_ref.as_ref().unwrap();
    assert_eq!(chord.pitches_hz, doc.bars[0].pitches_hz);
    assert_eq!(chord.root_freq_hz, 258.625);
    assert_eq!(bar.time_signature, TimeSignature::new(7, 4));
    assert_eq!(bar.bpm, 83.75);
    assert_eq!(bar.length, 3);
    assert!((bar.duration_secs() - 7.0 * 3.0 * 60.0 / 83.75).abs() < 0.000002);
}
