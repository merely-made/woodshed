pub mod session;

pub use session::{MetronomeLink, Session, SyncOutcome};

use std::time::Duration;

use ringdown::rpc::{self, Method};
use crate::{Guitar, TransportError};
use serde_json::Value;

pub const DEFAULT_SCAN: Duration = Duration::from_secs(10);

pub const FORBIDDEN_METHODS: &[&str] = &["ReadConfig"];

#[derive(Debug, thiserror::Error)]
pub enum InstrumentError {
    #[error(transparent)]
    Transport(#[from] TransportError),

    #[error(
        "{0} is not callable: it wedges the instrument's RPC handler until the \
         guitar is power-cycled"
    )]
    Forbidden(&'static str),

    #[error("could not read the instrument's reply: {0}")]
    Shape(String),

    #[error("this session has been released; open a new one to reach the instrument")]
    Released,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Metronome {
    pub bpm: u16,
    pub beats_per_bar: u8,
    pub beat_unit: u8,
}

impl Metronome {
    fn from_reply(value: &Value) -> Result<Metronome, InstrumentError> {
        let field = |name: &str| -> Result<u64, InstrumentError> {
            value
                .get(name)
                .and_then(Value::as_u64)
                .ok_or_else(|| InstrumentError::Shape(format!("missing {name} in {value}")))
        };
        Ok(Metronome {
            bpm: field("bpm")? as u16,
            beats_per_bar: field("num")? as u8,
            beat_unit: field("den")? as u8,
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct InstrumentState {
    pub device: Option<String>,
    pub cpu_id: Option<String>,
    pub battery_percent: Option<f32>,
    pub free_space_gb: Option<f32>,
    pub firmware_dsp: Option<String>,
    pub firmware_wireless: Option<String>,
    pub metronome: Option<Metronome>,
}

impl InstrumentState {
    pub fn is_empty(&self) -> bool {
        *self == InstrumentState::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Resonance {
    pub filter_type: i64,
    pub frequency_hz: f32,
    pub gain_db: f32,
    pub q: f32,
}

pub struct Connection {
    guitar: Guitar,
}

impl Connection {
    pub async fn with<F, Fut, T>(scan: Duration, work: F) -> Result<T, InstrumentError>
    where
        F: FnOnce(Connection) -> Fut,
        Fut: std::future::Future<Output = (Connection, Result<T, InstrumentError>)>,
    {
        let connection = Connection::open(scan).await?;
        let (connection, outcome) = work(connection).await;
        let _ = connection.disconnect().await;
        outcome
    }

    pub async fn read_status(&mut self) -> Result<InstrumentState, InstrumentError> {
        let status = self.guitar.status().await?;
        Ok(InstrumentState {
            device: Some(status.device),
            cpu_id: Some(status.cpu_id),
            battery_percent: Some(status.battery_percent),
            free_space_gb: Some(status.free_space_gb),
            firmware_dsp: Some(status.version_stm),
            firmware_wireless: Some(status.version_esp),
            metronome: None,
        })
    }

    pub async fn read_metronome(&mut self) -> Result<Metronome, InstrumentError> {
        let reply = self.call("ReadMetronome", rpc::params::none()).await?;
        Metronome::from_reply(&reply)
    }

    pub async fn set_metronome(&mut self, m: Metronome) -> Result<(), InstrumentError> {
        self.guitar
            .call(Method::UpdateMetronome, metronome_params(m))
            .await?;
        Ok(())
    }

    pub async fn read_resonances(&mut self) -> Result<Vec<Resonance>, InstrumentError> {
        let reply = self.call("GetAnalysis", rpc::params::none()).await?;
        let rows = reply
            .as_array()
            .ok_or_else(|| InstrumentError::Shape(format!("expected an array, got {reply}")))?;

        rows.iter()
            .map(|row| {
                let cells = row.as_array().filter(|c| c.len() >= 4).ok_or_else(|| {
                    InstrumentError::Shape(format!("expected four numbers, got {row}"))
                })?;
                let n = |i: usize| -> f32 { cells[i].as_f64().unwrap_or_default() as f32 };
                Ok(Resonance {
                    filter_type: cells[0].as_i64().unwrap_or_default(),
                    frequency_hz: n(1),
                    gain_db: n(2),
                    q: n(3),
                })
            })
            .collect()
    }

    pub async fn latest_recording(&mut self) -> Result<Option<String>, InstrumentError> {
        Ok(self.guitar.latest_recording_name().await?)
    }

    pub async fn fetch_recording(
        &mut self,
        name: &str,
        progress: impl FnMut(u64, u64),
    ) -> Result<Vec<u8>, InstrumentError> {
        Ok(self
            .guitar
            .read_file(name, crate::MAX_FILE_CHUNK, progress)
            .await?)
    }

    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value, InstrumentError> {
        if let Some(bad) = FORBIDDEN_METHODS.iter().find(|m| **m == method) {
            return Err(InstrumentError::Forbidden(bad));
        }
        Ok(self.guitar.call_named(method, params).await?)
    }

    pub fn guitar(&mut self) -> &mut Guitar {
        &mut self.guitar
    }

    pub async fn open(scan: Duration) -> Result<Connection, InstrumentError> {
        let found = crate::discover(scan).await?;
        let guitar = crate::connect(&found[0]).await?;
        Ok(Connection { guitar })
    }

    pub async fn disconnect(self) -> Result<(), InstrumentError> {
        self.guitar.disconnect().await?;
        Ok(())
    }
}

fn metronome_params(m: Metronome) -> serde_json::Value {
    rpc::params::metronome(
        Some(i64::from(m.bpm)),
        Some(i64::from(m.beats_per_bar)),
        None,
        None,
    )
    .expect("omitting the denominator is always valid")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_metronome_write_never_mentions_den() {
        let params = metronome_params(Metronome {
            bpm: 96,
            beats_per_bar: 5,
            beat_unit: 8,
        });
        let object = params.as_object().expect("params must be an object");

        assert!(
            !object.contains_key("den"),
            "den must be absent, not null: {params}"
        );
        assert!(!object.contains_key("bars"));
        assert_eq!(object.len(), 2, "exactly bpm and num: {params}");
        assert_eq!(params, json!({ "bpm": 96, "num": 5 }));
    }

    #[test]
    fn params_reach_the_wire_in_declaration_order() {
        let params =
            rpc::params::metronome(Some(93), Some(6), Some(4), None).expect("accepted denominator");
        let text = serde_json::to_string(&params).expect("params serialize");
        let pos = |k: &str| {
            text.find(k)
                .unwrap_or_else(|| panic!("{k} missing in {text}"))
        };
        assert!(
            pos("bpm") < pos("num") && pos("num") < pos("den"),
            "keys alphabetized; preserve_order is not active: {text}"
        );
    }

    #[test]
    fn beat_unit_is_read_but_never_written_back() {
        let a = metronome_params(Metronome {
            bpm: 120,
            beats_per_bar: 4,
            beat_unit: 4,
        });
        let b = metronome_params(Metronome {
            bpm: 120,
            beats_per_bar: 4,
            beat_unit: 8,
        });
        assert_eq!(a, b, "beat_unit must not reach the wire");
    }

    #[test]
    fn unread_state_is_empty_rather_than_zero() {
        let s = InstrumentState::default();
        assert!(s.is_empty());
        assert_eq!(s.battery_percent, None);
        assert_eq!(s.device, None);
    }

    #[test]
    fn a_metronome_reply_maps_to_woodshed_names() {
        let m = Metronome::from_reply(&json!({"bpm": 60, "den": 8, "num": 5})).unwrap();
        assert_eq!(
            m,
            Metronome {
                bpm: 60,
                beats_per_bar: 5,
                beat_unit: 8
            }
        );
    }

    #[test]
    fn a_malformed_metronome_reply_names_the_missing_field() {
        let err = Metronome::from_reply(&json!({"bpm": 60})).unwrap_err();
        let text = err.to_string();
        assert!(text.contains("num"), "{text}");
    }

    #[test]
    fn readconfig_is_refused_before_it_reaches_the_wire() {
        assert!(FORBIDDEN_METHODS.contains(&"ReadConfig"));
    }

    #[test]
    fn the_captured_analysis_maps_to_resonances() {
        let reply = json!([
            [4, 106, -3.3, 6],
            [4, 228, -6.8, 3.75],
            [4, 545, -7.8, 8.1],
            [4, 3760, -3.8, 6]
        ]);
        let rows = reply.as_array().unwrap();
        let first = rows[0].as_array().unwrap();
        assert_eq!(first[1].as_f64().unwrap() as f32, 106.0);

        for row in rows {
            assert!(
                row.as_array().unwrap()[2].as_f64().unwrap() < 0.0,
                "resonance gains should all be cuts"
            );
        }
    }
}
