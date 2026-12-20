pub mod capture;
pub mod click;
mod layer_clock;
mod layer_sample;

use layer_clock::LayerClock;
use layer_sample::{LayerCursor, LayerSample};

use audio_primitives::capture::{BarCountdown, CompletedTake};
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::sync::Arc;

use audio_runtime::{AudioMount, MountError, MountNeeds, RuntimeConfig};
use firewheel::core::node::NodeID;
use firewheel::nodes::stream::media_channel_config;
use firewheel::{
    FirewheelConfig, FirewheelContext,
    channel_config::{ChannelCount, NonZeroChannelCount},
    dsp::volume::Volume,
    nodes::{
        peak_meter::{PeakMeterStereoNode, PeakMeterStereoState},
        sampler::{RepeatMode, SamplerNode, SamplerState},
        stream::reader::{StreamReaderConfig, StreamReaderNode, StreamReaderState},
    },
};
use hocket_model::TrackId;

use audio_primitives::{OnsetDetector, estimate_bpm};

pub use hocket_model::TrackId as ModelTrackId;

pub use audio_runtime::{
    AudioDevice, AudioDeviceSelection, AudioDevices, AudioHost, available_audio_devices,
};

pub const VOICE_POOL_SIZE: usize = 32;

const ONSET_HISTORY: usize = 32;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LayerKey {
    pub track_id: TrackId,
    pub layer_index: u16,
}

struct Voice {
    node: NodeID,
    cursor: Arc<LayerCursor>,
    clock: LayerClock,
}

impl LayerKey {
    pub fn new(track_id: TrackId, layer_index: u16) -> Self {
        Self {
            track_id,
            layer_index,
        }
    }
}

pub struct Engine {
    mount: AudioMount,
    meter_id: NodeID,
    click_id: NodeID,
    bpm: f32,
    beats_per_bar: u8,
    beat_unit: u8,
    voice_nodes: BTreeMap<LayerKey, Voice>,
    pending_capture: PendingCapture,
    input_scratch: Vec<f32>,
    pending_layers: Vec<PendingLayer>,
    tempo_resync: Option<TempoResync>,
    suppress_wraps: bool,
    reader_state: StreamReaderState,
    #[cfg(test)]
    reader_id: NodeID,
    meter_state: PeakMeterStereoState,
    sample_rate: u32,
    onset_detector: OnsetDetector,
    onset_enabled: bool,
    recent_onsets: std::collections::VecDeque<u64>,
}

enum PendingCapture {
    Idle,
    Waiting {
        countdown: BarCountdown,
        bars: u8,
    },
    Recording(capture::Capture),
    FreeRecording(Vec<f32>),
    Complete(CompletedTake<Vec<f32>, u32>),
}

#[derive(Clone, Copy)]
struct TempoResync {
    last_seen: Option<usize>,
    ticks: u8,
}

const TEMPO_RESYNC_MAX_TICKS: u8 = 3;

struct PendingLayer {
    countdown: BarCountdown,
    start_deadline_frame: Option<i64>,
    key: LayerKey,
    samples: Vec<f32>,
    sample_rate: u32,
    gain: f32,
    looping: bool,
}

impl Engine {
    pub fn new() -> Result<Self, EngineError> {
        Self::new_with_audio_devices(&AudioDeviceSelection::default())
    }

    pub fn new_with_audio_devices(selection: &AudioDeviceSelection) -> Result<Self, EngineError> {
        let host = AudioHost::open(Self::runtime_config(selection))
            .map_err(|e| EngineError::CpalInit(e.to_string()))?;
        Self::mount(&host)
    }

    pub fn runtime_config(selection: &AudioDeviceSelection) -> RuntimeConfig {
        RuntimeConfig {
            graph: graph_config(),
            selection: selection.clone(),
            with_input: true,
            output_block_frames: None,
        }
    }

