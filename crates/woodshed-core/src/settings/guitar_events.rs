//! What a host-targeted guitar mapping does in Woodshed (GUI plan R7).
//!
//! Ringdown hands Woodshed the id of each press on a mapping whose target is
//! the host. This table, part of the Looper settings, says which Looper
//! transport action that press drives. The player edits it; ids with no row
//! do nothing.

use ringdown_model::ActionId;
use serde::{Deserialize, Serialize};

/// A Looper transport action a guitar press can drive. Each goes through
/// Hocket's host policy like the Looper's own buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LooperTransport {
    PlayPause,
    Stop,
    Rewind,
    /// Record on the selected Card.
    Record,
    Click,
}
impl LooperTransport {
    pub const ALL: [LooperTransport; 5] = [
        Self::PlayPause,
        Self::Stop,
        Self::Rewind,
        Self::Record,
        Self::Click,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::PlayPause => "Play or pause",
            Self::Stop => "Stop",
            Self::Rewind => "Rewind",
            Self::Record => "Record the selected Card",
            Self::Click => "Click on or off",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuitarEventRoute {
    pub action: ActionId,
    pub transport: LooperTransport,
}

/// One row per guitar action id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GuitarEvents(pub Vec<GuitarEventRoute>);

impl Default for GuitarEvents {
    /// The guitar's own looper presses drive the Looper's matching actions
    /// once the player points their mappings at Woodshed.
    fn default() -> Self {
        let row = |id: &str, transport| GuitarEventRoute {
            action: ActionId::new(id).expect("a seed id"),
            transport,
        };
        Self(vec![
            row("loop-play-stop", LooperTransport::PlayPause),
            row("loop-record", LooperTransport::Record),
        ])
    }
}

impl GuitarEvents {
    pub fn transport(&self, action: &ActionId) -> Option<LooperTransport> {
        self.0
            .iter()
            .find(|row| &row.action == action)
            .map(|row| row.transport)
    }
    /// Point `action` at `transport`, or remove its row with `None`.
    pub fn set(&mut self, action: &ActionId, transport: Option<LooperTransport>) {
        match (
            self.0.iter_mut().find(|row| &row.action == action),
            transport,
        ) {
            (Some(row), Some(transport)) => row.transport = transport,
            (None, Some(transport)) => self.0.push(GuitarEventRoute {
                action: action.clone(),
                transport,
            }),
            (_, None) => self.0.retain(|row| &row.action != action),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_round_trips_and_an_emptied_table_stays_empty() {
        let mut events = GuitarEvents::default();
        let play = ActionId::new("loop-play-stop").unwrap();
        assert_eq!(events.transport(&play), Some(LooperTransport::PlayPause));
        let pedal = ActionId::new("my-pedal").unwrap();
        events.set(&pedal, Some(LooperTransport::Rewind));
        events.set(&play, Some(LooperTransport::Stop));
        let json = serde_json::to_value(&events).unwrap();
        assert_eq!(json[0]["transport"], "stop");
        assert_eq!(json[2]["action"], "my-pedal");
        assert_eq!(
            serde_json::from_value::<GuitarEvents>(json).unwrap(),
            events
        );
        events.set(&play, None);
        events.set(&ActionId::new("loop-record").unwrap(), None);
        events.set(&pedal, None);
        let empty = serde_json::to_value(&events).unwrap();
        assert_eq!(empty, serde_json::json!([]));
        assert!(
            serde_json::from_value::<GuitarEvents>(empty)
                .unwrap()
                .0
                .is_empty()
        );
    }

    #[test]
    fn settings_stored_before_the_table_load_its_defaults() {
        let settings: crate::settings::AppSettings =
            serde_json::from_value(serde_json::json!({"theme": "Slate"})).unwrap();
        assert_eq!(settings.looper.guitar_events, GuitarEvents::default());
        let bad =
            serde_json::json!({"guitar_events": [{"action": "Not An Id", "transport": "stop"}]});
        assert!(serde_json::from_value::<crate::settings::AppSettings>(bad).is_err());
    }
}
