//! The MIDI owner: ports, the output worker, controller input and diagnostics.
use super::*;
use ringdown_model::ControllerBatch;
use std::thread::JoinHandle;
use woodshed_instrument::midi::{list_input_ports, list_output_ports};

/// Transient diagnostics readout; capture preference/history never enter settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiagnosticsStatus {
    pub available: bool,
    pub recording: bool,
    pub history_available: bool,
    pub retained_events: usize,
    pub capacity: usize,
    pub overwritten: u64,
    pub truncated_events: usize,
    pub recent_events: Vec<String>,
}

/// One per process. Construct in a degraded state rather than failing: a
/// missing subsystem is reported through [`MidiHost::error`].
pub struct MidiHost {
    diagnostics_cache: Option<((bool, Option<u64>), DiagnosticsStatus)>,
    pedal: PedalHandle,
    input: Option<MidiIn>,
    requested_in: Option<String>,
    input_cursor: u64,
    input_invalidated: bool,
    controller: Arc<Mutex<controller::Controller>>,
    connected_in: Option<String>,
    connected_out: Option<String>,
    requested_out: Option<String>,
    output_state: Arc<Mutex<OutputState>>,
    selection_revision: Arc<AtomicU64>,
    output_notice: Option<String>,
    output_error: Option<String>,
    clock_tx: Sender<ClockCmd>,
    clock_thread: Option<JoinHandle<()>>,
    worker_unavailable: bool,
    /// De-dup the per-tick clock-out pushes so a steady transport doesn't
    /// spam the channel every frame.
    last_out: (bool, bool, i32),
    error: Option<String>,
}

impl MidiHost {
    pub fn new() -> Self {
        let (tx, rx) = channel::<ClockCmd>();
        let output_state = Arc::new(Mutex::new(OutputState::default()));
        let worker_state = output_state.clone();
        let selection_revision = Arc::new(AtomicU64::new(0));
        let worker_selection = selection_revision.clone();
        let thread = std::thread::spawn(move || worker::run(rx, worker_state, worker_selection));
        let controller = Arc::new(Mutex::new(controller::Controller::default()));
        let pedal = PedalHandle {
            dispatcher: Dispatcher::new(
                tx.clone(),
                output_state.clone(),
                selection_revision.clone(),
            ),
            controller: controller.clone(),
        };
        Self {
            diagnostics_cache: None,
            pedal,
            input: None,
            requested_in: None,
            input_cursor: 0,
            input_invalidated: false,
            controller,
            connected_in: None,
            connected_out: None,
            requested_out: None,
            output_state,
            selection_revision,
            output_notice: None,
            output_error: None,
            clock_tx: tx,
            clock_thread: Some(thread),
            worker_unavailable: false,
            last_out: (false, false, -1),
            error: None,
        }
    }
    /// Opt-in shell control shares this host's connection and admission gate.
    pub fn enable_pedal_stdio(&self) {
        stdio::start(self.pedal.clone());
    }
    /// The one admission gate and live controller gate, for a host screen or
    /// the Ringdown session. Never a second writer.
    pub fn pedal(&self) -> PedalHandle {
        self.pedal.clone()
    }
    pub fn output_snapshot(&self) -> OutputState {
        self.output_state.lock().unwrap().clone()
    }
}

impl Default for MidiHost {
    fn default() -> Self {
        Self::new()
    }
}

impl MidiHost {
    pub fn needs_service(&self) -> bool {
        !self.worker_unavailable
            && (self.requested_out.is_some()
                || self.output_state.lock().unwrap().settled_revision
                    != self.selection_revision.load(Ordering::Acquire)
                || self.pedal.busy())
    }
    pub fn poll(&mut self) {
        let mut state = self.output_state.lock().unwrap();
        let mut invalidate = false;
        if !self.worker_unavailable
            && self
                .clock_thread
                .as_ref()
                .is_some_and(|thread| thread.is_finished())
        {
            self.worker_unavailable = true;
            self.selection_revision.fetch_add(1, Ordering::AcqRel);
            state.connected = None;
            state.ready = false;
            state.generation = None;
            state.failure(
                "MIDI output worker is unavailable; connection acceptance cleared; no replay"
                    .into(),
            );
            invalidate = true;
        }
        self.connected_out = state.connected.clone();
        self.output_error = state.error.clone();
        self.output_notice = state.status.clone().or_else(|| state.error.clone());
        drop(state);
        if invalidate {
            self.controller.lock().unwrap().invalidate();
        }
        // A held momentary action ends when its receiver does.
        self.pedal.dispatcher.drop_stale_hold();
    }

