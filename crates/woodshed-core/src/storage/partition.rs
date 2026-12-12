//! Portable music records and the separately typed, per-device part of a checkpoint.
//! A local checkpoint replaces one sealed slot atomically. Only its authored value
//! is eligible for a music-domain publication.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use woodshedding::rehearsal::{Set, SetGraphEdgeKind};

use super::{AppSection, PersistedSession};
use crate::Lens;
use crate::arpeggio::ArpeggioDirection;
use crate::arrangement::GraphArrangement;
use crate::catalog_explorations::{
    CatalogExploration, CatalogExplorationId, CatalogExplorationState, CatalogExplorations,
};
use crate::harmony::KeyedCatalogRef;
use crate::settings::*;

/// Two owners of the fields of a single live product model.
pub trait Partition: Sized {
    type Authored;
    type Device;
    fn into_parts(self) -> (Self::Authored, Self::Device);
    fn join(authored: Self::Authored, device: Self::Device) -> Self;
}

// The exhaustive destructure forces each new field to acquire an owner. The wire
// types never contain a second, default-filled copy of the live product model.
macro_rules! partition {
    ($whole:ident => $auth:ident, $local:ident {
        authored { $( $(#[$am:meta])* $a:ident: $at:ty),* $(,)? }
        device { $( $(#[$dm:meta])* $d:ident: $dt:ty),* $(,)? }
        split { $( $(#[$sm:meta])* $s:ident: $st:ty),* $(,)? }
    }) => {
        #[derive(Clone, Debug, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $auth {
            $( $(#[$am])* pub $a: $at,)*
            $( $(#[$sm])* pub $s: <$st as Partition>::Authored,)*
        }
        #[derive(Clone, Debug, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $local {
            $( $(#[$dm])* pub $d: $dt,)*
            $( $(#[$sm])* pub $s: <$st as Partition>::Device,)*
        }
        impl Partition for $whole {
            type Authored = $auth;
            type Device = $local;
            fn into_parts(self) -> ($auth, $local) {
                let Self { $($a,)* $($d,)* $($s,)* } = self;
                $(let $s = $s.into_parts();)*
                ($auth { $($a,)* $($s: $s.0,)* }, $local { $($d,)* $($s: $s.1,)* })
            }
            // A section with no authored field leaves `authored` unread.
            #[allow(unused_variables)]
            fn join(authored: $auth, device: $local) -> Self {
                let $local { $($d,)* $($s: _,)* } = device;
                Self {
                    $($a: authored.$a,)*
                    $($d,)*
                    $($s: <$st>::join(authored.$s, device.$s),)*
                }
            }
        }
    };
}

impl<T: Partition + Default> Partition for Option<T> {
    type Authored = Option<T::Authored>;
    type Device = Option<T::Device>;
    fn into_parts(self) -> (Self::Authored, Self::Device) {
        self.map(Partition::into_parts).unzip()
    }
    fn join(authored: Self::Authored, device: Self::Device) -> Self {
        authored.map(|a| T::join(a, device.unwrap_or_else(|| T::default().into_parts().1)))
    }
}

partition!(RelatedSettings => AuthoredRelated, DeviceRelated {
    authored { use_history: bool, dismissed_ids: Vec<String>, relation_depth: u8 }
    device {
        show_neighborhood: bool, graph_scope: RelatedGraphScope, arrangement: GraphArrangement,
        #[serde(default)]
        reading: RelatedReading
    }
    split {}
});
partition!(StageSettings => AuthoredStage, DeviceStage {
    authored {}
    device {
        set_graph_reading: StageGraphReading, context: StageContextSettings,
        set_arrangement: GraphArrangement, set_graph_width: u32, set_graph_height: u32,
        visible_set_relations: BTreeSet<SetGraphEdgeKind>, show_set_sequence_edges: Option<bool>
    }
    split { related: RelatedSettings }
});
partition!(FretboardSettings => AuthoredFretboard, DeviceFretboard {
    authored { marker_style: String, neck_start: u8, neck_end: Option<u8> }
    device { board_layout: String, orientation: String }
    split {}
});
partition!(SuggestionSettings => AuthoredSuggestions, DeviceSuggestions {
    authored {
        suggestions_enabled: bool, suggestion_source: SuggestionSourceChoice,
        suggestion_menu_size: usize, suggestion_compose: bool, suggestion_context_subjects: usize,
        #[serde(default = "crate::settings::default_stale_after_days")]
        suggestion_stale_after_days: usize, suggestion_max_tokens: usize, suggestion_keep_replay: bool
    }
    device {
        suggestion_model_dir: Option<std::path::PathBuf>, suggestion_model_placement: SuggestionPlacement,
        #[serde(default)]
        suggestion_allow_integrated_gpu: bool
    }
    split {}
});
impl Default for AuthoredSuggestions {
    fn default() -> Self {
        SuggestionSettings::default().into_parts().0
    }
}
impl Default for DeviceSuggestions {
    fn default() -> Self {
        SuggestionSettings::default().into_parts().1
    }
}
partition!(AppSettings => AuthoredSettings, DeviceSettings {
    authored {
        appearance: AppearanceSettings, instrument: InstrumentSettings, tuning: TuningSettings,
        metronome: MetronomeSettings, tuner: TunerSettings, rehearsal: RehearsalSettings,
        looper: LooperSettings, accessibility: AccessibilitySettings
    }
    device { page: SettingsPage }
    split { stage: StageSettings, fretboard: FretboardSettings, audio_midi: AudioMidiSettings, #[serde(default)] suggestions: SuggestionSettings }
});
// A pedal mapping follows the person. MIDI ports, connections and audio devices
// are currently runtime state; this exhaustive split prevents future port choices
// from inheriting the mapping's ownership merely by sharing its settings section.
// Pedal bindings moved to Ringdown's per-machine settings (GUI plan R3);
// MIDI ports and connections are runtime state. A future durable MIDI choice
// still has to pick its owner here.
partition!(AudioMidiSettings => AuthoredMidi, DeviceMidi {
    authored {}
    device {}
    split {}
});
partition!(CatalogExplorationState => AuthoredExplorationState, DeviceExplorationState {
    authored {
        tuning: TuningSettings, search_query: String, context_focus: Option<KeyedCatalogRef>,
        arpeggio_direction: ArpeggioDirection, arpeggio_inversion: u8, exercise_starting_fret: u8
    }
    device {
        lens: Lens, root_idx: usize, scale_idx: usize, chord_idx: usize, arpeggio_idx: usize,
        arpeggio_position_idx: usize, progression_idx: Option<usize>, progression_expanded: usize,
        exercise_idx: usize
    }
    split { fretboard: FretboardSettings, stage_settings: StageSettings }
});

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthoredExploration {
    pub id: CatalogExplorationId,
    pub name: String,
    pub state: AuthoredExplorationState,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthoredExplorations {
    pub active_id: CatalogExplorationId,
    pub active_name: String,
    pub inactive: Vec<AuthoredExploration>,
    pub next_id: u64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceExplorations {
    pub active_id: CatalogExplorationId,
    pub inactive: BTreeMap<CatalogExplorationId, DeviceExplorationState>,
}

impl AuthoredExplorations {
    fn validate_ids(&self) -> Result<(), String> {
        let mut known = BTreeSet::from([self.active_id]);
        if self.active_id.0 == 0
            || self
                .inactive
                .iter()
                .any(|entry| entry.id.0 == 0 || !known.insert(entry.id))
        {
            return Err("Catalog explorations have a missing or duplicate identity.".into());
        }
        Ok(())
    }
}

impl Partition for CatalogExplorations {
    type Authored = AuthoredExplorations;
    type Device = DeviceExplorations;
    fn into_parts(self) -> (Self::Authored, Self::Device) {
        let Self {
            active_id,
            active_name,
            inactive,
            next_id,
        } = self;
        let mut device = BTreeMap::new();
        let inactive = inactive
            .into_iter()
            .map(|entry| {
                let (state, view) = entry.state.into_parts();
                device.insert(entry.id, view);
                AuthoredExploration {
                    id: entry.id,
                    name: entry.name,
                    state,
                }
            })
            .collect();
        (
            AuthoredExplorations {
                active_id,
                active_name,
                inactive,
                next_id,
            },
            DeviceExplorations {
                active_id,
                inactive: device,
            },
        )
    }
    fn join(authored: Self::Authored, mut device: Self::Device) -> Self {
        let AuthoredExplorations {
            active_id,
            active_name,
            inactive,
            next_id,
        } = authored;
        let inactive = inactive
            .into_iter()
            .map(|entry| {
                let view = device
                    .inactive
                    .remove(&entry.id)
                    .unwrap_or_else(|| CatalogExplorationState::default().into_parts().1);
                CatalogExploration {
                    id: entry.id,
                    name: entry.name,
                    state: CatalogExplorationState::join(entry.state, view),
                }
            })
            .collect();
        Self {
            active_id,
            active_name,
            inactive,
            next_id,
        }
    }
}

// Authored relation assertions travel with the music. The open reading's
// compiled evidence and return context are retained with this device's views.
partition!(PersistedSession => AuthoredSession, DeviceSession {
    authored {
        audio_pack: Option<audio_packs::PackSelection>, set: Set,
        retained_sets: crate::retained_sets::RetainedSets, working_sets: crate::working_sets::WorkingSets,
        musical_context: crate::musical_context::MusicalContext, song: crate::song::SongDoc,
        looper: crate::loop_plan::LooperConfig, loop_captures: crate::loop_capture::LoopCaptureManifest,
        #[serde(default, skip_serializing_if = "crate::loop_capture::TakeLinks::is_empty")]
        recorder_links: crate::loop_capture::TakeLinks,
        practice_history: crate::history::PracticeHistory,
        #[serde(default, skip_serializing_if = "crate::suggestions::SuggestionLedger::is_empty")]
        suggestions: crate::suggestions::SuggestionLedger,
        personal_relations: Option<crate::personal_relations::PersistedPersonalRelationJournal>,
        arpeggio_direction: ArpeggioDirection, arpeggio_inversion: u8, exercise_starting_fret: u8
    }
    device {
        section: AppSection, lens: Lens, root_idx: usize, scale_idx: usize,
        chord_idx: usize, arpeggio_idx: usize, arpeggio_position_idx: usize,
        progression_idx: Option<usize>, progression_expanded: usize, exercise_idx: usize,
        workspace_json: Option<String>, scope_navigation_json: Option<String>,
        relationship_reading_json: Option<String>, overview_presentation_json: Option<String>
    }
    split { catalog_explorations: CatalogExplorations, active_exploration: Option<CatalogExplorationState> }
});

impl AuthoredSession {
    /// Reconstitute an admitted music record using this device's presentation.
    pub fn with_device(self, mut device: DeviceSession) -> Result<PersistedSession, String> {
        // A received bank can have a different active exploration. Keep each
        // device's cursor with the exploration in which it was actually used.
        self.catalog_explorations.validate_ids()?;
        let local_id = device.catalog_explorations.active_id;
        let received_id = self.catalog_explorations.active_id;
        if local_id != received_id {
            if let Some(local) = device.active_exploration.take() {
                device.catalog_explorations.inactive.insert(local_id, local);
            }
            device.active_exploration = device.catalog_explorations.inactive.remove(&received_id);
        }
        let session = PersistedSession::join(self, device);
        session.validate_music_candidate(&[])?;
        Ok(session)
    }
}

impl AuthoredSettings {
    pub fn with_device(self, device: DeviceSettings) -> AppSettings {
        AppSettings::join(self, device)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalCheckpoint<Kind, Authored, Device> {
    woodshed_checkpoint: Kind,
    authored: Authored,
    device: Device,
}

#[derive(Serialize, Deserialize)]
enum SessionFormat {
    #[serde(rename = "session/1")]
    V1,
}

#[derive(Serialize, Deserialize)]
enum SettingsFormat {
    #[serde(rename = "settings/1")]
    V1,
}

impl PersistedSession {
    /// Prepare the next local sealed slot after checking the entire music candidate.
    pub fn into_local_checkpoint(self) -> Result<String, String> {
        self.validate_music_checkpoint()?;
        let (authored, device) = self.into_parts();
        authored.catalog_explorations.validate_ids()?;
        serde_json::to_string(&LocalCheckpoint {
            woodshed_checkpoint: SessionFormat::V1,
            authored,
            device,
        })
        .map_err(|e| e.to_string())
    }
}

impl AppSettings {
    pub fn into_local_checkpoint(self) -> Result<String, serde_json::Error> {
        let (authored, device) = self.into_parts();
        serde_json::to_string(&LocalCheckpoint {
            woodshed_checkpoint: SettingsFormat::V1,
            authored,
            device,
        })
    }
}

pub(super) fn local_session(value: serde_json::Value) -> Result<PersistedSession, String> {
    let LocalCheckpoint {
        authored, device, ..
    } = serde_json::from_value::<LocalCheckpoint<SessionFormat, AuthoredSession, DeviceSession>>(
        value,
    )
    .map_err(|e| e.to_string())?;
    let bank = &authored.catalog_explorations;
    bank.validate_ids()?;
    let local = &device.catalog_explorations;
    if bank.active_id != local.active_id
        || bank.inactive.len() != local.inactive.len()
        || bank
            .inactive
            .iter()
            .any(|entry| !local.inactive.contains_key(&entry.id))
        || authored.active_exploration.is_some() != device.active_exploration.is_some()
    {
        return Err("Local catalog presentation does not belong to this checkpoint.".into());
    }
    let session = PersistedSession::join(authored, device);
    session.validate_music_checkpoint()?;
    Ok(session)
}

pub fn decode_settings(contents: &str) -> Result<AppSettings, serde_json::Error> {
    let value: serde_json::Value = serde_json::from_str(contents)?;
    if value.get("woodshed_checkpoint").is_none() {
        return serde_json::from_value(value);
    }
    local_settings(value)
}

fn local_settings(mut value: serde_json::Value) -> Result<AppSettings, serde_json::Error> {
    super::legacy_pedal::take(&mut value);
    let LocalCheckpoint {
        authored, device, ..
    } = serde_json::from_value::<LocalCheckpoint<SettingsFormat, AuthoredSettings, DeviceSettings>>(
        value,
    )?;
    Ok(authored.with_device(device))
}

/// Preserve the store's existing flat read API. Old flat slots remain untouched
/// until an ordinary local save. Parsing the tag prevents an unrecognized
/// checkpoint from being silently admitted as an empty, default-filled session.
pub(super) fn unfold_local(slot: &str, contents: String) -> Result<String, String> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&contents) else {
        return Ok(contents);
    };
    if value.get("woodshed_checkpoint").is_none() {
        return Ok(contents);
    }
    match slot {
        super::SESSION_SLOT => {
            serde_json::to_string(&local_session(value)?).map_err(|e| e.to_string())
        },
        super::SETTINGS_SLOT => {
            let mut value = value;
            let old = super::legacy_pedal::take(&mut value);
            let settings = local_settings(value).map_err(|e| e.to_string())?;
            let mut flat = serde_json::to_value(&settings).map_err(|e| e.to_string())?;
            super::legacy_pedal::restore(&mut flat, old);
            serde_json::to_string(&flat).map_err(|e| e.to_string())
        },
        _ => Err(format!("Wrong Woodshed checkpoint kind in {slot}.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{SessionStore, decode_session};
    use muniment::Backend;
    use serde_json::{Value, json};

    fn find_key(value: &Value, key: &str) -> bool {
        match value {
            Value::Array(items) => items.iter().any(|value| find_key(value, key)),
            Value::Object(fields) => {
                fields.contains_key(key) || fields.values().any(|value| find_key(value, key))
            },
            _ => false,
        }
    }

    #[test]
    fn catalog_cursors_and_workspace_do_not_travel_even_inside_saved_explorations() {
        let mut session = PersistedSession {
            workspace_json: Some("local workspace".into()),
            scope_navigation_json: Some("local routes".into()),
            relationship_reading_json: Some("local cached reading".into()),
            overview_presentation_json: Some("local overview".into()),
            root_idx: 4,
            ..Default::default()
        };
        let mut old = CatalogExplorationState {
            root_idx: 3,
            ..Default::default()
        };
        old.stage_settings.set_graph_width = 773;
        let current = CatalogExplorationState {
            root_idx: 7,
            search_query: "alternating bass".into(),
            ..Default::default()
        };
        session
            .catalog_explorations
            .create(&mut old, "Bass", current);
        session.active_exploration = Some(old);
        let expected = serde_json::to_value(&session).unwrap();
        let encoded = session.into_local_checkpoint().unwrap();
        let wire: Value = serde_json::from_str(&encoded).unwrap();
        for key in [
            "workspace_json",
            "scope_navigation_json",
            "relationship_reading_json",
            "overview_presentation_json",
            "root_idx",
            "set_graph_width",
            "board_layout",
        ] {
            assert!(
                !find_key(&wire["authored"], key),
                "{key} leaked into the music record"
            );
            assert!(
                find_key(&wire["device"], key),
                "{key} was not retained locally"
            );
        }
        let stored = decode_session(&encoded).unwrap().session;
        assert_eq!(serde_json::to_value(stored).unwrap(), expected);
        let music: AuthoredSession = serde_json::from_value(wire["authored"].clone()).unwrap();
        let fresh_device = PersistedSession::default().into_parts().1;
        let received = music.with_device(fresh_device).unwrap();
        let active = received.active_exploration.unwrap();
        assert_eq!(active.search_query, "alternating bass");
        assert_eq!(active.root_idx, CatalogExplorationState::default().root_idx);
        assert_eq!(received.workspace_json, None);
        assert_eq!(
            received.catalog_explorations.inactive[0]
                .state
                .stage_settings
                .set_graph_width,
            DEFAULT_SET_GRAPH_WIDTH
        );
    }

    #[test]
    fn a_changed_active_exploration_uses_the_receiving_devices_own_cursor() {
        let mut session = PersistedSession::default();
        let first = session.catalog_explorations.active_id;
        let mut current = CatalogExplorationState {
            chord_idx: 12,
            ..Default::default()
        };
        let second = session.catalog_explorations.create(
            &mut current,
            "Other chords",
            CatalogExplorationState {
                chord_idx: 37,
                ..Default::default()
            },
        );
        session.active_exploration = Some(current.clone());
        let device = session.clone().into_parts().1;
        assert!(session.catalog_explorations.activate(first, &mut current));
        current.chord_idx = 99;
        session.active_exploration = Some(current);
        let received = session.into_parts().0.with_device(device).unwrap();
        assert_eq!(received.active_exploration.unwrap().chord_idx, 12);
        assert_eq!(received.catalog_explorations.inactive[0].id, second);
        assert_eq!(
            received.catalog_explorations.inactive[0].state.chord_idx,
            37
        );
    }

    #[test]
    fn local_settings_and_portable_preferences_recombine_through_the_store() {
        let mut settings = AppSettings::default();
        settings.appearance.theme = "Ember".into();
        settings.tuning.tuning_idx = 3;
        settings.accessibility.reduce_motion = true;
        settings.page = SettingsPage::AudioMidi;
        settings.stage.set_graph_width = 815;
        let wire: Value =
            serde_json::from_str(&settings.clone().into_local_checkpoint().unwrap()).unwrap();
        for key in ["theme", "tuning_idx", "reduce_motion"] {
            assert!(find_key(&wire["authored"], key));
            assert!(!find_key(&wire["device"], key));
        }
        for key in ["page", "board_layout", "orientation", "set_graph_width"] {
            assert!(find_key(&wire["device"], key));
            assert!(!find_key(&wire["authored"], key));
        }
        let backing = muniment::MemoryBackend::default();
        let store = SessionStore::new(crate::sealed_backend::SealedBackend::new(
            backing.clone(),
            [7; 32],
        ));
        store.try_save_settings(&wire.to_string()).unwrap();
        assert_eq!(
            decode_settings(&store.load_settings().unwrap()).unwrap(),
            settings
        );
        assert_eq!(decode_settings(&wire.to_string()).unwrap(), settings);
        let slot = super::super::SETTINGS_SLOT;
        let ciphertext = pollster::block_on(backing.get(slot)).unwrap().unwrap();
        assert!(serde_json::from_slice::<Value>(&ciphertext).is_err());
        let saved = pollster::block_on(store.backend().get(slot))
            .unwrap()
            .unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&saved).unwrap(), wire);
        let mut spoof = wire;
        spoof["authored"]["device_port"] = json!("local port");
        assert!(decode_settings(&spoof.to_string()).is_err());
        pollster::block_on(store.backend().put(slot, spoof.to_string().as_bytes())).unwrap();
        assert!(store.load_settings().is_none());
        assert!(store.write_refusal().is_some());
    }

    #[test]
    fn unknown_versions_and_wrong_slot_refuse_instead_of_defaulting() {
        let settings = AppSettings::default().into_local_checkpoint().unwrap();
        assert!(decode_session(&settings).is_err());
        assert!(
            decode_settings(r#"{"woodshed_checkpoint":"settings/2","authored":{},"device":{}}"#)
                .is_err()
        );
        let old = r#"{"tab":"Practice","bpm":104}"#;
        let legacy = decode_session(old).unwrap();
        assert_eq!(legacy.session.section, AppSection::Stage);
        assert_eq!(legacy.legacy_settings.unwrap().metronome.bpm, 104.0);
    }
}
