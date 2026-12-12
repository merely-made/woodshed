//! One output device, one Firewheel graph clock, and control-owned projections.
//!
//! Native input remains independently lazy. Capture presently requires equal
//! nominal input/output rates; this does not imply synchronized hardware clocks.
//! Commands are bounded to 64 outstanding operations, preview envelopes to 16,
//! and prepared backing PCM to 16,777,216 frames across at most 256 segments.
//! Allocation, synthesis, resource collection and completed-take publication
//! run on the control thread. The processor owns its mutable recording storage.

use crate::{
    SampleBuffer, SequencerPattern, Sound,
    chord_audio::{ChordRender, render_chord},
    song::{PendingChange, Song, SongCursor},
};
use audio_runtime::{AudioHost, AudioMount, MountError, MountNeeds, RuntimeConfig};
use firewheel::{
    FirewheelConfig,
    channel_config::ChannelCount,
    collector::{ArcGc, OwnedGc},
    event::NodeEventType,
    node::NodeID,
};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

mod clock;
mod listening;
mod preview;
mod processor;
mod recovery;
#[cfg(test)]
mod tests;
pub use clock::{
    BEAT_TICKS, PROGRAM_TICKS_PER_BEAT, PreparedProgram, ProgramCard, ProgramDuration, ProgramEnd,
    ProgramEndReason, ProgramEpoch, ProgramEvent, ProgramLoop, ProgramPlan, ProgramPosition,
    ProgramSnapshot, ProgramStatus, ProgramToken, ProgramTransition, ProgramTransitionKind,
};
pub use listening::{ListeningWavObservation, MAX_LISTENING_WAV_BYTES};
use preview::PreviewWorker;
use processor::{
    ChordCache, Command, CompletedRecording, OutputNode, PreparedBacking, PreparedClick, Recording,
    RecordingScope, Shared,
};

pub(crate) const COMMAND_BOUND: usize = 64;
pub(crate) const MAX_BARS: usize = 256;
pub(crate) const MAX_PCM_FRAMES: usize = 16_777_216;
pub(crate) const MAX_PROGRAM_CARDS: usize = 256;
pub(crate) const MAX_PROGRAM_EVENTS: usize = 4096;
pub(crate) const MAX_PROGRAM_PCM_FRAMES: usize = 16_777_216;
pub(crate) const MAX_PROGRAM_VOICES: usize = 256;
pub(crate) const PROGRAM_TRANSITION_BOUND: usize = 256;
pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;
static RUNTIME_OBSERVATION_IDS: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputError(pub String);
impl std::fmt::Display for OutputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for OutputError {}
impl From<MountError> for OutputError {
    fn from(error: MountError) -> Self {
        Self(error.to_string())
    }
}
fn err(message: impl Into<String>) -> OutputError {
    OutputError(message.into())
}

/// Coherent processor publication, measured in graph/device frames.
/// `processing_blocks` counts node processing blocks, not CPAL callbacks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutputSnapshot {
    pub device_frames: u64,
    pub processing_blocks: u64,
    /// Callback-applied backing, play, stop or seek changes.
    pub transport_revision: u64,
    /// Linear gain applied by the callback, represented as f32 bits.
    pub output_gain_bits: u32,
    pub cursor: SongCursor,
    pub playing: bool,
    pub recording: bool,
    pub capture_armed: bool,
    pub capture_invalid: bool,
    pub preview_voices: usize,
    /// PCM previews admitted by the processor, including ones already ended.
    /// This is software admission evidence, not physical audibility.
    pub preview_starts: u64,
    pub click_playing: bool,
    pub click_step: usize,
    pub program: ProgramSnapshot,
    listening: listening::ListeningSnapshot,
}

