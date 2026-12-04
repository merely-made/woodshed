//! One audio device runtime for Woodshed, Hocket and Redshank.
//!
//! [`AudioRuntime`] owns a Firewheel context and the backend that drives it:
//! a native CPAL stream, or an offline processor that tests and renders pull
//! by hand. Products build their own graphs on [`AudioRuntime::context_mut`];
//! this crate never adds a node. It owns what every product had copied:
//! device listing and selection, activation, the stream-before-context drop
//! order, status polling, and the control-side `update` with real-time
//! garbage collection.
//!
//! Policy stays with the product. [`AudioRuntime::poll`] reports what the
//! device did since the last call; whether a stopped input aborts a capture or
//! a stopped output asks for a fresh runtime is the caller's decision.

mod input;

use std::fmt;
use std::num::NonZeroU32;
use std::time::Duration;

use audioadapter_buffers::direct::InterleavedSlice;
pub use firewheel;
/// Raw CPAL access for backend diagnostics.
pub use firewheel::cpal::cpal;
use firewheel::{
    ActivateInfo, FirewheelConfig, FirewheelContext,
    backend::BackendProcessInfo,
    collector::GlobalRtGc,
    cpal::{CpalConfig, CpalInputConfig, CpalOutputConfig, CpalStream, CpalStreamInfo},
    node::StreamStatus,
    processor::FirewheelProcessor,
};
pub use input::{
    ConfiguredInput, InputError, InputRequest, InputStream, default_input_available,
    default_input_name, open_input,
};

const OFFLINE_BLOCK: NonZeroU32 = match NonZeroU32::new(OFFLINE_MAX_BLOCK_FRAMES) {
    Some(n) => n,
    None => panic!("offline block size is nonzero"),
};

/// Block size the offline processor is activated with. A longer
/// [`AudioRuntime::render`] call is processed in blocks of this size.
pub const OFFLINE_MAX_BLOCK_FRAMES: u32 = 8192;

/// A selectable native audio device. `id` is CPAL's stable identifier, for
/// host-local settings only; it is never project or session state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

/// Devices offered by the system's default audio host.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioDevices {
    pub inputs: Vec<AudioDevice>,
    pub outputs: Vec<AudioDevice>,
}

/// Host-local device preference. `None` follows the system default; a stale
/// or unparsable id also falls back to the default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioDeviceSelection {
    pub input_id: Option<String>,
    pub output_id: Option<String>,
}

/// Enumerate input and output devices on the default host.
#[must_use]
pub fn available_audio_devices() -> AudioDevices {
    let host = firewheel::cpal::default_host_enumerator();
    let map = |device: firewheel::cpal::DeviceInfo| AudioDevice {
        id: device.id.to_string(),
        name: device.name.unwrap_or_else(|| "unnamed device".to_string()),
        is_default: device.is_default,
    };
    AudioDevices {
        inputs: host.input_devices().into_iter().map(map).collect(),
        outputs: host.output_devices().into_iter().map(map).collect(),
    }
}

/// What to open. `graph` is the product's Firewheel configuration;
/// `with_input` asks CPAL for a duplex stream on the selected input.
#[derive(Clone, Debug, Default)]
pub struct RuntimeConfig {
    pub graph: FirewheelConfig,
    pub selection: AudioDeviceSelection,
    pub with_input: bool,
}

