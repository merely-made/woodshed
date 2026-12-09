// SPDX-License-Identifier: MPL-2.0
//! Per-machine Ringdown settings (G5): profiles, setups, evidence and policy.
//! Plain data; the session owns the file and its atomic writes.
use crate::{ActionId, Profile, ValidationError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

/// Stable slug naming a setup, same shape as an [`ActionId`]. Woodshed
/// catalog items link to a setup by this id (G6).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SetupId(String);
impl SetupId {
    /// # Errors
    /// Refuses an id that is not a 1–48 character slug.
    pub fn new(id: impl Into<String>) -> Result<Self, String> {
        let id = id.into();
        ActionId::new(id.as_str())
            .map(|_| Self(id))
            .map_err(|error| error.replacen("Action", "Setup", 1))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl TryFrom<String> for SetupId {
    type Error = String;
    fn try_from(id: String) -> Result<Self, String> {
        Self::new(id)
    }
}
impl From<SetupId> for String {
    fn from(id: SetupId) -> String {
        id.0
    }
}
impl fmt::Display for SetupId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    pub id: SetupId,
    pub name: String,
    #[serde(default)]
    pub tone_slot: Option<u8>,
    #[serde(default)]
    pub bpm: Option<f32>,
    /// Beats per bar and beat unit.
    #[serde(default)]
    pub meter: Option<(u8, u8)>,
    /// A reminder; nothing selects it remotely.
    #[serde(default)]
    pub pattern: Option<String>,
    #[serde(default)]
    pub note: String,
}
impl Setup {
    /// # Errors
    /// Names the first field outside its range.
    pub fn validate(&self) -> Result<(), String> {
        if self.tone_slot.is_some_and(|slot| slot > 8) {
            return Err("Tone slot must be 0–8".into());
        }
        if self
            .bpm
            .is_some_and(|bpm| !(bpm.is_finite() && (20.0..=400.0).contains(&bpm)))
        {
            return Err("Tempo must be 20–400 BPM".into());
        }
        if self
            .meter
            .is_some_and(|(beats, unit)| beats == 0 || !matches!(unit, 1 | 2 | 4 | 8 | 16))
        {
            return Err("Meter needs at least one beat and a unit of 1, 2, 4, 8 or 16".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Evidence {
    #[default]
    Untested,
    Confirmed {
        on: String,
    },
    NotWorking {
        on: String,
    },
}

/// Guitar identity and firmware pair when known, else [`FirmwareKey::UNKNOWN`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FirmwareKey(pub String);
impl FirmwareKey {
    pub const UNKNOWN: &'static str = "unknown";
    pub fn unknown() -> Self {
        Self(Self::UNKNOWN.into())
    }
}

/// What the player has seen each action do, per guitar and firmware.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Capabilities(pub BTreeMap<FirmwareKey, BTreeMap<ActionId, Evidence>>);
impl Capabilities {
    pub fn evidence(&self, key: &FirmwareKey, action: &ActionId) -> Evidence {
        self.0
            .get(key)
            .and_then(|actions| actions.get(action))
            .cloned()
            .unwrap_or_default()
    }
    /// Record evidence; `Untested` clears the entry.
    pub fn mark(&mut self, key: FirmwareKey, action: ActionId, evidence: Evidence) {
        if evidence == Evidence::Untested {
            if let Some(actions) = self.0.get_mut(&key) {
                actions.remove(&action);
                if actions.is_empty() {
                    self.0.remove(&key);
                }
            }
        } else {
            self.0.entry(key).or_default().insert(action, evidence);
        }
    }
}

/// G4: whether the pedal link and the app link may be held together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "kebab-case", deny_unknown_fields)]
pub enum LinkPolicy {
    #[default]
    HoldBoth,
    OneAtATime {
        auto_switch_by_screen: bool,
    },
}

/// BLE pairing mode, always explicit; never downgraded silently.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pairing {
    #[default]
    Encrypted,
    Compatibility,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Intro {
    #[default]
    FirstBar,
    CountIn,
    Silent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GuitarExport {
    pub intro: Intro,
    pub body_bars: u8,
}
impl Default for GuitarExport {
    fn default() -> Self {
        Self {
            intro: Intro::FirstBar,
            body_bars: 4,
        }
    }
}

/// A file Ringdown wrote to the guitar's disk (G7). Anything else is locked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WrittenFile {
    pub name: String,
    /// Lowercase hex SHA-256 of the bytes read back after writing.
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub version: u32,
    pub profiles: Vec<Profile>,
    pub active_profile: usize,
    pub setups: Vec<Setup>,
    pub capabilities: Capabilities,
    pub link_policy: LinkPolicy,
    pub pairing: Pairing,
    pub live_apply_tone_edits: bool,
    pub usb_volume_override: Option<PathBuf>,
    pub guitar_export: GuitarExport,
    pub written_files: Vec<WrittenFile>,
    /// The app-link actions were added to the profiles once. Later installs
    /// add nothing, so an app action the player removed stays removed.
    pub app_actions_seeded: bool,
    /// Personas whose pedal bindings Woodshed stored before Ringdown owned
    /// them and that were imported here, each as its own profile.
    pub legacy_imports: Vec<String>,
}
impl Settings {
    /// 2 adds `app_actions_seeded` and `legacy_imports`; a version 1 file is
    /// read and upgraded.
    pub const VERSION: u32 = 2;
    /// Bring an older file's data to [`Self::VERSION`]. A version 1 file
    /// whose profiles already hold app-link actions was seeded by an
    /// earlier build. Any other version is left for [`Self::validate`].
    pub fn upgrade(&mut self) {
        if self.version == 1 {
            let app: Vec<ActionId> = Profile::app_link_actions()
                .into_iter()
                .map(|action| action.id)
                .collect();
            self.app_actions_seeded = self
                .profiles
                .iter()
                .any(|profile| profile.actions.iter().any(|a| app.contains(&a.id)));
            self.version = Self::VERSION;
        }
    }
    pub fn active(&self) -> Option<&Profile> {
        self.profiles.get(self.active_profile)
    }
    pub fn active_mut(&mut self) -> Option<&mut Profile> {
        self.profiles.get_mut(self.active_profile)
    }
    /// # Errors
    /// The first problem found, naming its action or setup where it has one.
    pub fn validate(&self) -> Result<(), ValidationError> {
        let plain = |message: String| ValidationError {
            action: None,
            message,
        };
        if self.version != Self::VERSION {
            return Err(plain(format!(
                "Settings version {} is not {}",
                self.version,
                Self::VERSION
            )));
        }
        if self.active_profile >= self.profiles.len() {
            return Err(plain("Active profile does not exist".into()));
        }
        for profile in &self.profiles {
            profile.validate()?;
        }
        for (index, setup) in self.setups.iter().enumerate() {
            setup
                .validate()
                .map_err(|message| plain(format!("Setup {}: {message}", setup.id)))?;
            if self.setups[..index]
                .iter()
                .any(|other| other.id == setup.id)
            {
                return Err(plain(format!("Setup {}: duplicate id", setup.id)));
            }
        }
        if self.guitar_export.body_bars == 0 {
            return Err(plain("Guitar export needs at least one body bar".into()));
        }
        Ok(())
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            version: Self::VERSION,
            profiles: vec![Profile::seed()],
            active_profile: 0,
            setups: Vec::new(),
            capabilities: Capabilities::default(),
            link_policy: LinkPolicy::HoldBoth,
            pairing: Pairing::Encrypted,
            live_apply_tone_edits: false,
            usb_volume_override: None,
            guitar_export: GuitarExport::default(),
            written_files: Vec::new(),
            app_actions_seeded: false,
            legacy_imports: Vec::new(),
        }
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
