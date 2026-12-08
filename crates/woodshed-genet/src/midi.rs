//! The desktop [`MidiBackend`]: a thin seam over `midi_runtime::MidiHost`,
//! the process's one MIDI owner (GUI plan R2). Ports, clock, events and
//! diagnostics go through the core's seam; pedal gestures go through the
//! owner's [`PedalHandle`]. The web host implements the same trait over
//! Web MIDI.

use midi_runtime::PedalHandle;
use std::sync::Mutex;
use woodshed_core::midi::{MidiBackend, MidiDiagnosticsStatus, PedalBindings, PedalTarget};

/// One per process; `Deref` reaches the owner's own pedal and status calls.
#[derive(Default)]
pub struct MidiHost {
    host: midi_runtime::MidiHost,
    /// Woodshed's stored two-action bindings and the action list they
    /// become, converted once per change rather than once per frame.
    actions: Mutex<(PedalBindings, Vec<ringdown_model::ActionDef>)>,
}

impl MidiHost {
    pub fn new() -> Self {
        Self {
            host: midi_runtime::MidiHost::new(),
            actions: Mutex::new((
                PedalBindings::default(),
                PedalBindings::default().profile().actions,
            )),
        }
    }
    /// Woodshed's pedal gestures and inputs, through the one admission gate.
    pub fn pedal(&self) -> PedalHandle {
        self.host.pedal()
    }
    fn actions(&self, bindings: &PedalBindings) -> Vec<ringdown_model::ActionDef> {
        let mut cache = self.actions.lock().unwrap();
        if cache.0 != *bindings {
            *cache = (bindings.clone(), bindings.profile().actions);
        }
        cache.1.clone()
    }
    /// The list stdio scripts may name. Configuration only; nothing is sent.
    pub fn set_pedal_bindings(&self, bindings: &PedalBindings) {
        self.host.pedal().set_actions(&self.actions(bindings));
    }
    /// Prepare the live controller gate from Woodshed's stored bindings.
    pub fn configure_pedal_inputs(
        &self,
        bindings: &PedalBindings,
        armed: bool,
        target: Option<PedalTarget>,
    ) {
        self.host
            .pedal()
            .configure_inputs(&self.actions(bindings), armed, target);
    }
}

impl std::ops::Deref for MidiHost {
    type Target = midi_runtime::MidiHost;
    fn deref(&self) -> &Self::Target {
        &self.host
    }
}
impl std::ops::DerefMut for MidiHost {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.host
    }
}

impl MidiBackend for MidiHost {
    fn set_diagnostics_recording(&mut self, recording: bool) {
        self.host.set_diagnostics_recording(recording);
    }
    fn diagnostics_status(&mut self) -> MidiDiagnosticsStatus {
        let status = self.host.diagnostics_status();
        MidiDiagnosticsStatus {
            available: status.available,
            recording: status.recording,
            history_available: status.history_available,
            retained_events: status.retained_events,
            capacity: status.capacity,
            overwritten: status.overwritten,
            truncated_events: status.truncated_events,
            recent_events: status.recent_events,
        }
    }
    fn diagnostics_export(&self) -> Result<Vec<u8>, String> {
        self.host.diagnostics_export()
    }
    fn poll(&mut self) {
        self.host.poll();
    }
    fn needs_service(&self) -> bool {
        self.host.needs_service()
    }
    fn input_ports(&self) -> Vec<String> {
        self.host.input_ports()
    }
    fn output_ports(&self) -> Vec<String> {
        self.host.output_ports()
    }
    fn connect_input(&mut self, port: Option<&str>) {
        self.host.connect_input(port);
    }
    fn connect_output(&mut self, port: Option<&str>) {
        self.host.connect_output(port);
    }
    fn connected_input(&self) -> Option<&str> {
        self.host.connected_input()
    }
    fn connected_output(&self) -> Option<&str> {
        self.host.connected_output()
    }
    fn clock_bpm(&self) -> Option<f32> {
        self.host.clock_bpm()
    }
    fn recent_events(&self) -> Vec<String> {
        self.host.recent_events()
    }
    fn set_clock_out(&mut self, enabled: bool, playing: bool, bpm: f32) {
        self.host.set_clock_out(enabled, playing, bpm);
    }
    fn output_ready(&self) -> bool {
        self.host.output_ready()
    }
    fn error(&self) -> Option<&str> {
        self.host.error()
    }
    fn output_status(&self) -> Option<&str> {
        self.host.output_status()
    }
}
