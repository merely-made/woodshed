use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use web_time::Instant;

use audio_runtime::{AudioDeviceSelection, InputRequest, InputStream};
use pitch_detection::detector::PitchDetector as McLeodTrait;
use pitch_detection::detector::mcleod::McLeodDetector;
use pitch_detector::core::NoteName as PdNoteName;
use pitch_detector::note::detect_note_in_range;
use pitch_detector::note::hinted::HintedNoteDetector;
use pitch_detector::pitch::{HannedFftDetector, PowerCepstrum};

use std::cell::RefCell;

thread_local! {
    static MCLEOD: RefCell<McLeodDetector<f64>> = RefCell::new(
        McLeodDetector::new(ANALYSIS_WINDOW, ANALYSIS_WINDOW / 2),
    );
}

use crate::AudioError;
use crate::capture_feed::{self, CaptureFeedConsumer, CaptureFeedControl, CaptureFeedProducer};

pub trait Analyzer: Send {
    fn prepare(&mut self, _sample_rate: u32) {}

    fn process(&mut self, samples: &[f32], sample_rate_hz: f32, at: Instant);
}

const ANALYSIS_WINDOW: usize = 8192;

const HOP_SIZE: usize = 4096;

pub const DEFAULT_SILENCE_RMS_THRESHOLD: f64 = 0.001;

const MIN_DETECT_FREQ: f64 = 30.0;
const MAX_DETECT_FREQ: f64 = 2100.0;

const HISTORY_LEN: usize = 3;

const MCLEOD_POWER_THRESHOLD: f64 = 0.5;

const MCLEOD_CLARITY_THRESHOLD: f64 = 0.6;

const IN_TUNE_CENTS_TOLERANCE: f64 = 5.0;

const HARMONIC_SUPPRESS_GRACE: usize = 3;

#[derive(Clone, Debug)]
pub struct DetectedNote {
    pub name: PdNoteName,
    pub octave: i32,
    pub note_freq_hz: f64,
    pub actual_freq_hz: f64,
    pub cents_offset: f64,
    pub in_tune: bool,
}

#[derive(Clone, Debug, Default)]
pub struct TunerSnapshot {
    pub note: Option<DetectedNote>,
    pub input_level: f32,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DetectorKind {
    Fft,
    Cepstrum,
    McLeod,
}

impl DetectorKind {
    pub const ALL: [Self; 3] = [Self::Fft, Self::Cepstrum, Self::McLeod];

    pub fn label(self) -> &'static str {
        match self {
            Self::Fft => "FFT",
            Self::Cepstrum => "Cepstrum",
            Self::McLeod => "McLeod",
        }
    }
}

impl core::fmt::Display for DetectorKind {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.label())
    }
}

struct PitchInternals {
    snapshot: TunerSnapshot,
    threshold_rms: f64,
    detector_kind: DetectorKind,
    target_hint: Option<PdNoteName>,
    enabled: bool,
}

#[derive(Clone)]
pub struct TunerHandle {
    inner: Arc<Mutex<PitchInternals>>,
}

pub struct PitchAnalyzer {
    state: Arc<Mutex<PitchInternals>>,
    buffer: Vec<f64>,
    fft_detector: HannedFftDetector,
    cepstrum_detector: PowerCepstrum,
    history: VecDeque<DetectedNote>,
    harmonic_suppress_streak: usize,
}

pub use pitch_detector::core::NoteName as DetectedNoteName;

pub const LOOPER_CAPTURE_RING_LIMIT: usize = 48_000 * 3;

pub struct LooperCaptureAnalyzer {
    producer: CaptureFeedProducer,
    handle: LooperCaptureHandle,
}

impl Default for LooperCaptureAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl LooperCaptureAnalyzer {
    pub fn new() -> Self {
        let (producer, consumer, control) = capture_feed::channel(LOOPER_CAPTURE_RING_LIMIT);
        Self {
            producer,
            handle: LooperCaptureHandle::new(control, consumer),
        }
    }

    pub fn handle(&self) -> LooperCaptureHandle {
        self.handle.clone()
    }
}

impl Analyzer for LooperCaptureAnalyzer {
    fn prepare(&mut self, sample_rate: u32) {
        self.producer.prepare(sample_rate);
    }

    fn process(&mut self, samples: &[f32], _sample_rate_hz: f32, _at: Instant) {
        self.producer.push_samples(samples);
    }
}

#[derive(Clone)]
pub struct LooperCaptureHandle {
    control: CaptureFeedControl,
    consumer: Arc<Mutex<Option<CaptureFeedConsumer>>>,
}

pub struct CaptureLease {
    reader: Option<CaptureFeedConsumer>,
    home: LooperCaptureHandle,
}

impl std::ops::Deref for CaptureLease {
    type Target = CaptureFeedConsumer;
    fn deref(&self) -> &Self::Target {
        self.reader.as_ref().expect("live capture lease")
    }
}

impl std::ops::DerefMut for CaptureLease {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.reader.as_mut().expect("live capture lease")
    }
}

impl Drop for CaptureLease {
    fn drop(&mut self) {
        *self.home.consumer.lock().unwrap_or_else(|e| e.into_inner()) = self.reader.take();
    }
}

