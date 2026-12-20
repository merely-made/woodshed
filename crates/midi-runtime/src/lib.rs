#![allow(clippy::missing_panics_doc)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};

use ringdown_model::{ActionDef, Outcome, Report, Target};
use woodshed_instrument::midi::{MidiEvent, MidiIn, diagnostics};

mod controller;
mod diagnostic_status;
mod host;
mod pedal;
mod stdio;
mod worker;

pub use diagnostic_status::DiagnosticsStatus;
pub use host::{MidiHost, format_event};
pub use woodshed_instrument::midi::diagnostics as diagnostic_history;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub use pedal::PedalHandle;
use pedal::{Dispatcher, Request};

enum ClockCmd {
    Connect {
        target: Option<String>,
        revision: u64,
    },
    Transport {
        enabled: bool,
        playing: bool,
        bpm: f32,
    },
    Pedal(Request),
    Stop,
}

#[derive(Clone, Default, serde::Serialize)]
pub struct OutputState {
    connected: Option<String>,
    settled_revision: u64,
    revision: u64,
    status: Option<String>,
    error: Option<String>,
    ready: bool,
    generation: Option<u64>,
    rearm_required: bool,
    attempted: u64,
    accepted: u64,
    failed: u64,
    disconnects: u64,
    last_failure: Option<String>,
    pedal_failure: Option<Report>,
}
impl OutputState {
    fn closed_status(&self) -> String {
        let mut status = "Output closed".to_string();
        if let Some(error) = &self.last_failure {
            status.push_str(&format!(" · Last failure: {error}"));
        }
        self.append_pedal_failure(&mut status);
        status
    }
    fn append_pedal_failure(&self, status: &mut String) {
        if let Some(report) = &self.pedal_failure {
            let summary = report.summary();
            if self.last_failure.as_deref() != Some(summary.as_str()) {
                status.push_str(&format!(" · Last uncertain pedal: {summary}"));
            }
        }
    }
    fn failure(&mut self, error: String) {
        self.status = Some(error.clone());
        self.error = Some(error.clone());
        self.last_failure = Some(error);
    }
    fn target(&self, selection: u64) -> Option<Target> {
        (self.ready && self.revision == selection).then_some(Target {
            revision: self.revision,
            generation: self.generation,
        })
    }
}