    pub fn set_diagnostics_recording(&mut self, recording: bool) {
        diagnostics::set_recording(recording);
    }
    pub fn diagnostics_status(&mut self) -> DiagnosticsStatus {
        let revision = diagnostics::revision();
        if let Some((old, status)) = &self.diagnostics_cache {
            if *old == revision {
                return status.clone();
            }
        }
        let snapshot = diagnostics::snapshot();
        let mut status = DiagnosticsStatus {
            available: true,
            capacity: diagnostics::CAPACITY,
            ..Default::default()
        };
        if let Some(snapshot) = snapshot {
            status.recording = snapshot.recording;
            status.history_available = true;
            status.retained_events = snapshot.events.len();
            status.capacity = snapshot.capacity;
            status.overwritten = snapshot.overwritten;
            status.truncated_events = snapshot
                .events
                .iter()
                .filter(|event| event.truncated)
                .count();
            status.recent_events = snapshot
                .events
                .iter()
                .rev()
                .take(12)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .map(|event| {
                    format!(
                        "#{} · {:.3} ms · {} · request {} · rev {:?} / gen {:?} · {:?} · {}{}",
                        event.sequence,
                        event.elapsed_micros as f64 / 1000.0,
                        event.stage,
                        event.request_id.map_or("—".into(), |id| id.to_string()),
                        event.revision,
                        event.generation,
                        event.bytes,
                        event.detail,
                        if event.truncated { " [truncated]" } else { "" }
                    )
                })
                .collect();
        }
        self.diagnostics_cache = Some((revision, status.clone()));
        status
    }
    /// Freeze the same observation the scripting `status` command returns.
    ///
    /// # Errors
    /// Refuses before any history was recorded, or if encoding fails.
    pub fn diagnostics_export(&self) -> Result<Vec<u8>, String> {
        let status = self.pedal.status();
        if status["diagnostics"].is_null() {
            return Err("Record MIDI diagnostics before exporting a history".into());
        }
        serde_json::to_vec_pretty(
            &serde_json::json!({"format":"woodshed-midi-diagnostics","version":1,"status":status}),
        )
        .map_err(|error| error.to_string())
    }

    pub fn input_ports(&self) -> Vec<String> {
        list_input_ports().unwrap_or_default()
    }

    pub fn output_ports(&self) -> Vec<String> {
        list_output_ports().unwrap_or_default()
    }

    pub fn connect_input(&mut self, port: Option<&str>) {
        if self.requested_in.as_deref() == port {
            return;
        }
        self.requested_in = port.map(str::to_owned);
        self.input_cursor = 0;
        self.input_invalidated = true;
        let epoch = self
            .controller
            .lock()
            .unwrap()
            .replace_source(port.is_some());
        match port {
            None => {
                self.input = None;
                self.connected_in = None;
                self.error = None;
            },
            Some(name) => {
                if self.connected_in.as_deref() == Some(name) {
                    return;
                }
                let controller = self.controller.clone();
                let dispatcher = self.pedal.dispatcher.clone();
                match MidiIn::connect_with_handler(name, move |event| {
                    controller
                        .lock()
                        .unwrap()
                        .receive(epoch, event, &dispatcher);
                }) {
                    Ok(m) => {
                        self.input = Some(m);
                        self.connected_in = Some(name.to_string());
                        self.error = None;
                    },
                    Err(e) => {
                        self.controller.lock().unwrap().replace_source(false);
                        self.input = None;
                        self.connected_in = None;
                        self.error = Some(format!("midi in: {e}"));
                    },
                }
            },
        }
    }

    pub fn connect_output(&mut self, port: Option<&str>) {
        if self.requested_out.as_deref() == port {
            return;
        }
        self.requested_out = port.map(str::to_string);
        self.controller.lock().unwrap().invalidate();
        self.output_notice = port.map(|_| "Opening MIDI output…".into());
        let revision = self.selection_revision.fetch_add(1, Ordering::AcqRel) + 1;
        if self
            .clock_tx
            .send(ClockCmd::Connect {
                target: port.map(str::to_string),
                revision,
            })
            .is_err()
        {
            self.output_state
                .lock()
                .unwrap()
                .failure("MIDI output worker stopped; command was not accepted".into());
        }
    }

    pub fn connected_input(&self) -> Option<&str> {
        self.connected_in.as_deref()
    }

    pub fn connected_output(&self) -> Option<&str> {
        self.connected_out.as_deref()
    }

    pub fn clock_bpm(&self) -> Option<f32> {
        self.input
            .as_ref()
            .and_then(|m| m.snapshot().clock_sync.estimated_bpm())
    }

