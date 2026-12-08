//! The desktop [`MidiBackend`]: a thin seam over `midi_runtime::MidiHost`,
//! the process's one MIDI owner (GUI plan R2). Ports, clock and events go
//! through the core's seam. Pedal actions, their inputs and diagnostics go
//! through the owner's `PedalHandle`, which the Ringdown session borrows
//! (GUI plan R3). The web host implements the same trait over Web MIDI.

use woodshed_core::midi::MidiBackend;

/// One per process; `Deref` reaches the owner's own pedal and status calls.
/// A newtype only because the trait and the owner live in different crates.
#[derive(Default)]
pub struct MidiHost {
    host: midi_runtime::MidiHost,
}

impl MidiHost {
    pub fn new() -> Self {
        Self {
            host: midi_runtime::MidiHost::new(),
        }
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
