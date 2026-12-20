pub trait MidiBackend {
    fn poll(&mut self) {}
    fn needs_service(&self) -> bool {
        false
    }

    fn input_ports(&self) -> Vec<String>;
    fn output_ports(&self) -> Vec<String>;
    fn connect_input(&mut self, port: Option<&str>);
    fn connect_output(&mut self, port: Option<&str>);
    fn connected_input(&self) -> Option<&str>;
    fn connected_output(&self) -> Option<&str>;
    fn clock_bpm(&self) -> Option<f32>;
    fn recent_events(&self) -> Vec<String>;
    fn set_clock_out(&mut self, enabled: bool, playing: bool, bpm: f32);
    fn output_ready(&self) -> bool {
        false
    }
    fn error(&self) -> Option<&str>;
    fn output_status(&self) -> Option<&str> {
        None
    }
}