fn cpal_config(config: &RuntimeConfig) -> CpalConfig {
    let parse = |id: Option<&String>| id.and_then(|id| id.parse().ok());
    CpalConfig {
        output: CpalOutputConfig {
            device_id: parse(config.selection.output_id.as_ref()),
            ..Default::default()
        },
        input: config.with_input.then(|| CpalInputConfig {
            device_id: parse(config.selection.input_id.as_ref()),
            ..Default::default()
        }),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeError {
    /// The device or stream could not be opened.
    Open(String),
    /// The offline processor could not be activated.
    Activate(String),
    /// `FirewheelContext::update` failed.
    Update(String),
    /// A call needed the other backend (offline render on a native runtime).
    WrongBackend(&'static str),
    /// Offline buffers did not hold whole frames, or exceeded the block limit.
    Frames(String),
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Open(m) => write!(f, "audio device: {m}"),
            Self::Activate(m) => write!(f, "offline graph: {m}"),
            Self::Update(m) => write!(f, "audio graph update: {m}"),
            Self::WrongBackend(m) => f.write_str(m),
            Self::Frames(m) => write!(f, "offline buffers: {m}"),
        }
    }
}

impl std::error::Error for RuntimeError {}

/// What the device did since the previous [`AudioRuntime::poll`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Health {
    /// Status messages CPAL reported, oldest first. Some do not stop a stream.
    pub messages: Vec<String>,
    /// The output stream is running (always true offline).
    pub output_ok: bool,
    /// The input stream is running, or no input was requested.
    pub input_ok: bool,
}

impl Health {
    #[must_use]
    pub fn all_ok(&self) -> bool {
        self.output_ok && self.input_ok
    }
}

// The native stream is the large variant and the one every product keeps
// for the runtime's life; boxing it would add an indirection for nothing.
#[allow(clippy::large_enum_variant)]
enum Backend {
    Native(CpalStream),
    Offline {
        processor: FirewheelProcessor,
        frames: u64,
    },
}

/// One context and its backend. Field order is load-bearing: the backend is
/// dropped before the context, as Firewheel requires.
pub struct AudioRuntime {
    backend: Option<Backend>,
    cx: FirewheelContext,
    sample_rate: u32,
    input_channels: u32,
    output_channels: u32,
    device_messages: u64,
}

impl AudioRuntime {
    /// Open the selected devices and start the stream.
    ///
    /// # Errors
    /// [`RuntimeError::Open`] when CPAL cannot start the stream or reports no
    /// sample rate.
    pub fn open(config: &RuntimeConfig) -> Result<Self, RuntimeError> {
        let mut cx = FirewheelContext::new(config.graph);
        let stream = CpalStream::new(&mut cx, cpal_config(config))
            .map_err(|e| RuntimeError::Open(format!("{e:?}")))?;
        let info = stream.info().clone();
        Ok(Self {
            sample_rate: info.sample_rate.get(),
            input_channels: info.num_stream_in_channels,
            output_channels: info.num_stream_out_channels,
            backend: Some(Backend::Native(stream)),
            cx,
            device_messages: 0,
        })
    }

    /// Activate the graph without enumerating or opening a device. Render
    /// with [`AudioRuntime::render`].
    ///
    /// # Errors
    /// [`RuntimeError::Activate`] for a zero rate or a graph that will not
    /// activate.
    pub fn offline(
        graph: FirewheelConfig,
        sample_rate: u32,
        input_channels: u32,
        output_channels: u32,
    ) -> Result<Self, RuntimeError> {
        let rate = NonZeroU32::new(sample_rate)
            .ok_or_else(|| RuntimeError::Activate("zero sample rate".into()))?;
        let mut cx = FirewheelContext::new(graph);
        let processor = cx
            .activate(ActivateInfo {
                sample_rate: rate,
                max_block_frames: OFFLINE_BLOCK,
                num_stream_in_channels: input_channels,
                num_stream_out_channels: output_channels,
                input_to_output_latency_seconds: 0.0,
            })
            .map_err(|e| RuntimeError::Activate(format!("{e:?}")))?;
        Ok(Self {
            backend: Some(Backend::Offline {
                processor,
                frames: 0,
            }),
            cx,
            sample_rate,
            input_channels,
            output_channels,
            device_messages: 0,
        })
    }

    #[must_use]
    pub fn context(&self) -> &FirewheelContext {
        &self.cx
    }

    pub fn context_mut(&mut self) -> &mut FirewheelContext {
        &mut self.cx
    }

    #[must_use]
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Channels the device stream opened with. The graph may expose fewer.
    #[must_use]
    pub fn output_channels(&self) -> u32 {
        self.output_channels
    }

