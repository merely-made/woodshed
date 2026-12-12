//! Woodshed's audio realization, shared by the desktop and browser hosts.
//!
//! [`CpalBackend`] puts one output runtime behind the core's
//! [`AudioBackend`] seam, with the practice clock, looper and preview policy
//! around it. CPAL reaches the system driver natively and Web Audio in a tab,
//! so both hosts run the same graph. A tab has no microphone input yet, and no
//! threads: see `heartbeat` and `input_admission`.

use std::sync::{Arc, mpsc};
use std::time::Duration;

use woodshed_audio::output_runtime::{OutputError, OutputRuntime};
use woodshed_audio::{
    Bar, CalibrationOutcome, CalibrationSession, ChordRef, InputEngine, InputEngineBuilder,
    InputHealth, LooperCaptureHandle, OnsetAnalyzer, OnsetHandle, SequencerPattern, Song, Sound,
    Step, Subdivision, TimeSignature, Track, TunerHandle,
};
use woodshed_core::audio::{
    AudioAvailability, AudioBackend, AudioStreamStatus, CalibrationStatus, TransportState,
    TunerReading,
};
use woodshed_core::loop_plan::{LoopPlan, LoopSegmentId};
use woodshed_core::song::SongDoc;

mod heartbeat;
mod input_admission;
mod loop_projection;
mod microphone_access;
#[cfg(test)]
mod mixed_loop_tests;
mod music_clock;
mod music_program;
mod output_recovery;
mod practice_clock;
mod requests;
use heartbeat::OutputHeartbeat;
pub use loop_projection::CaptureSnapshot;
use loop_projection::LoopCaptures;
pub use requests::{
    AudioObservation, CardPreviewAdmission, admit_playback, observe_audio, publish_state,
    push_continuous, realize_request, service_audition_request,
};

/// A 4/4 quarter-note click at `bpm`, downbeat accented.
fn click_pattern(bpm: f32) -> SequencerPattern {
    let mut steps = vec![Step::Active { accent: true }];
    steps.extend(std::iter::repeat_n(Step::Active { accent: false }, 3));
    SequencerPattern {
        bpm,
        time_signature: TimeSignature::default(),
        subdivision: Subdivision::QUARTER,
        tracks: vec![Track {
            name: "click".to_string(),
            steps,
            sound: Sound::click(),
            muted: false,
        }],
    }
}

/// One input stream owns all three analyzers. The test-only stream variant
/// lets route tests exercise initialization without opening a device.
enum InputStream {
    Native {
        _engine: InputEngine,
    },
    /// Native ownership stays on input_admission's worker; these are handles only.
    Worker,
    #[cfg(any(test, feature = "test-support"))]
    Test,
    #[cfg(test)]
    TestOwner {
        _owner: Box<dyn std::any::Any>,
    },
}

pub struct InputSession {
    _stream: InputStream,
    tuner: TunerHandle,
    onset: OnsetHandle,
    capture: LooperCaptureHandle,
    health: InputHealth,
}

impl InputSession {
    fn open() -> Result<Self, String> {
        Self::open_with(|builder| {
            builder
                .build()
                .map(|engine| InputStream::Native { _engine: engine })
                .map_err(|e| format!("audio input: {e}"))
        })
    }

    fn open_with(
        open_stream: impl FnOnce(InputEngineBuilder) -> Result<InputStream, String>,
    ) -> Result<Self, String> {
        let onset_analyzer = OnsetAnalyzer::new();
        let onset = onset_analyzer.handle();
        let (builder, capture) = InputEngineBuilder::new()
            .with_analyzer(onset_analyzer)
            .with_looper_capture();
        let (builder, tuner) = builder.with_pitch();
        tuner.set_enabled(false);
        let health = builder.health_handle();
        Ok(Self {
            _stream: open_stream(builder)?,
            tuner,
            onset,
            capture,
            health,
        })
    }
}

/// Stands in for the microphone in tests.
#[cfg(any(test, feature = "test-support"))]
pub type InputFactory = Box<dyn FnMut() -> Result<InputSession, String>>;

/// An analyzer session that opened no device.
#[cfg(any(test, feature = "test-support"))]
pub fn successful_input() -> Result<InputSession, String> {
    InputSession::open_with(|mut builder| {
        builder.prepare_analyzers(48_000);
        Ok(InputStream::Test)
    })
}

pub struct CpalBackend {
    practice_clock: practice_clock::PracticeClockHost,
    /// One context, device stream and sample clock serve all output lanes.
    output: Option<OutputRuntime>,
    native_output: bool,
    retry_native_open: bool,
    gain: f32,
    heartbeat: Option<OutputHeartbeat>,
    transport_bridge_active: bool,
    last_metronome: Option<TransportState>,
    pack_pattern: Option<(String, SequencerPattern)>,
    song_transport_requested: bool,
    /// Opened only when an input feature is requested; retained across
    /// disabling features so all analyzers keep sharing one cpal stream.
    input: Option<InputSession>,
    input_admission: input_admission::Worker,
    input_wake: Option<Arc<dyn Fn() + Send + Sync>>,
    pending_capture: Option<input_admission::CaptureReservation>,
    pending_calibration: bool,
    input_session_epoch: u64,
    backing_revision: u64,
    /// Desired tuner state, including a failed enable request. Repeated
    /// synchronization must not reopen the microphone after a failure.
    tuner_requested: bool,
    capture_attached: bool,
    /// Render-time target accepted by arm_capture, retained until returns drain.
    recorder_capture_target: Option<usize>,
    recorder_capture_epoch: u64,
    session_reset_pending: bool,
    #[cfg(any(test, feature = "test-support"))]
    input_factory: Option<InputFactory>,
    /// The latency-calibration session driver.
    calib: CalibrationSession,
    /// Accepted input→output round-trip latency compensation (ms).
    latency_ms: Option<f32>,
    captures: LoopCaptures,
    /// Output failures survive an input retry.
    initial_error: Option<String>,
    input_problem: Option<String>,
    error: Option<String>,
}

