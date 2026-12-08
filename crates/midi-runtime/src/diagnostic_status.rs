//! The diagnostics readout and export, reached through the pedal handle so the
//! Ringdown session and any host read the same process-wide history.
use super::*;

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

/// The last readout and the history revision it was built from.
pub(crate) type Cache = ((bool, Option<u64>), DiagnosticsStatus);

impl PedalHandle {
    pub fn set_diagnostics_recording(&self, recording: bool) {
        diagnostics::set_recording(recording);
    }
    pub fn diagnostics_status(&self) -> DiagnosticsStatus {
        let revision = diagnostics::revision();
        let mut cache = self.diagnostics.lock().unwrap();
        if let Some((old, status)) = cache.as_ref() {
            if *old == revision {
                return status.clone();
            }
        }
        let mut status = DiagnosticsStatus {
            available: true,
            capacity: diagnostics::CAPACITY,
            ..Default::default()
        };
        if let Some(snapshot) = diagnostics::snapshot() {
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
            let skip = snapshot.events.len().saturating_sub(12);
            status.recent_events = snapshot
                .events
                .iter()
                .skip(skip)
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
        *cache = Some((revision, status.clone()));
        status
    }
    /// Freeze the same observation the scripting `status` command returns.
    ///
    /// # Errors
    /// Refuses before any history was recorded, or if encoding fails.
    pub fn diagnostics_export(&self) -> Result<Vec<u8>, String> {
        let status = self.status();
        if status["diagnostics"].is_null() {
            return Err("Record MIDI diagnostics before exporting a history".into());
        }
        serde_json::to_vec_pretty(
            &serde_json::json!({"format":"woodshed-midi-diagnostics","version":1,"status":status}),
        )
        .map_err(|error| error.to_string())
    }
}