    pub fn recent_events(&self) -> Vec<String> {
        let Some(m) = self.input.as_ref() else {
            return Vec::new();
        };
        let snap = m.snapshot();
        // Newest-first, drop the clock spam, keep the last handful, then
        // restore chronological (newest last) order.
        let mut recent: Vec<String> = snap
            .events
            .iter()
            .rev()
            .filter(|(_, e)| !matches!(e, MidiEvent::Clock))
            .take(6)
            .map(|(_, e)| format_event(e))
            .collect();
        recent.reverse();
        recent
    }

    pub fn set_clock_out(&mut self, enabled: bool, playing: bool, bpm: f32) {
        {
            let state = self.output_state.lock().unwrap();
            self.connected_out = state.connected.clone();
            self.output_error = state.error.clone();
            self.output_notice = state.status.clone().or_else(|| state.error.clone());
        }
        let key = (enabled, playing, bpm.round() as i32);
        if key == self.last_out {
            return;
        }
        self.last_out = key;
        if self
            .clock_tx
            .send(ClockCmd::Transport {
                enabled,
                playing,
                bpm,
            })
            .is_err()
        {
            self.output_state
                .lock()
                .unwrap()
                .failure("MIDI output worker stopped; transport intent was not accepted".into());
        }
    }

    /// Drain controller history for learning and display. Consume each fresh
    /// event once; live dispatch already happened on the input callback.
    pub fn pedal_input_events(&mut self) -> ControllerBatch {
        let mut batch = ControllerBatch {
            invalidated: std::mem::take(&mut self.input_invalidated),
            ..Default::default()
        };
        if self.input.as_ref().is_some_and(|input| !input.is_ready()) {
            self.controller.lock().unwrap().replace_source(false);
            self.input = None;
            self.connected_in = None;
            batch.invalidated = true;
            batch.notice = Some(
                "MIDI controller disconnected; inputs disarmed. Reopen the input explicitly."
                    .into(),
            );
        }
        if let Some(input) = &self.input {
            let snapshot = input.snapshot();
            let events = snapshot.events_since(self.input_cursor);
            self.input_cursor = snapshot.received_events;
            if let Some(events) = events {
                for (_, event) in events {
                    // This history is preparation/display only. Live events
                    // already visited the single callback-side edge gate.
                    if let Some(event) = controller::event(event) {
                        batch.events.push(event);
                    }
                }
            } else {
                self.controller.lock().unwrap().invalidate();
                batch.invalidated = true;
                batch.notice =
                    Some("MIDI controller history overflow/reset; inputs disarmed".into());
            }
        }
        if self.controller.lock().unwrap().take_invalidation() {
            batch.invalidated = true;
            batch.notice.get_or_insert_with(|| {
                "Controller/receiver lifetime changed; inputs disarmed".into()
            });
        }
        if let Some(notice) = self.controller.lock().unwrap().take_notice() {
            batch.notice.get_or_insert(notice);
        }
        batch
    }
    pub fn output_ready(&self) -> bool {
        let state = self.output_state.lock().unwrap();
        state.ready
            && state.revision == self.selection_revision.load(Ordering::Acquire)
            && !self.pedal.busy()
    }
    pub fn error(&self) -> Option<&str> {
        self.output_error.as_deref().or(self.error.as_deref())
    }

    pub fn output_status(&self) -> Option<&str> {
        self.output_notice.as_deref()
    }
}

impl Drop for MidiHost {
    fn drop(&mut self) {
        self.controller.lock().unwrap().replace_source(false);
        let _ = self.clock_tx.send(ClockCmd::Stop);
        if let Some(thread) = self.clock_thread.take() {
            let _ = thread.join();
        }
    }
}

/// A short display string for one incoming event.
pub fn format_event(e: &MidiEvent) -> String {
    match e {
        MidiEvent::NoteOn {
            channel,
            note,
            velocity,
        } => {
            format!("NoteOn ch{} {} v{}", channel + 1, note, velocity)
        },
        MidiEvent::NoteOff { channel, note, .. } => {
            format!("NoteOff ch{} {}", channel + 1, note)
        },
        MidiEvent::ControlChange {
            channel,
            controller,
            value,
        } => {
            format!("CC ch{} #{}={}", channel + 1, controller, value)
        },
        MidiEvent::Clock => "Clock".to_string(),
        MidiEvent::Start => "Start".to_string(),
        MidiEvent::Continue => "Continue".to_string(),
        MidiEvent::Stop => "Stop".to_string(),
    }
}

#[cfg(test)]
#[path = "output_request_tests.rs"]
mod output_request_tests;