impl LooperCaptureHandle {
    pub(crate) fn new(control: CaptureFeedControl, consumer: CaptureFeedConsumer) -> Self {
        Self {
            control,
            consumer: Arc::new(Mutex::new(Some(consumer))),
        }
    }

    pub fn lend_consumer(&self) -> Option<CaptureLease> {
        self.take_consumer().map(|reader| CaptureLease {
            reader: Some(reader),
            home: self.clone(),
        })
    }

    pub fn set_enabled(&self, on: bool) {
        self.control.set_enabled(on);
    }

    pub fn is_enabled(&self) -> bool {
        self.control.is_enabled()
    }

    pub fn take_consumer(&self) -> Option<CaptureFeedConsumer> {
        self.consumer.lock().unwrap().take()
    }

    pub fn clear(&self) {
        self.control.clear();
    }

    pub fn source_rate(&self) -> u32 {
        self.control.source_rate()
    }
}

#[derive(Clone, Default)]
pub struct InputHealth {
    state: Arc<Mutex<InputHealthState>>,
}

#[derive(Default)]
struct InputHealthState {
    failure: Option<String>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl InputHealth {
    pub fn failure(&self) -> Option<String> {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .failure
            .clone()
    }

    pub fn report_failure(&self, reason: impl Into<String>) {
        let wake = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if state.failure.is_some() {
                return;
            }
            state.failure = Some(reason.into());
            state.wake.clone()
        };
        if let Some(wake) = wake {
            wake();
        }
    }

    pub fn set_wake(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        let failed = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            state.wake = Some(wake.clone());
            state.failure.is_some()
        };
        if failed {
            wake();
        }
    }
}

pub struct InputEngineBuilder {
    analyzers: Vec<Box<dyn Analyzer + Send>>,
    health: InputHealth,
}

impl Default for InputEngineBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl InputEngineBuilder {
    pub fn new() -> Self {
        Self {
            analyzers: Vec::new(),
            health: InputHealth::default(),
        }
    }

    pub fn health_handle(&self) -> InputHealth {
        self.health.clone()
    }

    pub fn with_analyzer<A>(mut self, analyzer: A) -> Self
    where
        A: Analyzer + 'static,
    {
        self.analyzers.push(Box::new(analyzer));
        self
    }

    pub fn with_pitch(mut self) -> (Self, TunerHandle) {
        let analyzer = PitchAnalyzer::new();
        let handle = analyzer.handle();
        self.analyzers.push(Box::new(analyzer));
        (self, handle)
    }

    pub fn with_looper_capture(mut self) -> (Self, LooperCaptureHandle) {
        let analyzer = LooperCaptureAnalyzer::new();
        let handle = analyzer.handle();
        self.analyzers.push(Box::new(analyzer));
        (self, handle)
    }

    pub fn prepare_analyzers(&mut self, source_rate: u32) {
        for analyzer in &mut self.analyzers {
            analyzer.prepare(source_rate);
        }
    }

    /// Route one mono stream to the prepared analyzers, including offline hosts.
    pub fn into_mono_callback(mut self, source_rate: u32) -> impl FnMut(&[f32]) + Send {
        self.prepare_analyzers(source_rate);
        let mut analyzers = self.analyzers;
        move |mono| {
            let now = Instant::now();
            for analyzer in &mut analyzers {
                analyzer.process(mono, source_rate as f32, now);
            }
        }
    }

    pub fn build(self) -> Result<InputEngine, AudioError> {
        self.build_with_selection(&AudioDeviceSelection::default())
    }

    pub fn build_with_selection(
        self,
        selection: &AudioDeviceSelection,
    ) -> Result<InputEngine, AudioError> {
        let input = InputRequest {
            device_id: selection.input_id.as_deref(),
        }
        .resolve()?;
        let source_rate = input.sample_rate();
        let health = self.health_handle();
        let callback_health = health.clone();
        let mut analyze = self.into_mono_callback(source_rate);
        let mut mono = Vec::with_capacity(2048);
        let stream = input.open(
            move |data, channels| {
                mono.clear();
                mono.reserve(data.len() / channels.max(1));
                for frame in data.chunks(channels) {
                    let mean = frame.iter().copied().sum::<f32>() / channels as f32;
                    mono.push(mean);
                }
                analyze(&mono);
            },
            move |err| callback_health.report_failure(format!("audio input stream: {err}")),
        )?;
        Ok(InputEngine { stream, health })
    }
}

pub struct InputEngine {
    stream: InputStream,
    health: InputHealth,
}

impl InputEngine {
    pub fn health_handle(&self) -> InputHealth {
        self.health.clone()
    }

    pub fn sample_rate_hz(&self) -> f32 {
        self.source_rate() as f32
    }

    pub fn source_rate(&self) -> u32 {
        self.stream.sample_rate()
    }
}

pub struct TunerEngine {
    _engine: InputEngine,
    handle: TunerHandle,
}

impl TunerEngine {
    pub fn new() -> Result<Self, AudioError> {
        let (builder, handle) = InputEngineBuilder::new().with_pitch();
        let engine = builder.build()?;
        Ok(Self {
            _engine: engine,
            handle,
        })
    }

    pub fn handle(&self) -> TunerHandle {
        self.handle.clone()
    }
}

#[cfg(test)]
mod tests;

mod pitch;
