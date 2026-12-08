// SPDX-License-Identifier: MPL-2.0
//! The process's one MIDI owner (GUI plan G2).
//!
//! Input is a connected `MidiIn`: its `midir` reader thread queues events,
//! derives BPM from incoming clock and runs the live controller gate. Output
//! is one worker thread that owns the output connection and emits 24-PPQN
//! clock, Start/Stop and admitted pedal gestures, so the `midir` handle never
//! crosses a thread boundary. Clock and pedal share that one writer; nothing
//! else opens an output. Hosts and the Ringdown session borrow a
//! [`PedalHandle`]; they never open a second writer.
//!
//! No retries, no replay after reconnect, and no message sent by configuration
//! changes, learning, listing or reopening. Outcomes stay honest: queued,
//! accepted by the OS, refused, uncertain.
// Public calls panic only on a poisoned lock, i.e. after another thread of
// this owner already panicked; documenting that on every method adds nothing.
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
/// The existing output worker. It owns the output connection (it calls
/// `connect_by_name` itself), so only plain-data commands cross its channel.
mod worker;

pub use diagnostic_status::DiagnosticsStatus;
pub use host::{MidiHost, format_event};
/// The process-wide diagnostic history, for decisions recorded by a host or
/// the session (keyboard input, for one).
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

/// The worker's published output readout: selection, readiness, counters and
/// the last failure. Serialized for status, diagnostics and scenario receipts.
#[derive(Clone, Default, serde::Serialize)]
pub struct OutputState {
    connected: Option<String>,
    /// Latest selection whose open/close attempt has completed.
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
    /// Retain an incomplete gesture across later refusal/reconnect/status updates.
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
    /// The receiver a fresh admission would address, if it is ready now.
    fn target(&self, selection: u64) -> Option<Target> {
        (self.ready && self.revision == selection).then_some(Target {
            revision: self.revision,
            generation: self.generation,
        })
    }
}