pub struct OutputRuntime {
    observation_id: u64,
    mount: AudioMount,
    owns_host: bool,
    node: NodeID,
    shared: Arc<Shared>,
    returns: rtrb::Consumer<CompletedRecording>,
    program_transitions: rtrb::Consumer<ProgramTransition>,
    preview: PreviewWorker,
    song: Song,
    chord_cache: Vec<ChordCache>,
    metronome: (f32, bool),
    rate: u32,
    capture_attached: bool,
    capture_requested: bool,
    selected_capture_requested: bool,
    last_error: Option<OutputError>,
    next_program_epoch: u64,
    active_program_cards: Option<usize>,
    requested_program_revision: u64,
    listening_revision: u64,
    listening_source: Option<listening::PreparedListening>,
}

impl OutputRuntime {
    pub fn new() -> Result<Self, OutputError> {
        let host = AudioHost::open(RuntimeConfig {
            graph: graph_config(),
            output_block_frames: OUTPUT_BLOCK_FRAMES,
            ..Default::default()
        })
        .map_err(|e| err(e.to_string()))?;
        Self::build(&host, true)
    }

    /// Production graph/control without device enumeration or a native stream.
    pub fn offline(rate: u32) -> Result<Self, OutputError> {
        valid_rate(rate)?;
        let host =
            AudioHost::offline(graph_config(), rate, 0, 2).map_err(|e| err(e.to_string()))?;
        Self::build(&host, true)
    }

    /// Attach the practice graph to a host serviced by the embedding application.
    ///
    /// # Errors
    /// Returns an error if the host cannot accept a stereo practice graph.
    pub fn mount(host: &AudioHost) -> Result<Self, OutputError> {
        Self::build(host, false)
    }

    /// The process owner can lend this host to other product surfaces.
    pub fn host(&self) -> &AudioHost {
        self.mount.host()
    }

    fn build(host: &AudioHost, owns_host: bool) -> Result<Self, OutputError> {
        let mount = host.mount("Woodshed", MountNeeds::default())?;
        let shared = Arc::new(Shared::default());
        let (return_tx, returns) = rtrb::RingBuffer::new(COMMAND_BOUND);
        let (program_transition_tx, program_transitions) =
            rtrb::RingBuffer::new(PROGRAM_TRANSITION_BOUND);
        let (node, rate) = mount.with(|m| -> Result<_, OutputError> {
            let rate = m.sample_rate();
            valid_rate(rate)?;
            let node = m.add_node(
                OutputNode::new(shared.clone(), return_tx, program_transition_tx),
                None,
            )?;
            m.connect(node, m.output(), &[(0, 0), (1, 1)])?;
            Ok((node, rate))
        })??;
        let mut result = Self {
            observation_id: RUNTIME_OBSERVATION_IDS.fetch_add(1, Ordering::Relaxed),
            mount,
            owns_host,
            node,
            shared,
            returns,
            program_transitions,
            preview: PreviewWorker::new(),
            song: Song::new(),
            chord_cache: Vec::new(),
            metronome: (120.0, false),
            rate,
            capture_attached: false,
            capture_requested: false,
            selected_capture_requested: false,
            last_error: None,
            next_program_epoch: 0,
            active_program_cards: None,
            requested_program_revision: 0,
            listening_revision: 0,
            listening_source: None,
        };
        result.set_click_pattern(SequencerPattern::metronome(
            120.0,
            Default::default(),
            crate::Subdivision::QUARTER,
        ))?;
        result.set_song(Song::new())?;
        result.service()?;
        Ok(result)
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }
    /// Process-local diagnostic scope. Never a retained song or Card identity.
    pub fn observation_id(&self) -> u64 {
        self.observation_id
    }
    pub fn native_stream_count(&self) -> usize {
        usize::from(self.mount.is_current() && self.host().is_native())
    }
    /// CPAL status messages observed by control-side service, including messages
    /// that did not stop the device. This is independent of capture-loss errors.
    pub fn device_error_count(&self) -> u64 {
        self.host().device_message_count()
    }
    pub fn snapshot(&self) -> OutputSnapshot {
        self.shared.snapshot()
    }
    pub fn last_error(&self) -> Option<&OutputError> {
        self.last_error.as_ref()
    }
    pub fn set_wake(&mut self, wake: Wake) {
        self.preview.set_wake(wake);
    }
    pub fn preview_busy(&self) -> bool {
        self.preview.busy()
    }
    pub fn needs_service(&self) -> bool {
        let s = self.snapshot();
        self.preview.busy()
            || self.shared.commands.load(Ordering::Acquire) != 0
            || s.playing
            || s.listening.playing
            || matches!(
                s.program.status,
                ProgramStatus::Playing
                    | ProgramStatus::Paused
                    | ProgramStatus::WaitingManual
                    | ProgramStatus::Refused
                    | ProgramStatus::WaitingObserver
            )
            || s.click_playing
            || s.recording
            || s.capture_armed
            || s.preview_voices != 0
    }

