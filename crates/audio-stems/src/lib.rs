// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Device-free stem separation for mono audio layers.

use std::borrow::Cow;
use std::path::PathBuf;

pub use esp::audio::separation::Precision;
use esp::audio::separation::{BsRoformer, Config, Device, StereoBuffer, Weights};
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelPaths {
    pub checkpoint: PathBuf,
    pub config: PathBuf,
}

/// A loaded model. Loading takes seconds; keep one and reuse it.
pub struct Separator {
    model: BsRoformer,
    stem_names: Vec<String>,
    model_rate: u32,
}

#[derive(Debug)]
pub struct Stem {
    pub name: String,
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum StemsError {
    #[error("stem model config: {0}")]
    Config(String),
    #[error("stem model weights: {0}")]
    Weights(String),
    #[error("audio is empty or invalid")]
    InvalidInput,
    #[error("resample: {0}")]
    Resample(String),
    #[error("separation cancelled")]
    Cancelled,
}

impl Separator {
    /// Loads a BS-RoFormer checkpoint on the CPU.
    ///
    /// # Errors
    ///
    /// Returns a configuration or weights error if either file cannot be read
    /// or the model settings cannot be used for separation.
    pub fn load(paths: &ModelPaths, precision: Precision) -> Result<Self, StemsError> {
        let config =
            Config::open(&paths.config).map_err(|err| StemsError::Config(err.to_string()))?;
        validate_config(&config)?;
        let weights =
            Weights::open(&paths.checkpoint).map_err(|err| StemsError::Weights(err.to_string()))?;
        let model = BsRoformer::load(&weights, &config, precision, &Device::flex())
            .map_err(|err| StemsError::Weights(err.to_string()))?;
        Ok(Self {
            model,
            stem_names: config.stem_names,
            model_rate: config.sample_rate,
        })
    }

    pub fn stem_names(&self) -> &[String] {
        &self.stem_names
    }

    pub fn model_rate(&self) -> u32 {
        self.model_rate
    }

    /// Separates mono audio into one mono layer per model stem, at the model rate.
    /// Progress runs from zero to one and is reported after each model chunk.
    ///
    /// # Errors
    ///
    /// Rejects empty or non-finite audio and zero sample rates. Reports
    /// resampling failures and cancellation before or between model chunks.
    pub fn separate_mono(
        &self,
        samples: &[f32],
        sample_rate: u32,
        progress: &dyn Fn(f32),
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<Stem>, StemsError> {
        validate_input(samples, sample_rate)?;
        if cancel() {
            return Err(StemsError::Cancelled);
        }
        let mono = resample(samples, sample_rate, self.model_rate)?;
        let stereo = mono_to_stereo(&mono, self.model_rate);
        drop(mono);
        let buffers = self
            .model
            .separate(&stereo, progress, cancel)
            .map_err(|_| StemsError::Cancelled)?;
        Ok(self
            .stem_names
            .iter()
            .zip(buffers)
            .map(|(name, buffer)| Stem {
                name: name.clone(),
                sample_rate: buffer.sample_rate,
                samples: stereo_to_mono(buffer),
            })
            .collect())
    }
}

fn validate_config(config: &Config) -> Result<(), StemsError> {
    if config.sample_rate == 0 {
        return Err(StemsError::Config(
            "audio.sample_rate must be positive".into(),
        ));
    }
    if config.num_overlap == 0 || config.num_overlap > config.chunk_size {
        return Err(StemsError::Config(
            "num_overlap must be between 1 and chunk_size".into(),
        ));
    }
    let half_window = config.stft_n_fft / 2;
    if half_window == 0 || !config.stft_n_fft.is_multiple_of(2) || config.chunk_size <= half_window
    {
        return Err(StemsError::Config(
            "STFT needs a positive even window and a chunk longer than half the window".into(),
        ));
    }
    if config.stft_hop_length == 0
        || config.stft_hop_length > config.stft_n_fft
        || config.chunk_size % config.stft_hop_length > half_window
    {
        return Err(StemsError::Config(
            "STFT hop does not cover the chunk".into(),
        ));
    }
    if config.num_stems == 0
        || config.heads == 0
        || config.dim_head == 0
        || !config.dim_head.is_multiple_of(2)
        || config.mask_estimator_depth == 0
    {
        return Err(StemsError::Config(
            "model needs stems, attention heads of positive even width, and mask estimator layers"
                .into(),
        ));
    }
    let bins = config
        .freqs_per_bands
        .iter()
        .copied()
        .try_fold(0usize, usize::checked_add);
    if config.freqs_per_bands.contains(&0) || bins != Some(half_window + 1) {
        return Err(StemsError::Config(
            "frequency bands must cover each STFT bin once".into(),
        ));
    }
    Ok(())
}

fn validate_input(samples: &[f32], sample_rate: u32) -> Result<(), StemsError> {
    if samples.is_empty() || sample_rate == 0 || samples.iter().any(|value| !value.is_finite()) {
        return Err(StemsError::InvalidInput);
    }
    Ok(())
}

fn resample(
    samples: &[f32],
    input_rate: u32,
    output_rate: u32,
) -> Result<Cow<'_, [f32]>, StemsError> {
    if input_rate == output_rate {
        return Ok(Cow::Borrowed(samples));
    }

    // Exact synchronous FFTs need blocks in the ratio of the two rates.
    // A malformed stored rate can otherwise force gigabyte allocations for
    // even a one-frame clip. Bound the plan size on both sides of the FFT.
    let (mut gcd, mut remainder) = (input_rate, output_rate);
    while remainder != 0 {
        (gcd, remainder) = (remainder, gcd % remainder);
    }
    let input = (input_rate / gcd) as usize;
    let output = (output_rate / gcd) as usize;
    const MAX_BLOCK: usize = 1 << 20;
    let max_blocks = MAX_BLOCK / input.max(output);
    if max_blocks == 0 {
        return Err(StemsError::Resample(format!(
            "FFT block too large for {input_rate} Hz to {output_rate} Hz"
        )));
    }
    let chunk = 1024usize.div_ceil(input).min(max_blocks) * input;
    let mut resampler = Fft::<f32>::new(input, output, chunk, 1, FixedSync::Both)
        .map_err(|err| StemsError::Resample(err.to_string()))?;
    let buffer = InterleavedSlice::new(samples, 1, samples.len())
        .map_err(|err| StemsError::Resample(err.to_string()))?;
    let result = resampler
        .process_all(&buffer, samples.len(), None)
        .map_err(|err| StemsError::Resample(err.to_string()))?;
    Ok(Cow::Owned(result.take_data()))
}

fn mono_to_stereo(mono: &[f32], rate: u32) -> StereoBuffer {
    StereoBuffer::new(
        rate,
        mono.iter().flat_map(|&value| [value, value]).collect(),
    )
}

fn stereo_to_mono(mut buffer: StereoBuffer) -> Vec<f32> {
    let frames = buffer.frames();
    for frame in 0..frames {
        buffer.samples[frame] = buffer.samples[2 * frame].midpoint(buffer.samples[2 * frame + 1]);
    }
    buffer.samples.truncate(frames);
    buffer.samples
}

#[cfg(test)]
mod tests;