    pub fn mount(host: &AudioHost) -> Result<Self, EngineError> {
        let mount = host.mount("Hocket", MountNeeds { input_channels: 1 })?;
        let (sample_rate, click_id, reader_id, meter_id, reader_state, meter_state) =
            mount.with(|m| {
                let sample_rate = m.sample_rate();
                let sr_nz = NonZeroU32::new(sample_rate)
                    .ok_or_else(|| EngineError::Graph("zero graph sample rate".into()))?;
                let click_id = m
                    .add_node(SamplerNode::default(), None)
                    .map_err(|e| EngineError::Graph(format!("click node: {e:?}")))?;
                let reader_id = m
                    .add_node(
                        StreamReaderNode,
                        Some(StreamReaderConfig {
                            channels: NonZeroChannelCount::MONO,
                        }),
                    )
                    .map_err(|e| EngineError::Graph(format!("reader node: {e:?}")))?;
                let meter_id = m
                    .add_node(PeakMeterStereoNode { enabled: true }, None)
                    .map_err(|e| EngineError::Graph(format!("meter node: {e:?}")))?;

                let in_id = m.input();
                let out_id = m.output();
                m.connect(in_id, reader_id, &[(0, 0)])
                    .map_err(|e| EngineError::Graph(format!("in→reader: {e:?}")))?;
                m.connect(click_id, meter_id, &[(0, 0), (1, 1)])
                    .map_err(|e| EngineError::Graph(format!("click→meter: {e:?}")))?;
                m.connect(meter_id, out_id, &[(0, 0), (1, 1)])
                    .map_err(|e| EngineError::Graph(format!("meter→out: {e:?}")))?;
                let cx = m.context();
                queue_sampler_start(
                    cx,
                    click_id,
                    vec![click::render_click_loop(sample_rate, 120.0, 4, 4)],
                    1.0,
                    1.0,
                    true,
                );

                let mut reader_state = cx
                    .node_state::<StreamReaderState>(reader_id)
                    .ok_or_else(|| EngineError::Graph("reader state missing".into()))?
                    .clone();
                let new_stream_event = reader_state
                    .start_stream(sr_nz, sr_nz, media_channel_config(0.5))
                    .map_err(|e| EngineError::Graph(format!("reader start: {e}")))?;
                cx.queue_event_for(reader_id, new_stream_event.into());

                let meter_state = cx
                    .node_state::<PeakMeterStereoState>(meter_id)
                    .ok_or_else(|| EngineError::Graph("meter state missing".into()))?
                    .clone();

                Ok::<_, EngineError>((
                    sample_rate,
                    click_id,
                    reader_id,
                    meter_id,
                    reader_state,
                    meter_state,
                ))
            })??;
        #[cfg(not(test))]
        let _ = reader_id;

        Ok(Self {
            mount,
            meter_id,
            click_id,
            bpm: 120.0,
            beats_per_bar: 4,
            beat_unit: 4,
            voice_nodes: BTreeMap::new(),
            pending_capture: PendingCapture::Idle,
            input_scratch: Vec::with_capacity(8192),
            pending_layers: Vec::new(),
            tempo_resync: None,
            suppress_wraps: false,
            reader_state,
            #[cfg(test)]
            reader_id,
            meter_state,
            sample_rate,
            onset_detector: OnsetDetector::new(sample_rate as f32),
            onset_enabled: false,
            recent_onsets: std::collections::VecDeque::with_capacity(ONSET_HISTORY),
        })
    }

    pub fn host(&self) -> &AudioHost {
        self.mount.host()
    }