    /// Publish completed takes and queue pending preview work. Standalone instances
    /// also service their host. Embedders call this before the process-wide service.
    pub fn service(&mut self) -> Result<(), OutputError> {
        // Completed media belongs to the product even after its host closes.
        self.collect_takes();
        self.mount.with(|_| ())?;
        if let Some(completion) = (self.shared.commands.load(Ordering::Acquire) < COMMAND_BOUND)
            .then(|| self.preview.take_completion())
            .flatten()
        {
            if completion.revision == self.shared.preview_revision.load(Ordering::Acquire) {
                self.send(Command::Preview {
                    revision: completion.revision,
                    buffer: Some(ArcGc::new(completion.buffer)),
                })?;
            }
        }
        if self.owns_host {
            let health = self
                .host()
                .service()
                .map_err(|e| err(format!("output service: {e}")))?;
            if let Some(problem) = health.messages.last() {
                self.last_error = Some(err(format!("output stream: {problem}")));
            }
            if !health.all_ok() {
                let problem = err("output stream stopped; create a fresh runtime to retry");
                self.last_error = Some(problem.clone());
                return Err(problem);
            }
        }
        let s = self.snapshot();
        if self.shared.commands.load(Ordering::Acquire) == 0 && !s.capture_armed && !s.recording {
            self.capture_requested = false;
            self.selected_capture_requested = false;
            self.song.pending.clear();
        }
        Ok(())
    }

    fn collect_takes(&mut self) {
        while let Ok(mut take) = self.returns.pop() {
            if take.stamp.valid
                && take.stamp.generation == self.shared.generation.load(Ordering::Acquire)
            {
                let scope = take.storage.scope;
                for (idx, bar) in take.storage.bars.iter_mut().enumerate() {
                    if bar.touched && scope.includes(idx) {
                        self.song.bars[idx].audio_buffer = Some(bar.pcm.clone());
                    }
                }
            } else if !take.stamp.valid
                && take.stamp.generation == self.shared.generation.load(Ordering::Acquire)
            {
                self.last_error = Some(err(
                    "recording invalidated by input loss; incomplete take discarded",
                ));
            }
        }
    }

    pub fn render_offline(&mut self, output: &mut [f32]) -> Result<(), OutputError> {
        if !output.len().is_multiple_of(2) {
            return Err(err("offline output must have complete stereo frames"));
        }
        if !self.owns_host {
            return Err(err("the embedding host owns offline rendering"));
        }
        self.mount.with(|_| ())?;
        self.host()
            .render(&[], output)
            .map_err(|e| err(e.to_string()))
    }

