//! Standalone microphone input for products which acquire it on demand.

use std::fmt;

use crate::cpal::{
    self, FromSample, Sample, SampleFormat, SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};

/// A running input stream. Dropping it stops the device.
pub struct InputStream {
    _stream: cpal::Stream,
    sample_rate: u32,
    channels: u16,
    name: Option<String>,
}

impl InputStream {
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    pub fn device_name(&self) -> Option<&str> {
        self.name.as_deref()
    }
}

#[derive(Default)]
pub struct InputRequest<'a> {
    /// The input ID from the host's device selection. Missing, stale and
    /// unparsable IDs follow the system default.
    pub device_id: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputError {
    NoDevice,
    Config(String),
    UnsupportedFormat(String),
    Build(String),
    Play(String),
}

impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoDevice => f.write_str("no audio input device available"),
            Self::Config(e) => write!(f, "stream config: {e}"),
            Self::UnsupportedFormat(format) => {
                write!(f, "audio device sample format {format} is not supported")
            },
            Self::Build(e) => write!(f, "stream build: {e}"),
            Self::Play(e) => write!(f, "stream play: {e}"),
        }
    }
}

impl std::error::Error for InputError {}

fn resolve_input_id<D>(
    id: Option<&str>,
    lookup: impl FnOnce(cpal::DeviceId) -> Option<D>,
    default: impl FnOnce() -> Option<D>,
) -> Option<D> {
    id.and_then(|id| id.parse().ok())
        .and_then(lookup)
        .or_else(default)
}

/// The selected device and its actual configuration, held together so callers
/// can prepare rate-dependent state on the control thread before playback.
pub struct ConfiguredInput {
    device: cpal::Device,
    supported: cpal::SupportedStreamConfig,
}

impl InputRequest<'_> {
    /// Select the device and read its capture format without starting a stream.
    ///
    /// # Errors
    /// Returns a device or configuration error if the input cannot be prepared.
    pub fn resolve(self) -> Result<ConfiguredInput, InputError> {
        let host = cpal::default_host();
        let device = resolve_input_id(
            self.device_id,
            |id| {
                host.input_devices()
                    .ok()?
                    .find(|device| device.id().ok().as_ref() == Some(&id))
            },
            || host.default_input_device(),
        )
        .ok_or(InputError::NoDevice)?;
        let supported = device
            .default_input_config()
            .map_err(|e| InputError::Config(e.to_string()))?;
        Ok(ConfiguredInput { device, supported })
    }
}

/// Whether the system default input reports a configuration.
pub fn default_input_available() -> bool {
    InputRequest::default().resolve().is_ok()
}

/// Name reported by the system default input device.
pub fn default_input_name() -> Option<String> {
    device_name(&cpal::default_host().default_input_device()?)
}

fn device_name(device: &cpal::Device) -> Option<String> {
    device.description().ok().map(|d| d.name().to_owned())
}

/// Start capture with interleaved f32 callbacks. For rate-dependent setup,
/// resolve the request first and open that same configured device.
/// Both callbacks run on backend threads and must return promptly.
///
/// # Errors
/// Returns the device, configuration, format, build or start failure.
pub fn open_input<F, E>(
    request: InputRequest<'_>,
    on_frames: F,
    on_error: E,
) -> Result<InputStream, InputError>
where
    F: FnMut(&[f32], usize) + Send + 'static,
    E: FnMut(String) + Send + 'static,
{
    request.resolve()?.open(on_frames, on_error)
}

impl ConfiguredInput {
    pub fn sample_rate(&self) -> u32 {
        self.supported.sample_rate()
    }

    /// Start capture on this device. Frames are interleaved. Converted input
    /// can arrive in multiple whole-frame batches within one backend callback.
    ///
    /// # Errors
    /// Returns a format, build or start error if capture cannot begin.
    pub fn open<F, E>(self, on_frames: F, mut on_error: E) -> Result<InputStream, InputError>
    where
        F: FnMut(&[f32], usize) + Send + 'static,
        E: FnMut(String) + Send + 'static,
    {
        let format = self.supported.sample_format();
        let config = self.supported.config();
        let channels = usize::from(config.channels);
        let name = device_name(&self.device);
        let error = move |e: cpal::Error| on_error(e.to_string());
        macro_rules! converted {
            ($ty:ty) => {
                build(
                    &self.device,
                    config,
                    converted_frames::<$ty, _>(on_frames, channels),
                    error,
                )
            };
        }
        let stream = match format {
            SampleFormat::I8 => converted!(i8),
            SampleFormat::I16 => converted!(i16),
            SampleFormat::I32 => converted!(i32),
            SampleFormat::I64 => converted!(i64),
            SampleFormat::U8 => converted!(u8),
            SampleFormat::U16 => converted!(u16),
            SampleFormat::U32 => converted!(u32),
            SampleFormat::U64 => converted!(u64),
            SampleFormat::F32 => build(
                &self.device,
                config,
                float_frames(on_frames, channels),
                error,
            ),
            SampleFormat::F64 => converted!(f64),
            other => return Err(InputError::UnsupportedFormat(other.to_string())),
        }
        .map_err(|e| InputError::Build(e.to_string()))?;
        stream.play().map_err(|e| InputError::Play(e.to_string()))?;
        Ok(InputStream {
            _stream: stream,
            sample_rate: config.sample_rate,
            channels: config.channels,
            name,
        })
    }
}

fn build<T: SizedSample>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut frames: impl FnMut(&[T]) + Send + 'static,
    error: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<cpal::Stream, cpal::Error> {
    device.build_input_stream(config, move |samples, _| frames(samples), error, None)
}

fn float_frames<F: FnMut(&[f32], usize)>(mut receive: F, channels: usize) -> impl FnMut(&[f32]) {
    move |samples| receive(samples, channels)
}

// Cover 2048 stereo frames even if the first callback is unusually short.
// This floor costs 16 KiB per converted stream, independent of channel count.
const MIN_CONVERSION_SAMPLES: usize = 4096;

fn converted_frames<T, F>(mut receive: F, channels: usize) -> impl FnMut(&[T])
where
    T: SizedSample,
    f32: FromSample<T>,
    F: FnMut(&[f32], usize),
{
    let mut scratch = Vec::new();
    move |samples| {
        // CPAL can vary the number of frames. Size once, then deliver a
        // larger buffer in frame-aligned batches without growing scratch.
        if scratch.capacity() == 0 {
            scratch.reserve_exact(samples.len().max(MIN_CONVERSION_SAMPLES).max(channels));
        }
        if samples.is_empty() {
            receive(&[], channels);
            return;
        }
        let batch = (scratch.capacity() / channels) * channels;
        for part in samples.chunks(batch) {
            scratch.clear();
            scratch.extend(part.iter().copied().map(f32::from_sample));
            receive(&scratch, channels);
        }
    }
}

#[cfg(test)]
mod tests;
