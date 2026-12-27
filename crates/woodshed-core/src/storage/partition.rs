use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use woodshedding::rehearsal::{Set, SetGraphEdgeKind};

use super::records::Slot;
use super::{AppSection, PersistedSession};
use crate::Lens;
use crate::arpeggio::ArpeggioDirection;
use crate::arrangement::GraphArrangement;
use crate::catalog_explorations::{
    CatalogExploration, CatalogExplorationId, CatalogExplorationState, CatalogExplorations,
};
use crate::harmony::KeyedCatalogRef;
use crate::settings::*;

pub trait Partition: Sized {
    type Authored;
    type Device;
    fn into_parts(self) -> (Self::Authored, Self::Device);
    fn join(authored: Self::Authored, device: Self::Device) -> Self;
}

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
partition!(AudioMidiSettings => AuthoredMidi, DeviceMidi {
    authored {}
    device { #[serde(default)] hocket_keep_playing: bool }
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

partition!(PersistedSession => AuthoredSession, DeviceSession {
    authored {
        audio_pack: Option<audio_packs::PackSelection>, set: Set,
        retained_sets: crate::retained_sets::RetainedSets, working_sets: crate::working_sets::WorkingSets,
        musical_context: crate::musical_context::MusicalContext, song: crate::song::SongDoc,
        looper: crate::loop_plan::LooperConfig, loop_captures: crate::loop_capture::LoopCaptureManifest,
        #[serde(default, skip_serializing_if = "crate::loop_capture::TakeLinks::is_empty")]
        recorder_links: crate::loop_capture::TakeLinks,
        #[serde(default, skip_serializing_if = "crate::guitar_links::GuitarLinks::is_empty")]
        guitar_links: crate::guitar_links::GuitarLinks,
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
        relationship_reading_json: Option<String>, overview_presentation_json: Option<String>,
        #[serde(default)]
        setup_matches: crate::guitar_links::SetupMatches
    }
    split { catalog_explorations: CatalogExplorations, active_exploration: Option<CatalogExplorationState> }
});

impl AuthoredSession {
    pub fn with_device(self, mut device: DeviceSession) -> Result<PersistedSession, String> {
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
    pub fn into_local_checkpoint(mut self) -> Result<String, String> {
        self.validate_music_checkpoint()?;
        self.retain_guitar_links();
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

pub(super) fn local_session(mut value: serde_json::Value) -> Result<PersistedSession, String> {
    if let Some(authored) = value.get_mut("authored") {
        super::legacy_card_links::import(authored).map_err(|e| e.to_string())?;
    }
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

pub(super) fn halves(
    slot: Slot,
    checkpoint: &str,
) -> Result<(serde_json::Value, serde_json::Value), String> {
    let value: serde_json::Value = serde_json::from_str(checkpoint).map_err(|e| e.to_string())?;
    match slot {
        Slot::Session => local_session(value.clone()).map(drop)?,
        Slot::Settings => local_settings(value.clone())
            .map(drop)
            .map_err(|e| e.to_string())?,
    }
    let mut halves = ["authored", "device"].map(|half| value.get(half).cloned());
    match (halves[0].take(), halves[1].take()) {
        (Some(authored), Some(device)) => Ok((authored, device)),
        _ => Err("That practice is not a local checkpoint.".into()),
    }
}

pub(super) fn whole(
    slot: Slot,
    authored: serde_json::Value,
    device: Option<serde_json::Value>,
) -> Result<String, String> {
    fn half<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> Result<T, String> {
        serde_json::from_value(value).map_err(|e| e.to_string())
    }
    match slot {
        Slot::Session => {
            let device = match device {
                Some(device) => half(device)?,
                None => PersistedSession::default().into_parts().1,
            };
            half::<AuthoredSession>(authored)?
                .with_device(device)?
                .into_local_checkpoint()
        },
        Slot::Settings => {
            let device = match device {
                Some(device) => half(device)?,
                None => AppSettings::default().into_parts().1,
            };
            half::<AuthoredSettings>(authored)?
                .with_device(device)
                .into_local_checkpoint()
                .map_err(|e| e.to_string())
        },
    }
}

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
mod tests;
