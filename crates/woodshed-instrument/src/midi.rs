#[cfg(feature = "ble-midi")]
pub mod ble;
pub mod diagnostics;

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use midir::{
    Ignore, MidiInput, MidiInputConnection, MidiInputPort, MidiOutput, MidiOutputConnection,
    MidiOutputPort,
};

#[derive(Debug)]
pub enum MidiError {
    Init(midir::InitError),
    PortNotFound(String),
    Connect(String),
    Send(midir::SendError),
    #[cfg(feature = "ble-midi")]
    Bluetooth(ble::Error),
}

impl std::fmt::Display for MidiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Init(e) => write!(f, "midi init: {e}"),
            Self::PortNotFound(name) => write!(f, "midi port not found: {name}"),
            Self::Connect(s) => write!(f, "midi connect: {s}"),
            Self::Send(e) => write!(f, "midi send: {e}"),
            #[cfg(feature = "ble-midi")]
            Self::Bluetooth(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for MidiError {}

impl From<midir::InitError> for MidiError {
    fn from(e: midir::InitError) -> Self {
        Self::Init(e)
    }
}

impl From<midir::SendError> for MidiError {
    fn from(e: midir::SendError) -> Self {
        Self::Send(e)
    }
}

pub const CLOCK_TICK: u8 = 0xF8;
pub const TRANSPORT_START: u8 = 0xFA;
pub const TRANSPORT_CONTINUE: u8 = 0xFB;
pub const TRANSPORT_STOP: u8 = 0xFC;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum MidiEvent {
    NoteOn {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    NoteOff {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    ControlChange {
        channel: u8,
        controller: u8,
        value: u8,
    },
    Clock,
    Start,
    Continue,
    Stop,
}

pub fn parse_message(bytes: &[u8]) -> Option<MidiEvent> {
    if bytes.is_empty() {
        return None;
    }
    let status = bytes[0];
    match status {
        CLOCK_TICK => return Some(MidiEvent::Clock),
        TRANSPORT_START => return Some(MidiEvent::Start),
        TRANSPORT_CONTINUE => return Some(MidiEvent::Continue),
        TRANSPORT_STOP => return Some(MidiEvent::Stop),
        _ => {},
    }
    if !(0x80..=0xEF).contains(&status) {
        return None;
    }
    let channel = status & 0x0F;
    let kind = status & 0xF0;
    match kind {
        0x80 => {
            let note = *bytes.get(1)?;
            let velocity = *bytes.get(2)?;
            if note > 127 || velocity > 127 {
                return None;
            }
            Some(MidiEvent::NoteOff {
                channel,
                note,
                velocity,
            })
        },
        0x90 => {
            let note = *bytes.get(1)?;
            let velocity = *bytes.get(2)?;
            if note > 127 || velocity > 127 {
                return None;
            }
            if velocity == 0 {
                Some(MidiEvent::NoteOff {
                    channel,
                    note,
                    velocity,
                })
            } else {
                Some(MidiEvent::NoteOn {
                    channel,
                    note,
                    velocity,
                })
            }
        },
        0xB0 => {
            let controller = *bytes.get(1)?;
            let value = *bytes.get(2)?;
            if controller > 127 || value > 127 {
                return None;
            }
            Some(MidiEvent::ControlChange {
                channel,
                controller,
                value,
            })
        },
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct MidiClockSync {
    history: VecDeque<Instant>,
    capacity: usize,
    smoothing: f32,
    smoothed_bpm: Option<f32>,
}

impl Default for MidiClockSync {
    fn default() -> Self {
        Self {
            history: VecDeque::with_capacity(24),
            capacity: 24,
            smoothing: 0.3,
            smoothed_bpm: None,
        }
    }
}

impl MidiClockSync {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.history.clear();
        self.smoothed_bpm = None;
    }

    pub fn record_tick(&mut self, at: Instant) {
        if self.history.len() >= self.capacity {
            self.history.pop_front();
        }
        self.history.push_back(at);
        self.recompute();
    }

    fn recompute(&mut self) {
        if self.history.len() < 2 {
            return;
        }
        let intervals: Vec<f32> = self
            .history
            .iter()
            .zip(self.history.iter().skip(1))
            .map(|(a, b)| b.duration_since(*a).as_secs_f32())
            .collect();
        let mean_secs_per_tick = intervals.iter().sum::<f32>() / intervals.len() as f32;
        if mean_secs_per_tick < 1e-6 {
            return;
        }
        let secs_per_beat = mean_secs_per_tick * 24.0;
        let raw_bpm = (60.0 / secs_per_beat).clamp(40.0, 240.0);
        self.smoothed_bpm = Some(match self.smoothed_bpm {
            None => raw_bpm,
            Some(prev) => prev + (raw_bpm - prev) * (1.0 - self.smoothing),
        });
    }

    pub fn estimated_bpm(&self) -> Option<f32> {
        self.smoothed_bpm
    }

    pub fn tick_count(&self) -> usize {
        self.history.len()
    }
}

pub fn list_input_ports() -> Result<Vec<String>, MidiError> {
    let input = MidiInput::new("woodshed-list")?;
    let ports = input.ports();
    let mut names = Vec::with_capacity(ports.len());
    for p in &ports {
        match input.port_name(p) {
            Ok(name) => names.push(name),
            Err(_) => names.push(String::from("<unnamed>")),
        }
    }
    Ok(names)
}

pub fn list_output_ports() -> Result<Vec<String>, MidiError> {
    let output = match MidiOutput::new("woodshed-list") {
        Ok(output) => output,
        Err(error) => {
            #[cfg(all(
                feature = "ble-midi",
                any(target_os = "macos", target_os = "linux", target_os = "windows")
            ))]
            {
                let _ = error;
                return Ok(vec![
                    ble::OUTPUT_NAME.into(),
                    ble::COMPAT_OUTPUT_NAME.into(),
                ]);
            }
            #[cfg(not(all(
                feature = "ble-midi",
                any(target_os = "macos", target_os = "linux", target_os = "windows")
            )))]
            {
                return Err(error.into());
            }
        },
    };
    let ports = output.ports();
    let mut names = Vec::with_capacity(ports.len());
    for p in &ports {
        match output.port_name(p) {
            Ok(name) => names.push(name),
            Err(_) => names.push(String::from("<unnamed>")),
        }
    }
    #[cfg(all(
        feature = "ble-midi",
        any(target_os = "macos", target_os = "linux", target_os = "windows")
    ))]
    for label in [ble::OUTPUT_NAME, ble::COMPAT_OUTPUT_NAME] {
        if !names.iter().any(|name| name == label) {
            names.push(label.into());
        }
    }
    Ok(names)
}