/// Convert the core's neutral song document into the audio model.
fn to_song(doc: &SongDoc) -> Song {
    let mut song = Song::new();
    song.name = doc.name.clone();
    song.one_shot = doc.one_shot;
    song.click_enabled = doc.click;
    song.bars = doc
        .bars
        .iter()
        .map(|b| Bar {
            duration_seconds: None,
            legacy_clock: false,
            bpm: b.bpm,
            time_signature: TimeSignature::new(b.beats, 4),
            subdivision: Subdivision::QUARTER,
            chord_ref: (!b.is_silent()).then(|| ChordRef {
                formula_name: b.formula_name.clone(),
                root_freq_hz: b.root_freq_hz,
                pitches_hz: b.pitches_hz.clone(),
                label: b.chord_label.clone(),
            }),
            audio_buffer: None,
            backing_phrase: None,
            label: b.label.clone(),
            length: b.length,
        })
        .collect();
    if song.bars.is_empty() {
        song.bars.push(Bar::default());
    }
    song
}

impl CpalBackend {
    pub fn output_sample_rate(&self) -> Option<u32> {
        self.output.as_ref().map(OutputRuntime::sample_rate)
    }

    /// Read admitted backing and shared PCM without opening input, admitting a
    /// document, or invoking export (which deliberately refuses busy capture).
    pub fn recorder_observation(
        &self,
        saved_song: Option<&SongDoc>,
    ) -> woodshed_views::stage::RecorderObservation {
        use woodshed_views::stage::{RecorderBuffer, RecorderObservation};
        if self.session_reset_pending {
            return RecorderObservation::default();
        }
        let output_rate = self
            .output
            .as_ref()
            .filter(|o| {
                o.output_is_current() && (!self.native_output || self.output_stream_count() != 0)
            })
            .map(OutputRuntime::sample_rate);
        let (snapshot, capture_busy) = self
            .output
            .as_ref()
            .filter(|output| output.output_is_current())
            .map(OutputRuntime::capture_observation)
            .unwrap_or_default();
        let capture_busy = capture_busy || self.pending_capture.is_some();
        let plan = self.captures.plan.clone();
        let source = plan
            .as_ref()
            .map(|plan| woodshed_core::loop_plan::LooperSource::Set(plan.owner))
            .or_else(|| saved_song.map(|_| woodshed_core::loop_plan::LooperSource::SavedSong));
        let buffers = self
            .output
            .as_ref()
            .map(|output| {
                output
                    .song()
                    .bars
                    .into_iter()
                    .map(|bar| {
                        bar.audio_buffer.map(|buffer| RecorderBuffer {
                            samples: buffer.data,
                            sample_rate: buffer.sample_rate_hz,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        RecorderObservation {
            source,
            plan,
            saved_song: saved_song.cloned(),
            buffers,
            capture_target: self.recorder_capture_target.filter(|_| capture_busy),
            capture_epoch: capture_busy.then_some(self.recorder_capture_epoch),
            capture_busy,
            capture_armed: self.pending_capture.is_some() || snapshot.capture_armed,
            capture_invalid: snapshot.capture_invalid,
            recording_bar: snapshot.recording.then_some(snapshot.cursor.bar_idx),
            output_rate,
            input_rate: self.capture_source_rate(),
            input_permission_pending: self.input_admission.awaiting_permission(),
            status: if self.input_admission_pending() {
                let pending = if self.input_admission.awaiting_permission() {
                    if self.pending_capture.is_some() {
                        "Waiting for microphone permission in macOS. Stop cancels pending Record; recording has not started."
                    } else {
                        "Waiting for microphone permission in macOS."
                    }
                } else {
                    "Opening audio input… Stop cancels pending Record."
                };
                self.error()
                    .map_or_else(|| pending.into(), |error| format!("{error}; {pending}"))
            } else {
                self.error().map(str::to_owned).unwrap_or_else(|| {
                    if output_rate.is_none() {
                        "Audio output is unavailable.".into()
                    } else if self.input.is_none() {
                        "One shared output · input opens on Record".into()
                    } else {
                        "One shared output · input configuration opened".into()
                    }
                })
            },
        }
    }

    /// Runtime execution of a frozen saved-bar request; positional targets do
    /// not pass through the mutable UI editor cursor.
    pub fn recorder_arm_saved(&mut self, index: usize) -> Result<(), String> {
        self.request_capture(index, false)
    }
    pub fn recorder_clear_saved(&mut self, index: usize) -> Result<(), String> {
        if self.loop_capture_busy() {
            return Err("Stop recording / armed capture before clearing a saved bar.".into());
        }
        self.with_output(|output| output.clear_recording(index))
    }
    pub fn recorder_stop_capture(&mut self, index: usize, epoch: u64) -> Result<(), String> {
        if !self.loop_capture_busy()
            || self.recorder_capture_target != Some(index)
            || self.recorder_capture_epoch != epoch
        {
            return Err("The accepted capture has changed. Use its current Stop control.".into());
        }
        self.pending_capture = None;
        self.with_output(OutputRuntime::stop_capture_now)
    }

    /// Immutable completed material from the accepted output document. No
    /// transport command, input stream or requested projection is realized.
    pub fn export_backing(&mut self) -> Result<(Song, u32), String> {
        self.service();
        if self.session_reset_pending {
            return Err("Captured loops are waiting for the current session to restore.".into());
        }
        if self.loop_capture_busy() {
            return Err("Stop recording / armed capture before exporting WAV.".into());
        }
        let output = self.output.as_ref().ok_or("Audio output is unavailable.")?;
        Ok((output.song(), output.sample_rate()))
    }

    /// The caller services completed output returns before exporting this
    /// cheap immutable snapshot. Inactive Sets retain their completed takes.
    pub fn capture_snapshot(&self) -> Vec<CaptureSnapshot> {
        if self.session_reset_pending {
            Vec::new()
        } else {
            self.captures.snapshot()
        }
    }

    /// Hydrate completed takes after the host has cleared a prior session's
    /// audio identity. Installing custody does not replace accepted output;
    /// normal guarded Set-plan admission resolves these buffers by owner/Card.
    pub fn restore_loop_captures(&mut self, takes: Vec<CaptureSnapshot>) -> Result<(), String> {
        self.finish_session_reset()?;
        if self.loop_capture_busy() {
            return Err(
                "Stop recording / armed capture before restoring stored Set captures.".into(),
            );
        }
        self.captures.restore(takes)
    }

    /// Explicit recovery can clear a stored take before its edited Card clock
    /// is admissible. Other loaded material and other owners remain intact.
    pub fn clear_stored_capture(&mut self, id: LoopSegmentId) -> Result<(), String> {
        if id.set.0 == 0 || id.card.0 == 0 {
            return Err("Stored capture clear requires a nonzero Set/Card identity.".into());
        }
        self.finish_session_reset()?;
        self.service();
        if self.loop_capture_busy() {
            return Err(
                "Stop recording / armed capture before clearing a stored Card loop.".into(),
            );
        }
        if let Some(index) = self
            .captures
            .plan
            .as_ref()
            .and_then(|plan| plan.index_of(id))
        {
            self.with_output(|output| output.clear_recording(index))?;
        }
        self.captures.clear(id);
        Ok(())
    }

    pub fn preview_busy(&self) -> bool {
        self.output
            .as_ref()
            .is_some_and(OutputRuntime::preview_busy)
    }

    pub fn preview_voice_count(&self) -> usize {
        self.output
            .as_ref()
            .map_or(0, |output| output.snapshot().preview_voices)
    }
    pub fn output_observation_id(&self) -> Option<u64> {
        self.output.as_ref().map(OutputRuntime::observation_id)
    }

    pub fn output_stream_count(&self) -> usize {
        self.output
            .as_ref()
            .map_or(0, OutputRuntime::native_stream_count)
    }

    pub fn output_snapshot(&self) -> Option<woodshed_audio::OutputSnapshot> {
        self.output.as_ref().map(OutputRuntime::snapshot)
    }

    pub fn output_device_error_count(&self) -> Option<u64> {
        self.output.as_ref().map(OutputRuntime::device_error_count)
    }

    pub fn set_output_gain(&mut self, gain: f32) -> Result<(), String> {
        self.retry_output()?;
        self.with_output(|output| output.set_output_gain(gain))?;
        self.gain = gain.clamp(0.0, 1.0);
        Ok(())
    }

    pub fn validate_listening_wav(bytes: &[u8], start_ms: u64, end_ms: u64) -> Result<(), String> {
        OutputRuntime::validate_listening_wav(bytes, start_ms, end_ms)
            .map_err(|error| error.to_string())
    }

    pub fn set_listening_wav(
        &mut self,
        bytes: &[u8],
        start_ms: u64,
        end_ms: u64,
    ) -> Result<(), String> {
        self.with_output(|output| output.set_listening_wav(bytes, start_ms, end_ms))
    }

    pub fn set_listening_wav_playing(&mut self, playing: bool) -> Result<(), String> {
        if playing {
            self.retry_output()?;
        }
        self.with_output(|output| output.set_listening_wav_playing(playing))
    }

    pub fn set_extracted_wav(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.with_output(|output| output.set_extracted_wav(bytes))
    }

    pub fn clear_listening_wav(&mut self) -> Result<(), String> {
        self.with_output(OutputRuntime::clear_listening_wav)
    }

    pub fn listening_wav_observation(
        &self,
    ) -> Option<woodshed_audio::output_runtime::ListeningWavObservation> {
        self.output
            .as_ref()
            .and_then(OutputRuntime::listening_wav_observation)
    }

    pub fn backing_bar_count(&self) -> usize {
        self.output.as_ref().map_or(0, OutputRuntime::bar_count)
    }

    pub fn set_transport_bridge_active(&mut self, active: bool) {
        if self.transport_bridge_active != active {
            self.transport_bridge_active = active;
            if let Some(heartbeat) = &self.heartbeat {
                heartbeat.active(active || self.needs_service());
            }
        }
    }

    pub fn step_backing_bar(&mut self, forward: bool) -> Result<(), String> {
        if self.loop_capture_busy() {
            return Err("Stop recording before moving backing".into());
        }
        self.with_output(|output| output.step_bar(forward))
    }

    pub fn capture_source_rate(&self) -> Option<u32> {
        self.input.as_ref().map(|input| input.capture.source_rate())
    }

    pub fn song_playing(&self) -> bool {
        (!self.native_output || self.output_stream_count() != 0)
            && self
                .output
                .as_ref()
                .is_some_and(|output| output.output_is_current() && output.song().playing)
    }

    /// Acknowledging published status separates an actual new UI Play from
    /// stale true that ordinary dispatch still holds after a one-shot ends.
    pub fn observe_song_playing(&mut self) -> bool {
        let playing = self.song_playing();
        self.song_transport_requested = playing;
        playing
    }

    pub fn needs_service(&self) -> bool {
        self.input_admission_pending()
            || self.pending_capture.is_some()
            || self.pending_calibration
            || ((!self.native_output || self.output_stream_count() != 0)
                && self
                    .output
                    .as_ref()
                    .is_some_and(|output| output.output_is_current() && output.needs_service()))
    }

    /// Register both completion wakeups and the bounded idle context service.
    pub fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.input_admission.set_wake(wake.clone());
        self.input_wake = Some(wake.clone());
        if let Some(input) = &self.input {
            input.health.set_wake(wake.clone());
        }
        if let Some(output) = &mut self.output {
            output.set_wake(wake.clone());
            self.heartbeat = Some(OutputHeartbeat::start(wake));
        }
    }

    /// Context updates, capture retirement and stream failures are control
    /// work, including when every product transport is stopped.
    pub fn service(&mut self) {
        if let Some(output) = &mut self.output {
            let result = output.service();
            let problem = result.err().or_else(|| output.last_error().cloned());
            if !output.output_is_current() {
                self.retire_output_capture();
            }
            if let Some(error) = problem {
                self.output_failure(error);
            }
        }
        self.service_input_admission();
        self.retire_failed_input();
        if let Some(output) = &self.output {
            self.captures.remember(&output.song());
        }
        // Disabling the producer before Stop reaches the processor could
        // invalidate a valid take in a still-running block. Await retirement.
        if !self.loop_capture_busy() {
            self.recorder_capture_target = None;
            if let Some(input) = &self.input {
                input.capture.set_enabled(false);
            }
        }
        if let Some(heartbeat) = &self.heartbeat {
            heartbeat.active(self.transport_bridge_active || self.needs_service());
        }
    }

    /// A failed stream cannot finish a retained calibration or revive delayed
    /// capture work. Keep its handles failed until an explicit new request.
    fn retire_failed_input(&mut self) -> bool {
        let Some(reason) = self.input.as_ref().and_then(|input| input.health.failure()) else {
            return false;
        };
        if let Some(input) = &self.input {
            input.tuner.set_enabled(false);
            input.onset.set_enabled(false);
            input.capture.set_enabled(false);
        }
        self.pending_capture = None;
        self.pending_calibration = false;
        if self.calib.phase() == woodshed_audio::calibration::CalibrationPhase::Running {
            self.calibration_cancel();
        }
        self.input_error(reason);
        true
    }

    fn output_failure(&mut self, error: OutputError) -> String {
        let message = format!("audio output: {error}");
        self.initial_error = Some(message.clone());
        self.error = Some(message.clone());
        message
    }

    /// Exact control-side admission for an already resolved Card request.
    /// Return this operation's result, not an unrelated persistent error.
    pub fn admit_card_preview(
        &mut self,
        preview: &woodshed_core::card_timing::CardPreview,
    ) -> Result<(), String> {
        if !preview.0.is_empty() {
            self.retry_output()?;
        }
        let output = self.output.as_mut().ok_or("Audio output is unavailable.")?;
        // The view checks unmarked availability before declaring silence.
        // Silence still requires the output to retire the preceding preview.
        if preview.0.is_empty() {
            return output.cancel_preview().map_err(|error| error.to_string());
        }
        output
            .preview_card_pitches(&preview.0, preview.1, preview.2)
            .map_err(|error| error.to_string())
    }

    fn start_admitted_calibration(&mut self) {
        if self
            .input
            .as_ref()
            .is_none_or(|input| input.health.failure().is_some())
        {
            return;
        }
        self.pending_calibration = false;
        let Some(onset) = self.input.as_ref().map(|input| input.onset.clone()) else {
            return;
        };
        let Some(output) = self.output.as_mut() else {
            return;
        };
        let result = self.calib.start(output, &onset);
        if let Err(error) = result {
            self.output_failure(error);
            onset.set_enabled(false);
            // The atomic start retained prior output. Ordinary sync must
            // nevertheless restore its full request before caching it again.
            self.last_metronome = None;
        }
    }

    /// Resource and admission facts shared by every native audio surface.
    pub fn availability(&self) -> AudioAvailability {
        let output = match &self.output {
            None => self
                .initial_error
                .as_ref()
                .map(|reason| AudioStreamStatus::Failed(reason.clone()))
                .unwrap_or(AudioStreamStatus::Unavailable),
            Some(output) if output.output_is_current() && !self.native_output => {
                AudioStreamStatus::Offline
            },
            Some(_) if self.output_stream_count() == 0 => {
                AudioStreamStatus::Failed("The output stream is no longer active.".into())
            },
            Some(_) => AudioStreamStatus::Admitted,
        };
        let input = if let Some(input) = &self.input {
            input
                .health
                .failure()
                .map(AudioStreamStatus::Failed)
                .unwrap_or(AudioStreamStatus::Admitted)
        } else if self.input_admission.awaiting_permission() {
            AudioStreamStatus::AwaitingPermission
        } else if self.input_admission_pending() {
            AudioStreamStatus::Requested
        } else if let Some(reason) = &self.input_problem {
            AudioStreamStatus::Failed(reason.clone())
        } else {
            AudioStreamStatus::Unopened
        };
        AudioAvailability {
            output,
            input,
            tuner_active: self
                .input
                .as_ref()
                .is_some_and(|input| input.health.failure().is_none() && input.tuner.is_enabled()),
        }
    }

    /// Observed catalog sound must be a complete playable request. The generic
    /// runtime's empty/filtered no-op result is not an audition receipt.
    pub fn admit_audition_preview(
        &mut self,
        preview: &woodshed_core::card_timing::CardPreview,
    ) -> Result<(), String> {
        if preview.0.is_empty()
            || preview
                .0
                .iter()
                .any(|pitch| !pitch.is_finite() || *pitch <= 0.0)
        {
            return Err("The selected material has no complete playable pitch sequence.".into());
        }
        self.admit_card_preview(preview)
    }

    fn with_output<T>(
        &mut self,
        action: impl FnOnce(&mut OutputRuntime) -> Result<T, OutputError>,
    ) -> Result<T, String> {
        let Some(output) = self.output.as_mut() else {
            return Err(self
                .initial_error
                .clone()
                .unwrap_or_else(|| "Audio output is unavailable.".into()));
        };
        let result = action(output);
        result.map_err(|error| self.output_failure(error))
    }

    /// Open one output stream at startup. The shared microphone stream opens
    /// on the first tuner, calibration, or recording request. Missing devices
    /// degrade and [`error`](AudioBackend::error) reports the failure.
    pub fn new() -> Self {
        let mut backend = Self::with_runtime(OutputRuntime::new());
        backend.retry_native_open = backend.output.is_none();
        backend
    }

    fn with_runtime(runtime: Result<OutputRuntime, OutputError>) -> Self {
        let (output, error) = match runtime {
            Ok(output) => (Some(output), None),
            Err(error) => (None, Some(format!("audio output: {error}"))),
        };
        let native_output = output
            .as_ref()
            .is_some_and(|output| output.native_stream_count() != 0);
        Self {
            practice_clock: practice_clock::PracticeClockHost::default(),
            output,
            native_output,
            retry_native_open: false,
            gain: 1.0,
            heartbeat: None,
            transport_bridge_active: false,
            last_metronome: None,
            pack_pattern: None,
            song_transport_requested: false,
            input: None,
            input_admission: input_admission::Worker::new(),
            input_wake: None,
            pending_capture: None,
            pending_calibration: false,
            input_session_epoch: 0,
            backing_revision: 0,
            tuner_requested: false,
            capture_attached: false,
            recorder_capture_target: None,
            recorder_capture_epoch: 0,
            session_reset_pending: false,
            #[cfg(any(test, feature = "test-support"))]
            input_factory: None,
            calib: CalibrationSession::new(),
            latency_ms: None,
            captures: LoopCaptures::default(),
            initial_error: error.clone(),
            input_problem: None,
            error,
        }
    }

    /// Isolated scenario lane: the same sample processor without a device.
    pub fn offline_for_receipt() -> Self {
        Self::with_runtime(OutputRuntime::offline(48_000))
    }
    pub fn advance_receipt_frames(&mut self, frames: usize) -> Result<Vec<f32>, String> {
        if self.native_output || frames > 8192 {
            return Err(
                "Receipt frame pump requires a software output and at most 8192 frames.".into(),
            );
        }
        self.service();
        let mut pcm = vec![0.0; frames * 2];
        self.output
            .as_mut()
            .ok_or("No software output")?
            .render_offline(&mut pcm)
            .map_err(|e| e.to_string())?;
        self.service();
        Ok(pcm)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn offline_for_test() -> Self {
        let mut backend = Self::with_runtime(OutputRuntime::offline(48_000));
        backend.input_factory = Some(Box::new(|| panic!("unexpected native input request")));
        backend
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn process_for_test(&mut self, frames: usize) {
        self.service();
        self.output
            .as_mut()
            .unwrap()
            .render_offline(&mut vec![0.0; frames * 2])
            .unwrap();
        self.service();
    }

    /// Offline output with a stand-in microphone.
    #[cfg(any(test, feature = "test-support"))]
    pub fn offline_with_input(factory: InputFactory) -> Self {
        let mut backend = Self::offline_for_test();
        backend.input_factory = Some(factory);
        backend
    }

    /// Give every saved bar a full take of one constant level.
    #[cfg(any(test, feature = "test-support"))]
    pub fn install_saved_takes_for_test(&mut self, level: impl Fn(usize) -> f32) {
        let output = self.output.as_mut().unwrap();
        let mut song = output.song();
        for (index, bar) in song.bars.iter_mut().enumerate() {
            bar.audio_buffer = Some(woodshed_audio::SampleBuffer::new(
                vec![level(index); bar.duration_samples(48_000.0) as usize],
                48_000,
            ));
        }
        output.set_song(song).unwrap();
    }

    /// Explicit input requests can retry an earlier failure. A successful
    /// session is reused for every feature for the backend's lifetime.
    fn ensure_input(&mut self) -> bool {
        if let Some(input) = &self.input {
            if input.health.failure().is_none() {
                return true;
            }
            input.tuner.set_enabled(false);
            input.onset.set_enabled(false);
            input.capture.set_enabled(false);
        }
        if self.input.take().is_some() {
            self.capture_attached = false;
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Some(factory) = self.input_factory.as_mut() {
            let result = factory();
            return match result {
                Ok(input) => {
                    if let Some(wake) = &self.input_wake {
                        input.health.set_wake(wake.clone());
                    }
                    input.tuner.set_enabled(self.tuner_requested);
                    self.input = Some(input);
                    self.error = self.initial_error.clone();
                    self.input_problem = None;
                    true
                },
                Err(error) => {
                    self.input_error(error);
                    false
                },
            };
        }
        let result = self.input_admission.request(web_time::Instant::now());
        match result {
            Ok(()) => {
                self.input_problem = None;
                self.error = self.initial_error.clone();
                false
            },
            Err(error) => {
                self.input_error(error);
                false
            },
        }
    }

    fn ensure_capture_input(&mut self) -> Result<(), String> {
        self.finish_session_reset()?;
        if self.output.is_none() {
            return Err(self
                .initial_error
                .clone()
                .unwrap_or_else(|| "Audio output is unavailable.".into()));
        }
        // Only explicit request admission can open/retry input. A delayed
        // capture completion must not reopen a stream that has since failed.
        let input = self.input.as_ref().ok_or("Audio input is unavailable.")?;
        if let Some(reason) = input.health.failure() {
            return Err(reason);
        }
        let source_rate = input.capture.source_rate();
        let output_rate = self.output.as_ref().expect("output exists").sample_rate();
        if source_rate == 0 || source_rate != output_rate {
            let message = format!(
                "Recording input rate {source_rate} Hz does not match output rate {output_rate} Hz. The loaded backing remains unchanged."
            );
            self.error = Some(message.clone());
            return Err(message);
        }
        if !self.capture_attached {
            let capture = input.capture.clone();
            self.with_output(|output| output.attach_capture_handle(&capture))?;
            self.capture_attached = true;
        }
        Ok(())
    }

    fn check_set_capture_quota(&self) -> Result<(), String> {
        if self.captures.plan.is_none() {
            return Ok(());
        }
        let output = self
            .output
            .as_ref()
            .ok_or("Set capture output is unavailable.")?;
        self.captures
            .check_capture_quota(&output.song(), output.sample_rate())
    }

    /// A reset that met output backpressure must finish before admitting
    /// incoming session-local ids. Old PCM cannot be inherited by those ids.
    fn finish_session_reset(&mut self) -> Result<(), String> {
        if self.session_reset_pending {
            if self.output.is_some() {
                self.with_output(OutputRuntime::clear_session)?;
            }
            self.captures = LoopCaptures::default();
            self.backing_revision = self.backing_revision.wrapping_add(1);
            self.session_reset_pending = false;
        }
        Ok(())
    }

    /// The existing click lane consumes the same hydrated pattern as export.
    pub fn sync_pack(
        &mut self,
        selection: Option<&audio_packs::PackSelection>,
        transport: TransportState,
    ) -> Result<(), String> {
        let revision = selection.map(audio_packs::PackSelection::revision);
        if self.pack_pattern.as_ref().map(|p| &p.0) == revision.as_ref() {
            return Ok(());
        }
        if self.loop_capture_busy() {
            return Err("Stop recording / armed capture before updating the drum kit.".into());
        }
        let mut pattern = match selection {
            Some(selection) => selection.hydrated_pattern().map_err(|e| e.to_string())?,
            None => click_pattern(transport.bpm),
        };
        pattern.bpm = transport.bpm;
        self.with_output(|output| {
            if selection.is_some() {
                output.set_pack_pattern_playing(pattern.clone(), transport.playing)
            } else {
                output.set_click_pattern_playing(pattern.clone(), transport.playing)
            }
        })?;
        self.pack_pattern = revision.map(|revision| (revision, pattern));
        self.last_metronome = Some(transport);
        Ok(())
    }

    /// End a calibration run: disable onset detection and restore the
    /// ordinary click lane, stopped. A refused restoration leaves the cache
    /// invalid so ordinary synchronization retries the full pattern/state.
    fn end_calibration(&mut self) {
        if let Some(o) = self.input.as_ref().map(|input| &input.onset) {
            o.set_enabled(false);
        }
        let _ = self
            .with_output(|output| output.set_click_pattern_playing(click_pattern(120.0), false));
        self.last_metronome = None;
    }
}

impl AudioBackend for CpalBackend {
    fn set_metronome(&mut self, transport: TransportState) {
        if !transport.playing && self.output.as_ref().is_some_and(|o| !o.output_is_current()) {
            self.last_metronome = None;
            return;
        }
        if self.last_metronome == Some(transport) {
            return;
        }
        if transport.playing && self.retry_output().is_err() {
            return;
        }
        let restore_pattern = self.last_metronome.is_none();
        let mut pattern = self
            .pack_pattern
            .as_ref()
            .map(|p| p.1.clone())
            .unwrap_or_else(|| click_pattern(transport.bpm));
        pattern.bpm = transport.bpm;
        let packed = self.pack_pattern.is_some();
        if self
            .with_output(|output| {
                if restore_pattern {
                    if packed {
                        output.set_pack_pattern_playing(pattern, transport.playing)
                    } else {
                        output.set_click_pattern_playing(pattern, transport.playing)
                    }
                } else {
                    output.set_metronome(transport.bpm, transport.playing)
                }
            })
            .is_ok()
        {
            self.last_metronome = Some(transport);
        }
    }

    fn set_tuner_enabled(&mut self, enabled: bool) {
        let enabling = enabled && !self.tuner_requested;
        self.tuner_requested = enabled;
        if enabling && !self.ensure_input() {
            return;
        }
        if let Some(input) = self.input.as_ref() {
            let active = enabled && input.health.failure().is_none();
            if input.tuner.is_enabled() != active {
                input.tuner.set_enabled(active);
            }
        }
    }

    fn tuner_reading(&self) -> Option<TunerReading> {
        let input = self.input.as_ref()?;
        if input.health.failure().is_some() {
            return None;
        }
        let tuner = &input.tuner;
        if !tuner.is_enabled() {
            return None;
        }
        let snap = tuner.snapshot();
        let level = snap.input_level;
        snap.note.map(|n| TunerReading {
            note: n.name.to_string(),
            octave: n.octave,
            cents: n.cents_offset,
            in_tune: n.in_tune,
            level,
        })
    }

    fn set_song(&mut self, doc: &SongDoc) {
        let _ = self.try_set_song(doc);
    }

    fn try_set_song(&mut self, doc: &SongDoc) -> Result<(), String> {
        doc.validate_bar_ids()?;
        if doc
            .bars
            .iter()
            .any(|bar| !bar.bpm.is_finite() || bar.bpm <= 0.0 || bar.beats == 0 || bar.length == 0)
        {
            return Err("Saved backing contains an unsupported tempo, meter or hold. Its authored payload remains unchanged.".into());
        }
        self.finish_session_reset()?;
        self.service();
        if self.loop_capture_busy() {
            return Err("Stop recording / armed capture before updating the loaded backing. The currently loaded material remains active.".into());
        }
        let current = self
            .output
            .as_ref()
            .ok_or("Audio output is unavailable.")?
            .song();
        self.captures.remember(&current);
        let mut projected = to_song(doc);
        for (bar, authored) in projected.bars.iter_mut().zip(&doc.bars) {
            bar.audio_buffer = self.captures.saved_song.get(&authored.id).cloned();
        }
        projected.playing = current.playing;
        self.with_output(|output| output.set_song(projected))?;
        self.backing_revision = self.backing_revision.wrapping_add(1);
        self.captures.plan = None;
        self.captures.saved_bar_order = doc.bars.iter().map(|bar| bar.id).collect();
        if let Some(input) = &self.input {
            input.capture.set_enabled(false);
        }
        Ok(())
    }

    fn set_loop_plan(&mut self, plan: &LoopPlan) -> Result<(), String> {
        self.finish_session_reset()?;
        self.service();
        if self.loop_capture_busy() {
            return Err("Stop recording / armed capture before updating the loaded backing. The currently loaded Cards remain active.".into());
        }
        let current = self
            .output
            .as_ref()
            .ok_or("Set backing output is unavailable.")?
            .song();
        let mut projected = self.captures.prepare_replacement(&current, plan)?;
        projected.playing = current.playing;
        self.with_output(|output| output.set_song(projected))?;
        self.backing_revision = self.backing_revision.wrapping_add(1);
        self.captures.plan = Some(plan.clone());
        Ok(())
    }

    fn clear_loop_session(&mut self) {
        self.input_session_epoch = self.input_session_epoch.wrapping_add(1);
        self.pending_capture = None;
        self.pending_calibration = false;
        self.recorder_capture_target = None;
        if let Some(input) = &self.input {
            input.capture.set_enabled(false);
            input.capture.clear();
        }
        self.session_reset_pending = true;
        let _ = self.finish_session_reset();
    }

    fn loop_arm_record(&mut self, id: LoopSegmentId) -> Result<(), String> {
        let index = self.captures.index_of(id)?;
        self.request_capture(index, true)
    }

    fn loop_clear(&mut self, id: LoopSegmentId) -> Result<(), String> {
        let index = self.captures.index_of(id)?;
        if self.loop_capture_busy() {
            return Err("Stop recording / armed capture before clearing a Card loop.".into());
        }
        self.with_output(|output| output.clear_recording(index))?;
        self.captures.clear(id);
        Ok(())
    }

    fn loop_capture_busy(&self) -> bool {
        self.pending_capture.is_some()
            || self
                .output
                .as_ref()
                .is_some_and(|output| output.output_is_current() && output.capture_busy())
    }

    fn loop_stop_record(&mut self) {
        self.pending_capture = None;
        let _ = self.with_output(OutputRuntime::stop_capture_now);
    }

    fn set_song_transport(&mut self, playing: bool) {
        if self.song_transport_requested != playing {
            if playing && self.retry_output().is_err() {
                return;
            }
            let accepted = if playing {
                self.with_output(OutputRuntime::play)
            } else {
                self.with_output(OutputRuntime::stop)
            };
            if accepted.is_ok() {
                self.song_transport_requested = playing;
            }
        }
    }

    fn song_rewind(&mut self) {
        let _ = self.with_output(OutputRuntime::rewind);
    }

    fn song_bar(&self) -> Option<usize> {
        self.output
            .as_ref()
            .map(|output| output.snapshot().cursor.bar_idx)
    }

    fn cancel_preview(&mut self) {
        let _ = self.with_output(OutputRuntime::cancel_preview);
    }

    fn preview_pitches(&mut self, pitches_hz: &[f32], duration_secs: f32, strum_ms: f32) {
        if self.retry_output().is_err() {
            return;
        }
        let _ =
            self.with_output(|output| output.preview_pitches(pitches_hz, duration_secs, strum_ms));
    }

    fn preview_phrase(
        &mut self,
        before_hz: &[f32],
        after_hz: &[f32],
        chord_duration_secs: f32,
        gap_secs: f32,
        strum_ms: f32,
    ) {
        if self.retry_output().is_err() {
            return;
        }
        let _ = self.with_output(|output| {
            output.preview_phrase(before_hz, after_hz, chord_duration_secs, gap_secs, strum_ms)
        });
    }

    fn preview_note(&mut self, freq_hz: f32, duration_secs: f32) {
        if self.retry_output().is_err() {
            return;
        }
        let _ = self.with_output(|output| output.preview_note(freq_hz, duration_secs));
    }

    fn calibration_start(&mut self) {
        if self.retry_output().is_err() {
            return;
        }
        if !self.ensure_input() {
            self.pending_calibration = self.input_admission_pending();
            return;
        }
        self.start_admitted_calibration();
    }

    fn calibration_poll(&mut self) -> CalibrationStatus {
        if self.retire_failed_input() {
            return CalibrationStatus::Unavailable;
        }
        if self.pending_calibration {
            return CalibrationStatus::Running {
                clicks_fired: 0,
                total: woodshed_audio::calibration::CALIBRATION_CLICKS,
            };
        }
        let Some(onset) = self.input.as_ref().map(|input| input.onset.clone()) else {
            return CalibrationStatus::Unavailable;
        };
        let Some(output) = self.output.as_mut() else {
            return CalibrationStatus::Unavailable;
        };
        let result = self.calib.poll(output, &onset);
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(error) => {
                self.output_failure(error);
                self.end_calibration();
                return CalibrationStatus::Unavailable;
            },
        };
        match outcome {
            CalibrationOutcome::InProgress {
                clicks_fired,
                total_clicks,
            } => CalibrationStatus::Running {
                clicks_fired,
                total: total_clicks,
            },
            CalibrationOutcome::Success {
                latency,
                matched_pairs,
                total_clicks,
            } => {
                self.end_calibration();
                CalibrationStatus::Success {
                    latency_ms: latency.as_secs_f32() * 1000.0,
                    matched: matched_pairs,
                    total: total_clicks,
                }
            },
            CalibrationOutcome::InsufficientPairs {
                matched_pairs,
                total_clicks,
            } => {
                self.end_calibration();
                CalibrationStatus::Insufficient {
                    matched: matched_pairs,
                    total: total_clicks,
                }
            },
            CalibrationOutcome::EngineUnavailable => CalibrationStatus::Unavailable,
        }
    }

    fn calibration_cancel(&mut self) {
        self.pending_calibration = false;
        if let Some(output) = self.output.as_mut() {
            let result = self.calib.cancel(output);
            if let Err(error) = result {
                self.output_failure(error);
            }
        }
        self.end_calibration();
    }

    fn latency_ms(&self) -> Option<f32> {
        self.latency_ms
    }

    fn set_latency_ms(&mut self, ms: Option<f32>) {
        self.latency_ms = ms;
    }

    fn song_arm_record(&mut self, bar_idx: usize) {
        if let Err(error) = self.recorder_arm_saved(bar_idx) {
            self.error = Some(error);
        }
    }

    fn song_stop_record(&mut self) {
        self.loop_stop_record();
    }

    fn song_clear_loop(&mut self, bar_idx: usize) {
        if let Err(error) = self.recorder_clear_saved(bar_idx) {
            self.input_error(error);
        }
    }

    fn song_set_record_replace(&mut self, replace: bool) {
        if self
            .output
            .as_ref()
            .is_some_and(|output| output.song().record_replace != replace)
        {
            let _ = self.with_output(|output| output.set_record_replace(replace));
        }
    }

    fn song_recording(&self) -> bool {
        self.output
            .as_ref()
            .map(|output| output.output_is_current() && output.snapshot().recording)
            .unwrap_or(false)
    }

    fn song_loop_bars(&self) -> Vec<bool> {
        self.output
            .as_ref()
            .map(|output| {
                output
                    .song()
                    .bars
                    .iter()
                    .map(|bar| bar.audio_buffer.is_some())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

#[cfg(test)]
mod tests;