    #[must_use]
    pub fn input_channels(&self) -> u32 {
        self.input_channels
    }

    /// A native stream is open (it may since have stopped; see [`Self::poll`]).
    #[must_use]
    pub fn is_native(&self) -> bool {
        matches!(self.backend, Some(Backend::Native(_)))
    }

    #[must_use]
    pub fn is_offline(&self) -> bool {
        matches!(self.backend, Some(Backend::Offline { .. }))
    }

    /// The native stream's details, when one is open.
    #[must_use]
    pub fn stream_info(&self) -> Option<&CpalStreamInfo> {
        match &self.backend {
            Some(Backend::Native(stream)) => Some(stream.info()),
            _ => None,
        }
    }

    /// The input side can deliver frames: an offline runtime always can, a
    /// native one while CPAL reports its input stream running (true when no
    /// input was requested), a closed one never.
    #[must_use]
    pub fn input_ok(&self) -> bool {
        match &self.backend {
            Some(Backend::Native(stream)) => stream.input_stream_ok(),
            Some(Backend::Offline { .. }) => true,
            None => false,
        }
    }

    /// CPAL status messages seen by [`Self::poll`] over this runtime's life.
    #[must_use]
    pub fn device_message_count(&self) -> u64 {
        self.device_messages
    }

    /// Drain CPAL's status channel and report stream state. A closed runtime
    /// reports its output stopped.
    pub fn poll(&mut self) -> Health {
        match self.backend.as_mut() {
            Some(Backend::Native(stream)) => {
                let messages: Vec<String> = stream.poll_status().map(|e| e.to_string()).collect();
                self.device_messages = self.device_messages.saturating_add(messages.len() as u64);
                Health {
                    messages,
                    output_ok: stream.output_stream_ok(),
                    input_ok: stream.input_stream_ok(),
                }
            },
            Some(Backend::Offline { .. }) => Health {
                messages: Vec::new(),
                output_ok: true,
                input_ok: true,
            },
            None => Health {
                messages: Vec::new(),
                output_ok: false,
                input_ok: false,
            },
        }
    }

    /// Flush queued graph changes and events, then free real-time garbage.
    /// Call from the control thread on every service tick.
    ///
    /// # Errors
    /// [`RuntimeError::Update`] when the context rejects the update.
    pub fn update(&mut self) -> Result<(), RuntimeError> {
        self.cx
            .update()
            .map_err(|e| RuntimeError::Update(format!("{e:?}")))?;
        GlobalRtGc::collect();
        Ok(())
    }

    /// Stop the device (or drop the offline processor). The context stays,
    /// so node state can still be read; nothing will process again.
    pub fn close(&mut self) {
        self.backend = None;
    }

    /// Process one offline block. Both buffers are interleaved; `output`
    /// sets the frame count and `input` must match it when the graph has
    /// inputs (pass an empty slice otherwise).
    ///
    /// # Errors
    /// [`RuntimeError::WrongBackend`] on a native or closed runtime, and
    /// [`RuntimeError::Frames`] for partial frames or a mismatched input.
    pub fn render(&mut self, input: &[f32], output: &mut [f32]) -> Result<(), RuntimeError> {
        let Some(Backend::Offline { processor, frames }) = self.backend.as_mut() else {
            return Err(RuntimeError::WrongBackend("runtime is not offline"));
        };
        let out_channels = self.output_channels as usize;
        let in_channels = self.input_channels as usize;
        if out_channels == 0 || !output.len().is_multiple_of(out_channels) {
            return Err(RuntimeError::Frames("output holds partial frames".into()));
        }
        let block = output.len() / out_channels;
        let expected_in = block * in_channels;
        if input.len() != expected_in {
            return Err(RuntimeError::Frames(format!(
                "input has {} samples, expected {expected_in}",
                input.len()
            )));
        }
        let input = InterleavedSlice::new(input, in_channels, block)
            .map_err(|e| RuntimeError::Frames(format!("{e:?}")))?;
        let mut output = InterleavedSlice::new_mut(output, out_channels, block)
            .map_err(|e| RuntimeError::Frames(format!("{e:?}")))?;
        processor.process(
            &input,
            &mut output,
            BackendProcessInfo {
                frames: block,
                process_timestamp: None,
                duration_since_stream_start: Duration::from_secs_f64(
                    *frames as f64 / f64::from(self.sample_rate),
                ),
                input_stream_status: StreamStatus::empty(),
                output_stream_status: StreamStatus::empty(),
                dropped_frames: 0,
                process_to_playback_delay: None,
            },
        );
        *frames = frames.saturating_add(block as u64);
        Ok(())
    }