    pub fn tick(&mut self) -> Result<(), EngineError> {
        self.mount.with(|_| ())?;
        let input_error = if self.reader_state.overflow_occurred() {
            let rejected = self
                .reader_state
                .stats()
                .map_or(0, |stats| stats.rejected_source_frames);
            self.abort_incomplete_capture();
            self.input_scratch.clear();
            self.reader_state.discard_frames();
            Some(EngineError::InputOverflow(rejected))
        } else {
            None
        };
        self.step_tempo_resync();
        if input_error.is_none() {
            self.drain_and_advance_capture();
        }
        self.advance_pending_layers()?;
        match input_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    pub fn recent_input(&self) -> &[f32] {
        &self.input_scratch
    }

    fn abort_incomplete_capture(&mut self) {
        if !matches!(self.pending_capture, PendingCapture::Complete(_)) {
            self.pending_capture = PendingCapture::Idle;
        }
    }

    pub fn set_onset_detection(&mut self, enabled: bool) {
        self.onset_enabled = enabled;
        if !enabled {
            self.reset_onsets();
        }
    }

    pub fn onset_detection_enabled(&self) -> bool {
        self.onset_enabled
    }

    pub fn detected_bpm(&self) -> Option<f32> {
        let onsets: Vec<u64> = self.recent_onsets.iter().copied().collect();
        estimate_bpm(&onsets, self.sample_rate as f32)
    }

    pub fn detected_onset_count(&self) -> usize {
        self.recent_onsets.len()
    }

    pub fn reset_onsets(&mut self) {
        self.onset_detector.reset();
        self.recent_onsets.clear();
    }

    fn drain_and_advance_capture(&mut self) {
        let available = self.reader_state.available_frames();
        if available == 0 {
            self.input_scratch.clear();
            self.advance_pending_capture_wait_only();
            return;
        }
        let mut scratch = std::mem::take(&mut self.input_scratch);
        scratch.clear();
        scratch.resize(available, 0.0);
        let _ = self.reader_state.read_interleaved(&mut scratch);
        self.advance_pending_capture(&scratch);
        if self.onset_enabled {
            for ts in self.onset_detector.feed(&scratch) {
                if self.recent_onsets.len() >= ONSET_HISTORY {
                    self.recent_onsets.pop_front();
                }
                self.recent_onsets.push_back(ts);
            }
        }
        self.input_scratch = scratch;
    }

    pub fn samples_per_bar(&self) -> usize {
        click::frames_per_bar(
            self.sample_rate,
            self.bpm,
            self.beats_per_bar,
            self.beat_unit,
        )
    }

    pub fn click_in_bar_phase(&self) -> Option<usize> {
        self.mount
            .with(|m| {
                m.context()
                    .node_state::<SamplerState>(self.click_id)
                    .map(|s| s.playhead_frames().0.max(0) as usize)
            })
            .ok()
            .flatten()
    }

    pub fn samples_to_next_bar(&self) -> Option<usize> {
        let in_bar = self.click_in_bar_phase()?;
        Some(self.samples_per_bar().saturating_sub(in_bar))
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn input_available(&self) -> bool {
        self.reader_state.is_active() && self.mount.with(|m| m.input_ok()).unwrap_or(false)
    }

    pub fn arm_bar_aligned_capture(
        &mut self,
        bars: u8,
        count_in_bars: u8,
    ) -> Result<(), EngineError> {
        if !self.input_available() {
            return Err(EngineError::InputUnavailable);
        }
        if !matches!(self.pending_capture, PendingCapture::Idle) {
            return Err(EngineError::Graph("capture already in progress".into()));
        }
        let last_in_bar_phase = self
            .click_in_bar_phase()
            .ok_or_else(|| EngineError::Graph("click bar-phase unavailable".into()))?;
        self.pending_capture = PendingCapture::Waiting {
            countdown: BarCountdown::new(1 + count_in_bars, last_in_bar_phase),
            bars,
        };
        Ok(())
    }

    pub fn start_free_capture(&mut self) -> Result<(), EngineError> {
        if !self.input_available() {
            return Err(EngineError::InputUnavailable);
        }
        if !matches!(self.pending_capture, PendingCapture::Idle) {
            return Err(EngineError::Graph("capture already in progress".into()));
        }
        self.pending_capture = PendingCapture::FreeRecording(Vec::new());
        Ok(())
    }

    pub fn stop_free_capture(&mut self) {
        if matches!(self.pending_capture, PendingCapture::FreeRecording(_)) {
            let taken = std::mem::replace(&mut self.pending_capture, PendingCapture::Idle);
            if let PendingCapture::FreeRecording(buf) = taken {
                self.pending_capture = PendingCapture::Complete(CompletedTake {
                    storage: buf,
                    stamp: self.sample_rate,
                });
            }
        }
    }

    pub fn take_bar_aligned_capture(&mut self) -> Option<Vec<f32>> {
        if !matches!(self.pending_capture, PendingCapture::Complete(_)) {
            return None;
        }
        let taken = std::mem::replace(&mut self.pending_capture, PendingCapture::Idle);
        match taken {
            PendingCapture::Complete(take) => {
                debug_assert_eq!(take.stamp, self.sample_rate);
                Some(take.storage)
            },
            _ => unreachable!(),
        }
    }

    pub fn pending_capture_progress(&self) -> CapturePhase {
        match &self.pending_capture {
            PendingCapture::Idle => CapturePhase::Idle,
            PendingCapture::Waiting { countdown, .. } => CapturePhase::Waiting {
                bars_remaining: countdown.remaining(),
                samples_until_next_bar: self.samples_to_next_bar().unwrap_or(0),
            },
            PendingCapture::Recording(c) => CapturePhase::Recording {
                progress: c.progress(),
            },
            PendingCapture::FreeRecording(buf) => CapturePhase::FreeRecording {
                samples_done: buf.len(),
            },
            PendingCapture::Complete(_) => CapturePhase::Complete,
        }
    }

    pub fn play_layer_at_next_bar(
        &mut self,
        key: LayerKey,
        samples: Vec<f32>,
        gain: f32,
        looping: bool,
    ) -> Result<(), EngineError> {
        self.play_layer_at_next_bar_at_sample_rate(key, samples, self.sample_rate, gain, looping)
    }

    pub fn play_layer_at_next_bar_at_sample_rate(
        &mut self,
        key: LayerKey,
        samples: Vec<f32>,
        sample_rate: u32,
        gain: f32,
        looping: bool,
    ) -> Result<(), EngineError> {
        self.check_voice_capacity(key)?;
        let last_in_bar_phase = self
            .click_in_bar_phase()
            .ok_or_else(|| EngineError::Graph("click bar-phase unavailable".into()))?;
        let audio_frame = self.mount.with(|m| m.context().heartbeat())?;
        let pending = PendingLayer {
            countdown: BarCountdown::new(1, last_in_bar_phase),
            start_deadline_frame: self.tempo_resync.is_none().then(|| {
                audio_frame.saturating_add(
                    self.samples_per_bar()
                        .saturating_sub(last_in_bar_phase)
                        .max(1) as i64,
                )
            }),
            key,
            samples,
            sample_rate,
            gain,
            looping,
        };
        if let Some(old) = self.pending_layers.iter_mut().find(|old| old.key == key) {
            *old = pending;
        } else {
            self.pending_layers.push(pending);
        }
        Ok(())
    }

    fn check_voice_capacity(&self, key: LayerKey) -> Result<(), EngineError> {
        if self.voice_nodes.contains_key(&key)
            || self.pending_layers.iter().any(|pending| pending.key == key)
        {
            return Ok(());
        }
        let reserved = self.voice_nodes.len()
            + self
                .pending_layers
                .iter()
                .filter(|pending| !self.voice_nodes.contains_key(&pending.key))
                .count();
        if reserved >= VOICE_POOL_SIZE {
            Err(EngineError::NoFreeVoices)
        } else {
            Ok(())
        }
    }

    fn step_tempo_resync(&mut self) {
        self.suppress_wraps = false;
        let Some(mut resync) = self.tempo_resync else {
            return;
        };
        let Some(cur) = self.click_in_bar_phase() else {
            return;
        };
        self.suppress_wraps = true;
        resync.ticks += 1;
        let restarted = resync.last_seen.is_some_and(|last| cur < last);
        self.tempo_resync = if restarted || resync.ticks >= TEMPO_RESYNC_MAX_TICKS {
            None
        } else {
            resync.last_seen = Some(cur);
            Some(resync)
        };
    }

    fn advance_pending_capture(&mut self, new_samples: &[f32]) {
        let bar_samples = self.samples_per_bar();
        let cur_in_bar = self.click_in_bar_phase().unwrap_or(0);

        let current = std::mem::replace(&mut self.pending_capture, PendingCapture::Idle);
        self.pending_capture = match current {
            PendingCapture::Idle => PendingCapture::Idle,
            PendingCapture::Complete(buf) => PendingCapture::Complete(buf),
            PendingCapture::FreeRecording(mut buf) => {
                buf.extend_from_slice(new_samples);
                PendingCapture::FreeRecording(buf)
            },
            PendingCapture::Waiting {
                mut countdown,
                bars,
            } => {
                if countdown.observe(cur_in_bar, bar_samples, self.suppress_wraps) {
                    let mut c = capture::Capture::new(bars as usize * bar_samples);
                    c.arm();
                    c.feed_slice(new_samples);
                    if matches!(c.state(), capture::CaptureState::Complete) {
                        PendingCapture::Complete(CompletedTake {
                            storage: c.take_completed().expect("complete"),
                            stamp: self.sample_rate,
                        })
                    } else {
                        PendingCapture::Recording(c)
                    }
                } else {
                    PendingCapture::Waiting { countdown, bars }
                }
            },
            PendingCapture::Recording(mut c) => {
                c.feed_slice(new_samples);
                if matches!(c.state(), capture::CaptureState::Complete) {
                    PendingCapture::Complete(CompletedTake {
                        storage: c.take_completed().expect("complete"),
                        stamp: self.sample_rate,
                    })
                } else {
                    PendingCapture::Recording(c)
                }
            },
        };
    }

    fn advance_pending_capture_wait_only(&mut self) {
        let bar_samples = self.samples_per_bar();
        let cur_in_bar = match self.click_in_bar_phase() {
            Some(p) => p,
            None => return,
        };
        if let PendingCapture::Waiting {
            mut countdown,
            bars,
        } = self.pending_capture
        {
            if countdown.observe(cur_in_bar, bar_samples, self.suppress_wraps) {
                let mut c = capture::Capture::new(bars as usize * bar_samples);
                c.arm();
                self.pending_capture = PendingCapture::Recording(c);
            } else {
                self.pending_capture = PendingCapture::Waiting { countdown, bars };
            }
        }
    }

    fn advance_pending_layers(&mut self) -> Result<(), EngineError> {
        let bar_samples = self.samples_per_bar();
        let cur_in_bar = match self.click_in_bar_phase() {
            Some(p) => p,
            None => return Ok(()),
        };
        let audio_frame = self.mount.with(|m| m.context().heartbeat())?;
        let mut ready: Vec<PendingLayer> = Vec::new();
        let mut still_pending: Vec<PendingLayer> = Vec::new();
        for mut layer in std::mem::take(&mut self.pending_layers) {
            let wrapped = layer
                .countdown
                .observe(cur_in_bar, bar_samples, self.suppress_wraps);
            let deadline_reached = if self.suppress_wraps {
                layer.start_deadline_frame = None;
                false
            } else {
                let deadline = layer.start_deadline_frame.get_or_insert_with(|| {
                    audio_frame.saturating_add(bar_samples.saturating_sub(cur_in_bar).max(1) as i64)
                });
                audio_frame >= *deadline
            };
            if wrapped || deadline_reached {
                ready.push(layer);
            } else {
                still_pending.push(layer);
            }
        }
        self.pending_layers = still_pending;
        for layer in ready {
            self.play_layer_at_sample_rate(
                layer.key,
                layer.samples,
                layer.sample_rate,
                layer.gain,
                layer.looping,
            )?;
        }
        Ok(())
    }

    pub fn peak_db(&self) -> [f32; 2] {
        self.meter_state.peak_gain_db(-60.0)
    }

    pub fn play_layer(
        &mut self,
        key: LayerKey,
        samples: Vec<f32>,
        gain: f32,
        looping: bool,
    ) -> Result<(), EngineError> {
        self.play_layer_at_sample_rate(key, samples, self.sample_rate, gain, looping)
    }

    pub fn play_layer_at_sample_rate(
        &mut self,
        key: LayerKey,
        samples: Vec<f32>,
        sample_rate: u32,
        gain: f32,
        looping: bool,
    ) -> Result<(), EngineError> {
        self.start_layer(key, samples, sample_rate, gain, looping, None)
    }

    pub fn play_stem_following(
        &mut self,
        key: LayerKey,
        samples: Vec<f32>,
        sample_rate: u32,
        gain: f32,
        source: Option<LayerKey>,
    ) -> Result<(), EngineError> {
        let cursor = source
            .and_then(|key| self.voice_nodes.get(&key))
            .map(|v| v.cursor.clone());
        self.start_layer(key, samples, sample_rate, gain, true, cursor)
    }

    fn start_layer(
        &mut self,
        key: LayerKey,
        samples: Vec<f32>,
        sample_rate: u32,
        gain: f32,
        looping: bool,
        source: Option<Arc<LayerCursor>>,
    ) -> Result<(), EngineError> {
        self.check_voice_capacity(key)?;
        let clock = self
            .voice_nodes
            .get(&key)
            .map(|v| v.clock.clone())
            .unwrap_or_default();
        let sample = LayerSample::new(
            samples,
            sample_rate,
            source,
            clock.clone(),
            self.sample_rate,
        );
        let cursor = sample.cursor();
        let sampler_id = self.mount.with(|m| {
            let id = if let Some(voice) = self.voice_nodes.get(&key) {
                voice.node
            } else {
                let id = m.add_node(clock.clone(), None)?;
                if let Err(error) = m.connect(id, self.meter_id, &[(0, 0), (1, 1)]) {
                    m.remove_node(id)?;
                    return Err(error);
                }
                id
            };
            queue_sampler_start(
                m.context(),
                id,
                sample,
                gain,
                playback_speed(sample_rate, self.sample_rate),
                looping,
            );
            Ok(id)
        })??;

        self.voice_nodes.insert(
            key,
            Voice {
                node: sampler_id,
                cursor,
                clock,
            },
        );
        self.pending_layers.retain(|pending| pending.key != key);
        Ok(())
    }

    pub fn stop_layer(&mut self, key: LayerKey) -> Result<(), EngineError> {
        if let Some(voice) = self.voice_nodes.get(&key) {
            self.mount.with(|m| m.remove_node(voice.node))??;
            self.voice_nodes.remove(&key);
        }
        self.pending_layers.retain(|pending| pending.key != key);
        Ok(())
    }

    pub fn set_layer_gain(&mut self, key: LayerKey, gain: f32) -> Result<(), EngineError> {
        if let Some(voice) = self.voice_nodes.get(&key) {
            let sampler_id = voice.node;
            let node = SamplerNode {
                volume: amplitude_volume(gain),
                ..SamplerNode::default()
            };
            self.mount.with(|m| {
                m.context()
                    .queue_event_for(sampler_id, node.sync_volume_event())
            })?;
        }
        Ok(())
    }

    pub fn set_tempo(
        &mut self,
        bpm: f32,
        beats_per_bar: u8,
        beat_unit: u8,
    ) -> Result<(), EngineError> {
        let bpm = bpm.max(1.0);
        let beats_per_bar = beats_per_bar.max(1);
        let beat_unit = beat_unit.max(1);
        self.mount.with(|m| {
            queue_sampler_start(
                m.context(),
                self.click_id,
                vec![click::render_click_loop(
                    self.sample_rate,
                    bpm,
                    beats_per_bar,
                    beat_unit,
                )],
                1.0,
                1.0,
                true,
            )
        })?;
        self.bpm = bpm;
        self.beats_per_bar = beats_per_bar;
        self.beat_unit = beat_unit;
        self.tempo_resync = Some(TempoResync {
            last_seen: self.click_in_bar_phase(),
            ticks: 0,
        });
        for layer in &mut self.pending_layers {
            layer.start_deadline_frame = None;
        }
        Ok(())
    }

    pub fn set_click_enabled(&mut self, enabled: bool) -> Result<(), EngineError> {
        let node = SamplerNode {
            volume: if enabled {
                Volume::Linear(1.0)
            } else {
                Volume::SILENT
            },
            ..SamplerNode::default()
        };
        self.mount.with(|m| {
            m.context()
                .queue_event_for(self.click_id, node.sync_volume_event())
        })?;
        Ok(())
    }

    pub fn is_layer_assigned(&self, key: LayerKey) -> bool {
        self.voice_nodes.contains_key(&key)
    }

    pub fn pending_layer_count(&self) -> usize {
        self.pending_layers.len()
    }

    pub fn voice_count(&self) -> usize {
        self.voice_nodes.len()
    }

    pub fn stop(&mut self) {
        self.mount.unmount();
        self.voice_nodes.clear();
        self.reader_state.stop_stream();
        self.pending_capture = PendingCapture::Idle;
        self.pending_layers.clear();
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn graph_config() -> FirewheelConfig {
    FirewheelConfig {
        num_graph_inputs: ChannelCount::MONO,
        ..Default::default()
    }
}

fn playback_speed(source_sample_rate: u32, engine_sample_rate: u32) -> f64 {
    source_sample_rate.max(1) as f64 / engine_sample_rate.max(1) as f64
}

fn queue_sampler_start(
    cx: &mut FirewheelContext,
    id: NodeID,
    sample: impl firewheel::core::sample_resource::SampleResource + Send + Sync + 'static,
    gain: f32,
    speed: f64,
    looping: bool,
) {
    let mut node = SamplerNode {
        volume: amplitude_volume(gain),
        speed,
        repeat_mode: if looping {
            RepeatMode::RepeatEndlessly
        } else {
            RepeatMode::PlayOnce
        },
        ..Default::default()
    };
    node.start_or_restart();
    cx.queue_event_for(id, SamplerNode::set_sample_event(sample));
    cx.queue_event_for(id, node.sync_volume_event());
    cx.queue_event_for(id, node.sync_speed_event());
    cx.queue_event_for(id, node.sync_repeat_mode_event());
    cx.queue_event_for(id, node.sync_play_from_event());
    cx.queue_event_for(id, node.sync_play_event());
}

fn amplitude_volume(gain: f32) -> Volume {
    if gain > 0.0 {
        Volume::Decibels(firewheel::dsp::volume::amp_to_db(gain))
    } else {
        Volume::SILENT
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum CapturePhase {
    Idle,
    Waiting {
        bars_remaining: u8,
        samples_until_next_bar: usize,
    },
    Recording {
        progress: f32,
    },
    FreeRecording {
        samples_done: usize,
    },
    Complete,
}

#[derive(Debug)]
pub enum EngineError {
    CpalInit(String),
    Graph(String),
    Tick(String),
    InputOverflow(u64),
    InputUnavailable,
    NoFreeVoices,
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CpalInit(m) => write!(f, "audio backend init failed: {m}"),
            Self::Graph(m) => write!(f, "audio graph error: {m}"),
            Self::Tick(m) => write!(f, "engine tick failed: {m}"),
            Self::InputOverflow(frames) => write!(
                f,
                "input overflow: {frames} source frames rejected; unfinished capture aborted"
            ),
            Self::InputUnavailable => write!(f, "audio input is unavailable"),
            Self::NoFreeVoices => write!(
                f,
                "voice pool exhausted (max {VOICE_POOL_SIZE} simultaneous layers)"
            ),
        }
    }
}

impl From<MountError> for EngineError {
    fn from(error: MountError) -> Self {
        Self::Graph(error.to_string())
    }
}

impl std::error::Error for EngineError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_capture_keeps_the_device_block_size() {
        let config = Engine::runtime_config(&AudioDeviceSelection::default());
        assert!(config.with_input);
        assert_eq!(config.output_block_frames, None);
    }

    #[test]
    fn playback_speed_preserves_source_duration_across_device_rates() {
        assert!((playback_speed(44_100, 48_000) - 0.918_75).abs() < f64::EPSILON);
        assert!((playback_speed(48_000, 44_100) - 1.088_435_374).abs() < 1e-9);
    }
}

#[cfg(test)]
mod alloc_tests;
#[cfg(test)]
mod offline_tests;
