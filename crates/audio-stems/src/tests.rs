// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

use super::*;

#[test]
fn duplicates_and_averages_channels() {
    let mono = [-1.0, 0.25, 1.0, f32::MAX, f32::from_bits(1)];
    let stereo = mono_to_stereo(&mono, 48_000);
    assert_eq!(stereo.sample_rate, 48_000);
    assert_eq!(&stereo.samples[..6], &[-1.0, -1.0, 0.25, 0.25, 1.0, 1.0]);
    assert_eq!(stereo_to_mono(stereo), mono);
    assert_eq!(
        stereo_to_mono(StereoBuffer::new(100, vec![0.25, 0.75])),
        [0.5]
    );
}

#[test]
fn equal_rates_borrow_the_input() {
    let samples = [-0.25, 0.5];
    let output = resample(&samples, 44_100, 44_100).unwrap();
    assert!(matches!(output, Cow::Borrowed(_)));
    assert_eq!(&*output, samples);
}

fn sine(rate: u32, frames: usize, frequency: f32) -> Vec<f32> {
    (0..frames)
        .map(|i| (std::f32::consts::TAU * frequency * i as f32 / rate as f32).sin())
        .collect()
}

#[test]
fn resampling_preserves_duration_and_sine_peak() {
    let input = sine(48_000, 48_000, 1000.0);
    let output = resample(&input, 48_000, 44_100).unwrap();
    assert!(output.len().abs_diff(44_100) <= 1);
    let peak = output.iter().copied().map(f32::abs).fold(0.0, f32::max);
    let gain_db = 20.0 * peak.log10();
    assert!(gain_db.abs() < 1.0, "gain {gain_db} dB");
}

#[test]
fn short_clips_keep_their_signal_when_resampled() {
    let output = resample(&[1.0], 48_000, 44_100).unwrap();
    assert_eq!(output.len(), 1);
    assert!(output[0] > 0.1);
}

#[test]
fn impractical_fft_blocks_fail_before_allocation() {
    assert!(matches!(
        resample(&[0.25], u32::MAX, 44_101),
        Err(StemsError::Resample(_))
    ));
}

#[test]
fn invalid_audio_is_rejected() {
    for (samples, rate) in [
        (&[][..], 48_000),
        (&[f32::NAN], 44_100),
        (&[f32::INFINITY], 48_000),
        (&[0.0], 0),
    ] {
        assert!(matches!(
            validate_input(samples, rate),
            Err(StemsError::InvalidInput)
        ));
    }
}

const TINY_YAML: &str = "
audio: {chunk_size: 496, sample_rate: 44100}
model:
  dim: 16
  depth: 2
  num_stems: 2
  stereo: true
  heads: 2
  dim_head: 8
  time_transformer_depth: 1
  freq_transformer_depth: 1
  freqs_per_bands: [2, 2, 4, 8, 17]
  mask_estimator_depth: 2
  stft_n_fft: 64
  stft_win_length: 64
  stft_hop_length: 16
inference: {num_overlap: 2}
";

#[test]
fn invalid_model_chunking_is_rejected() {
    for (from, to) in [
        ("num_overlap: 2", "num_overlap: 0"),
        ("num_overlap: 2", "num_overlap: 497"),
        ("sample_rate: 44100", "sample_rate: 0"),
        ("chunk_size: 496", "chunk_size: 32"),
        ("stft_hop_length: 16", "stft_hop_length: 0"),
        ("[2, 2, 4, 8, 17]", "[2, 2]"),
    ] {
        let config = Config::from_yaml(&TINY_YAML.replace(from, to)).unwrap();
        assert!(
            matches!(validate_config(&config), Err(StemsError::Config(_))),
            "{to}"
        );
    }
}

#[test]
#[ignore = "requires model.ckpt and config.yaml in AUDIO_STEMS_MODEL_DIR"]
fn separates_ten_seconds_with_supplied_model() {
    let dir = PathBuf::from(
        std::env::var_os("AUDIO_STEMS_MODEL_DIR").expect("set AUDIO_STEMS_MODEL_DIR"),
    );
    let paths = ModelPaths {
        checkpoint: dir.join("model.ckpt"),
        config: dir.join("config.yaml"),
    };
    let config = Config::open(&paths.config).unwrap();
    let separator = Separator::load(&paths, Precision::Full).unwrap();
    assert_eq!(separator.stem_names(), config.stem_names);
    assert_eq!(separator.model_rate(), config.sample_rate);
    let input = sine(
        config.sample_rate,
        10 * config.sample_rate as usize,
        (config.sample_rate as f32 / 8.0).min(440.0),
    );
    let progress = std::cell::Cell::new(0.0);
    let stems = separator
        .separate_mono(
            &input,
            config.sample_rate,
            &|done| {
                assert!((progress.get()..=1.0).contains(&done));
                progress.set(done);
            },
            &|| false,
        )
        .unwrap();
    assert_eq!(stems.len(), config.num_stems);
    assert_eq!(progress.get(), 1.0);
    for (stem, name) in stems.iter().zip(&config.stem_names) {
        assert_eq!(&stem.name, name);
        assert_eq!(stem.sample_rate, config.sample_rate);
        assert_eq!(stem.samples.len(), input.len());
        assert!(stem.samples.iter().all(|v| v.is_finite()));
    }
    assert!(matches!(
        separator.separate_mono(&input, config.sample_rate, &|_| {}, &|| true),
        Err(StemsError::Cancelled)
    ));
}
