// SPDX-License-Identifier: MPL-2.0
//! The app's state: the shared screens' view state, the one session, and the
//! process's one MIDI owner. The session borrows the owner's pedal handle and
//! never opens a writer; this file carries out only what the session asks
//! the host to do (port choices and route requests) and projects the result.

use midi_runtime::MidiHost;
use ringdown_model::{Command, MidiPorts, PortRequest, Route, RouteRequest, Snapshot};
use ringdown_session::Session;
use ringdown_views::ViewState;

use crate::audition::Audition;

pub struct AppState {
    pub session: Session,
    /// `None` under test, where a recording bench stands in for the owner.
    pub midi: Option<MidiHost>,
    pub view: ViewState,
    /// What the screens read: the session's projection plus the port pickers.
    pub snapshot: Snapshot,
    ports: MidiPorts,
    /// The output last chosen this run, for Connect and Reopen. Never opened
    /// at startup: only an explicit choice opens a port (or the BLE radio).
    chosen_output: Option<String>,
    /// The audio device, opened on the first audition only.
    pub audition: Audition,
}

impl AppState {
    pub fn new(session: Session, midi: Option<MidiHost>) -> Self {
        let mut state = Self {
            session,
            midi,
            view: ViewState::default(),
            snapshot: Snapshot::default(),
            ports: MidiPorts::default(),
            chosen_output: None,
            audition: Audition::default(),
        };
        // This host carries out the Patterns screen's requests.
        state.view.patterns.enabled = true;
        state.list_ports();
        state.project();
        state
    }

    /// The screens' dispatch: one command to the session, then whatever host
    /// work it queued, then a fresh projection.
    pub fn send(&mut self, command: Command) {
        self.session.send(command);
        self.after_commands();
    }

    /// Patterns work the screens queued, route requests the session queued,
    /// then the projection.
    pub fn after_commands(&mut self) {
        crate::patterns::drain(self);
        self.session.watch_usb(self.view.tab.watches_usb());
        for request in self.session.take_route_requests() {
            self.route(request);
        }
        // Host-targeted mappings route to nothing in the app.
        let _ = self.session.take_host_events();
        self.project();
    }

    /// Once per frame. True while something needs frames.
    pub fn poll(&mut self) -> bool {
        let mut busy = false;
        if let Some(midi) = &mut self.midi {
            midi.poll();
            busy |= midi.needs_service() || midi.connected_input().is_some();
        }
        match self.audition.service() {
            Ok(playing) => busy |= playing,
            Err(error) => self.view.patterns.audition_notice = Some(error),
        }
        self.session.poll();
        self.after_commands();
        busy || self.session.needs_service()
    }

    pub fn project(&mut self) {
        if let Some(midi) = &self.midi {
            self.ports.output = midi.connected_output().map(str::to_owned);
            self.ports.input = midi.connected_input().map(str::to_owned);
        }
        let mut snapshot = self.session.snapshot();
        snapshot.ports = Some(self.ports.clone());
        if snapshot != self.snapshot {
            self.snapshot = snapshot;
        }
        let kit = self.session.kit();
        if kit != self.view.patterns.kit {
            self.view.patterns.kit = kit;
        }
        self.view.patterns.auditioning = self.audition.playing();
    }

    fn list_ports(&mut self) {
        if let Some(midi) = &self.midi {
            self.ports.outputs = midi.output_ports();
            self.ports.inputs = midi.input_ports();
        }
    }

    fn route(&mut self, request: RouteRequest) {
        let Some(midi) = &mut self.midi else {
            self.session
                .set_input_notice("No MIDI owner in this host".into());
            return;
        };
        match request {
            RouteRequest::Port(PortRequest::Output(port)) => {
                midi.connect_output(port.as_deref());
                self.chosen_output = port;
            },
            RouteRequest::Port(PortRequest::Input(port)) => midi.connect_input(port.as_deref()),
            RouteRequest::Port(PortRequest::Refresh) => self.list_ports(),
            RouteRequest::Connect(Route::Pedal) => match &self.chosen_output {
                Some(port) if midi.connected_output().is_none() => {
                    midi.connect_output(Some(port));
                },
                Some(_) => {},
                None => self
                    .session
                    .set_input_notice("Choose a MIDI output under MIDI ports".into()),
            },
            RouteRequest::Release(Route::Pedal) => midi.connect_output(None),
            // An explicit close and open of the selected output. Nothing is
            // replayed on it; the pedal gate sees a new receiver.
            RouteRequest::Reopen(Route::Pedal) => {
                if let Some(port) = midi.connected_output().map(str::to_owned) {
                    midi.connect_output(None);
                    midi.connect_output(Some(&port));
                }
            },
            // The session answers App and USB requests itself.
            RouteRequest::Connect(_) | RouteRequest::Release(_) | RouteRequest::Reopen(_) => {},
        }
    }
}