    fn send_boundary(&mut self, command: Command) -> Result<(), OutputError> {
        self.shared
            .boundaries
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < COMMAND_BOUND).then_some(n + 1)
            })
            .map_err(|_| err("pending boundary operation queue is full"))?;
        if let Err(error) = self.send(command) {
            self.shared.boundaries.fetch_sub(1, Ordering::Release);
            return Err(error);
        }
        Ok(())
    }
    pub fn clear_session(&mut self) -> Result<(), OutputError> {
        let song = Song::new();
        let data = PreparedBacking::prepare(&song, self.rate, &mut self.chord_cache)?;
        let generation = self
            .shared
            .generation
            .load(Ordering::Acquire)
            .wrapping_add(1);
        self.send(Command::Backing {
            data: Some(OwnedGc::new(data)),
            reset: true,
            clear: true,
            playing: false,
            generation,
        })?;
        self.cancel_worker();
        self.shared.generation.store(generation, Ordering::Release);
        self.song = song;
        self.listening_source = None;
        Ok(())
    }
    fn send(&mut self, command: Command) -> Result<(), OutputError> {
        self.send_with(|| Ok(command))
    }

    // Acquire the graph and reserve capacity before taking a one-shot input feed.
    fn send_with(
        &mut self,
        command: impl FnOnce() -> Result<Command, OutputError>,
    ) -> Result<(), OutputError> {
        self.mount.with(|m| {
            let pending = &self.shared.commands;
            // Only this control handle submits commands. The processor only
            // decreases the count, so space remains available while we prepare.
            if pending.load(Ordering::Acquire) >= COMMAND_BOUND {
                return Err(err("output command queue is full"));
            }
            let command = command()?;
            pending.fetch_add(1, Ordering::AcqRel);
            m.context()
                .queue_event_for(self.node, NodeEventType::custom(command));
            Ok(())
        })?
    }
    fn program_owns_output(&self) -> bool {
        let status = self.snapshot().program.status;
        (self.active_program_cards.is_some()
            && !matches!(status, ProgramStatus::Stopped | ProgramStatus::Complete))
            || matches!(
                status,
                ProgramStatus::Playing
                    | ProgramStatus::Paused
                    | ProgramStatus::WaitingManual
                    | ProgramStatus::Refused
                    | ProgramStatus::WaitingObserver
            )
    }

    pub fn queue(&mut self, change: PendingChange) -> Result<(), OutputError> {
        if self.selected_capture_requested && matches!(change, PendingChange::SeekTo { .. }) {
            return Err(err(
                "stop selected capture before selecting another backing segment",
            ));
        }
        if self.program_owns_output()
            && matches!(
                change,
                PendingChange::SetPlaying(true) | PendingChange::StartRecording { .. }
            )
        {
            return Err(err(
                "prepared program owns the output lane; stop it before backing playback or capture",
            ));
        }
        match change {
            PendingChange::StartRecording { bar_idx } => self.arm_capture(bar_idx, false),
            other => {
                self.send_boundary(Command::Boundary(other.clone()))?;
                if matches!(
                    other,
                    PendingChange::SeekTo { .. } | PendingChange::SetPlaying(_)
                ) {
                    self.cancel_worker();
                }
                self.song.pending.push(other);
                Ok(())
            },
        }
    }
}

impl crate::calibration::ClickControl for OutputRuntime {
    type Error = OutputError;
    fn start_click_pattern(&mut self, pattern: SequencerPattern) -> Result<(), Self::Error> {
        OutputRuntime::start_click_pattern(self, pattern)
    }
    fn set_click_pattern(&mut self, pattern: SequencerPattern) -> Result<(), Self::Error> {
        OutputRuntime::set_click_pattern(self, pattern)
    }
    fn play_click(&mut self) -> Result<(), Self::Error> {
        OutputRuntime::play_click(self)
    }
    fn stop_click(&mut self) -> Result<(), Self::Error> {
        OutputRuntime::stop_click(self)
    }
}

/// In a tab the graph renders on the page's own thread, two blocks ahead, so a
/// block has to outlast a slow repaint. Natively it has its own thread.
const OUTPUT_BLOCK_FRAMES: Option<u32> = if cfg!(target_arch = "wasm32") {
    Some(4096)
} else {
    None
};

fn graph_config() -> FirewheelConfig {
    FirewheelConfig {
        num_graph_inputs: ChannelCount::ZERO,
        num_graph_outputs: ChannelCount::STEREO,
        initial_node_capacity: 4,
        initial_edge_capacity: 4,
        event_queue_capacity: COMMAND_BOUND,
        immediate_event_capacity: COMMAND_BOUND,
        ..Default::default()
    }
}
fn valid_rate(rate: u32) -> Result<(), OutputError> {
    if (1000..=384_000).contains(&rate) {
        Ok(())
    } else {
        Err(err("output rate must be 1000..=384000 Hz"))
    }
}

mod program_control;

mod preview_control;

mod capture_control;

mod transport;