    /// Frames processed so far by the offline backend.
    #[must_use]
    pub fn offline_frames(&self) -> Option<u64> {
        match &self.backend {
            Some(Backend::Offline { frames, .. }) => Some(*frames),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use firewheel::channel_config::ChannelCount;

    fn stereo_out() -> FirewheelConfig {
        FirewheelConfig {
            num_graph_inputs: ChannelCount::ZERO,
            num_graph_outputs: ChannelCount::STEREO,
            ..Default::default()
        }
    }

    #[test]
    fn offline_renders_silence_and_counts_frames() {
        let mut rt = AudioRuntime::offline(stereo_out(), 48_000, 0, 2).unwrap();
        rt.update().unwrap();
        let mut out = vec![1.0; 512];
        rt.render(&[], &mut out).unwrap();
        assert!(out.iter().all(|s| *s == 0.0));
        assert_eq!(rt.offline_frames(), Some(256));
        assert!(rt.poll().all_ok());
        assert!(rt.is_offline() && !rt.is_native());
        assert!(rt.stream_info().is_none());
    }

    #[test]
    fn offline_refuses_bad_buffers() {
        let mut rt = AudioRuntime::offline(stereo_out(), 48_000, 0, 2).unwrap();
        assert!(matches!(
            rt.render(&[], &mut [0.0; 3]),
            Err(RuntimeError::Frames(_))
        ));
        assert!(matches!(
            rt.render(&[0.0; 2], &mut [0.0; 2]),
            Err(RuntimeError::Frames(_))
        ));
    }

    #[test]
    fn offline_render_longer_than_one_block_is_processed() {
        let mut rt = AudioRuntime::offline(stereo_out(), 48_000, 0, 2).unwrap();
        let mut long = vec![1.0; (OFFLINE_MAX_BLOCK_FRAMES as usize * 3 + 7) * 2];
        rt.render(&[], &mut long).unwrap();
        assert!(long.iter().all(|s| *s == 0.0));
        assert_eq!(
            rt.offline_frames(),
            Some(u64::from(OFFLINE_MAX_BLOCK_FRAMES) * 3 + 7)
        );
    }

    #[test]
    fn invalid_device_ids_fall_back_to_system_defaults() {
        let config = cpal_config(&RuntimeConfig {
            selection: AudioDeviceSelection {
                input_id: Some("not a CPAL device id".to_string()),
                output_id: Some("also not a device id".to_string()),
            },
            with_input: true,
            ..Default::default()
        });
        assert!(config.output.device_id.is_none());
        assert!(config.input.unwrap().device_id.is_none());
        assert!(cpal_config(&RuntimeConfig::default()).input.is_none());
    }

    #[test]
    fn zero_rate_is_refused() {
        assert!(matches!(
            AudioRuntime::offline(stereo_out(), 0, 0, 2),
            Err(RuntimeError::Activate(_))
        ));
    }

    #[test]
    fn closed_runtime_reports_stopped_and_refuses_render() {
        let mut rt = AudioRuntime::offline(stereo_out(), 44_100, 0, 2).unwrap();
        rt.close();
        assert!(!rt.poll().output_ok);
        assert_eq!(
            rt.render(&[], &mut [0.0; 2]),
            Err(RuntimeError::WrongBackend("runtime is not offline"))
        );
    }
}
