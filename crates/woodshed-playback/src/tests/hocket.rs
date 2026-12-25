use super::*;
use hocket_engine::{AudioDeviceSelection, EngineAudio};
use hocket_recorder::{Recorder, RecorderAudio};

const RATE: u32 = 48_000;
const BLOCK: usize = 256;

fn playing_backing() -> CpalBackend {
    let mut backend = CpalBackend::offline_for_test();
    let mut song = Song::new();
    song.click_enabled = false; // Start the backing immediately, without a count-in.
    let frames = song.bars[0].checked_duration_frames(RATE).unwrap();
    // A varying signal makes a transport reset or a one-frame slip visible.
    let samples = (0..frames)
        .map(|i| 0.1 + (i % 251) as f32 / 2048.0)
        .collect();
    song.bars[0].audio_buffer = Some(woodshed_audio::SampleBuffer {
        data: Arc::new(samples),
        sample_rate_hz: RATE,
    });
    backend.output.as_mut().unwrap().set_song(song).unwrap();
    backend.set_song_transport(true);
    backend
}

fn render_block(
    backend: &mut CpalBackend,
    frames: usize,
    hocket: Option<&mut EngineAudio>,
) -> Vec<f32> {
    let mut calls = 0;
    observe_audio_with(backend, |health| {
        calls += 1;
        assert!(health.all_ok());
        if let Some(audio) = hocket {
            audio.tick(health);
        }
    });
    assert_eq!(calls, 1);
    let mut output = vec![0.0; frames * 2];
    backend
        .output
        .as_mut()
        .unwrap()
        .render_offline(&mut output)
        .unwrap();
    output
}

fn check_block(
    mixed: &mut CpalBackend,
    reference: &mut CpalBackend,
    audio: Option<&mut EngineAudio>,
    frames: usize,
    layer: f32,
) {
    let expected = render_block(reference, frames, None);
    let actual = render_block(mixed, frames, audio);
    let host = reference.audio_host().unwrap();
    assert!(
        expected.iter().any(|sample| sample.abs() > 0.01),
        "silent backing at {:?} frames on generation {}, playing {}, error {:?}",
        host.offline_frames(),
        host.generation(),
        reference.song_playing(),
        reference.error(),
    );
    if layer == 0.0 {
        for (i, (a, b)) in actual.iter().zip(expected).enumerate() {
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "sample {i} at {:?} frames: {a} vs {b}",
                host.offline_frames()
            );
        }
    } else {
        for (i, (a, b)) in actual.iter().zip(expected).enumerate() {
            assert!(
                (a - b - layer).abs() < 1e-5,
                "sample {i}: {a} vs {b} + {layer}"
            );
        }
    }
}

#[test]
fn a_borrowed_loop_starts_on_the_due_block_recovers_and_leaves_the_backing_intact() {
    let mut mixed = playing_backing();
    let mut reference = playing_backing();
    let host = mixed.audio_host().unwrap().clone();
    let mut audio = EngineAudio::borrowed(&host);
    let mut recorder = Recorder::default();
    recorder.session.bpm = 600.0;
    recorder.session.time_signature.numerator = 1;
    recorder.click = false;
    recorder.service(&mut audio, 0, 0.0);
    assert!(!recorder.input_available());
    assert!(audio.restart(&AudioDeviceSelection::default()).is_err());
    let track = recorder.session.tracks[0].id;

    for pass in 0..2 {
        let generation = host.generation();
        assert_eq!(host.mount_labels().len(), 2);
        for _ in 0..4 {
            check_block(&mut mixed, &mut reference, Some(&mut audio), BLOCK, 0.0);
        }
        if pass == 0 {
            recorder
                .append_imported_audio(track, &[0.25; 64], RATE, 1)
                .unwrap();
        }
        recorder.service(&mut audio, 2, 0.016);
        let engine = audio.engine().unwrap();
        assert_eq!(engine.pending_layer_count(), 1);
        assert_eq!(engine.samples_per_bar(), 4_800);
        let until_bar = engine.samples_to_next_bar().unwrap();
        check_block(&mut mixed, &mut reference, Some(&mut audio), until_bar, 0.0);

        // Servicing the recorder alone must not advance or flush the shared graph.
        recorder.service(&mut audio, 3, 0.016);
        assert_eq!(audio.engine().unwrap().voice_count(), 0);
        check_block(&mut mixed, &mut reference, Some(&mut audio), BLOCK, 0.25);
        assert_eq!(audio.engine().unwrap().voice_count(), 1);
        assert_eq!(host.generation(), generation);
        if pass == 0 {
            host.close();
            reference.audio_host().unwrap().close();
            let lost = observe_audio_with(&mut mixed, |_| panic!("no tick on a closed output"));
            assert!(!lost.playing);
            assert!(!observe_audio(&mut reference).playing);
            let closed = host.generation();
            for _ in 0..2 {
                recorder.service(&mut audio, 4, 0.016);
                assert!(audio.engine().is_err());
                assert_eq!(host.generation(), closed);
                assert!(host.sample_rate().is_none());
            }
            mixed.set_song_transport(true);
            reference.set_song_transport(true);
            assert_eq!(host.mount_labels().len(), 1);
            recorder.service(&mut audio, 5, 0.016);
            assert_eq!(audio.availability().sample_rate, RATE);
        }
    }
    let generation = host.generation();
    drop(audio);
    assert_eq!(host.mount_labels().len(), 1);
    for _ in 0..3 {
        check_block(&mut mixed, &mut reference, None, BLOCK, 0.0);
    }
    assert_eq!(host.generation(), generation);
}

#[test]
fn a_mounted_woodshed_leaves_the_update_to_the_outer_owner() {
    let owner = OutputRuntime::offline(RATE).unwrap();
    let mut mounted = CpalBackend::with_runtime(OutputRuntime::mount(owner.host()));
    mounted.service_with(|_| panic!("a borrowed output must not drive the host"));
    assert!(mounted.error().is_none());
}