pub struct MidiOut {
    conn: OutputConnection,
}

enum OutputConnection {
    Port(PortOutput),
    #[cfg(all(
        feature = "ble-midi",
        any(target_os = "macos", target_os = "linux", target_os = "windows")
    ))]
    Bluetooth(ble::Output),
}

struct PortOutput {
    connection: MidiOutputConnection,
    port: MidiOutputPort,
    id: String,
    inventory: MidiOutput,
}
impl PortOutput {
    fn available(&self) -> bool {
        self.port.id() == self.id
            && self
                .inventory
                .ports()
                .iter()
                .any(|port| port == &self.port && port.id() == self.id)
    }
    fn send(&mut self, bytes: &[u8]) -> Result<(), MidiError> {
        if !self.available() {
            return Err(MidiError::Connect(
                "MIDI destination disappeared; message not submitted. Reconnect explicitly".into(),
            ));
        }
        self.connection.send(bytes)?;
        Ok(())
    }
}

fn find_output_port(output: &MidiOutput, name: &str) -> Result<MidiOutputPort, MidiError> {
    for p in output.ports() {
        if let Ok(pn) = output.port_name(&p) {
            if pn == name {
                return Ok(p);
            }
        }
    }
    Err(MidiError::PortNotFound(name.to_string()))
}

fn find_input_port(input: &MidiInput, name: &str) -> Result<MidiInputPort, MidiError> {
    for p in input.ports() {
        if let Ok(pn) = input.port_name(&p) {
            if pn == name {
                return Ok(p);
            }
        }
    }
    Err(MidiError::PortNotFound(name.to_string()))
}

#[derive(Clone, Debug, Default)]
pub struct MidiInState {
    pub received_events: u64,
    pub events: VecDeque<(Instant, MidiEvent)>,
    pub clock_sync: MidiClockSync,
}

impl MidiInState {
    pub const CAPACITY: usize = 256;

    pub fn events_since(&self, cursor: u64) -> Option<Vec<(Instant, MidiEvent)>> {
        let count = self.received_events.checked_sub(cursor)?;
        if count > self.events.len() as u64 {
            return None;
        }
        Some(
            self.events
                .iter()
                .skip(self.events.len() - count as usize)
                .copied()
                .collect(),
        )
    }

    fn push(&mut self, at: Instant, event: MidiEvent) {
        self.received_events = self.received_events.saturating_add(1);
        if matches!(event, MidiEvent::Clock) {
            self.clock_sync.record_tick(at);
        }
        if self.events.len() >= Self::CAPACITY {
            self.events.pop_front();
        }
        self.events.push_back((at, event));
    }
}

pub struct MidiIn {
    state: Arc<Mutex<MidiInState>>,
    _conn: MidiInputConnection<()>,
    port: MidiInputPort,
    id: String,
    inventory: MidiInput,
}

impl MidiIn {
    pub fn connect_by_name(port_name: &str) -> Result<Self, MidiError> {
        Self::connect_with_handler(port_name, |_| {})
    }

    pub fn connect_with_handler(
        port_name: &str,
        mut handler: impl FnMut(MidiEvent) + Send + 'static,
    ) -> Result<Self, MidiError> {
        let mut input = MidiInput::new("woodshed-in")?;
        input.ignore(Ignore::None);
        let port = find_input_port(&input, port_name)?;
        let inventory = MidiInput::new("woodshed-input-inventory")?;
        let id = port.id();
        let state = Arc::new(Mutex::new(MidiInState::default()));
        let state_for_callback = Arc::clone(&state);
        let conn = input
            .connect(
                &port,
                "woodshed-in",
                move |_timestamp_us, bytes, _| {
                    if let Some(event) = parse_message(bytes) {
                        state_for_callback
                            .lock()
                            .unwrap()
                            .push(Instant::now(), event);
                        handler(event);
                    }
                },
                (),
            )
            .map_err(|e| MidiError::Connect(format!("{e}")))?;
        Ok(Self {
            state,
            _conn: conn,
            port,
            id,
            inventory,
        })
    }

    pub fn is_ready(&self) -> bool {
        self.port.id() == self.id
            && self
                .inventory
                .ports()
                .iter()
                .any(|p| p == &self.port && p.id() == self.id)
    }

    pub fn snapshot(&self) -> MidiInState {
        self.state.lock().unwrap().clone()
    }

    pub fn reset(&self) {
        let mut s = self.state.lock().unwrap();
        s.events.clear();
        s.clock_sync.reset();
    }
}

#[cfg(test)]
mod tests;

mod output;
