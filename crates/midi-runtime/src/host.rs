//! The MIDI owner: ports, the output worker, controller input and diagnostics.
use super::*;
use std::thread::JoinHandle;
use woodshed_instrument::midi::{list_input_ports, list_output_ports};

/// One per process. Construct in a degraded state rather than failing: a
/// missing subsystem is reported through [`MidiHost::error`].
pub struct MidiHost {
    pedal: PedalHandle,
    input: Option<MidiIn>,
    requested_in: Option<String>,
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
        let pedal = PedalHandle::new(
            Dispatcher::new(tx.clone(), output_state.clone(), selection_revision.clone()),
            controller.clone(),
        );
        Self {
            pedal,
            input: None,
            requested_in: None,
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
        self.pedal.scripts.store(true, Ordering::Release);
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
        if self.input.as_ref().is_some_and(|input| !input.is_ready()) {
            self.controller.lock().unwrap().lost(&self.pedal.dispatcher);
            self.input = None;
            self.connected_in = None;
        }
        // A held momentary action ends when its receiver does.
        self.pedal.dispatcher.drop_stale_hold();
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
        let epoch = self
            .controller
            .lock()
            .unwrap()
            .replace_source(port.is_some(), &self.pedal.dispatcher);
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
                        self.controller
                            .lock()
                            .unwrap()
                            .replace_source(false, &self.pedal.dispatcher);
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
        self.controller
            .lock()
            .unwrap()
            .replace_source(false, &self.pedal.dispatcher);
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
