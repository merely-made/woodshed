use crate::{ActionId, Profile, ValidationError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SetupId(String);
impl SetupId {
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
    #[serde(default)]
    pub meter: Option<(u8, u8)>,
    #[serde(default)]
    pub pattern: Option<String>,
    #[serde(default)]
    pub note: String,
}
impl Setup {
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

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FirmwareKey(pub String);
impl FirmwareKey {
    pub const UNKNOWN: &'static str = "unknown";
    pub fn unknown() -> Self {
        Self(Self::UNKNOWN.into())
    }
}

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "kebab-case", deny_unknown_fields)]
pub enum LinkPolicy {
    #[default]
    HoldBoth,
    OneAtATime {
        auto_switch_by_screen: bool,
    },
}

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
    FirstBar,
    #[default]
    CountIn,
    Silent,
}

/// Repeating bar counts to offer: the phrase lengths HyVibe's spec names.
pub const GUITAR_BODY_BARS: [u8; 5] = [2, 4, 8, 12, 16];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GuitarExport {
    pub intro: Intro,
    pub body_bars: u8,
}
impl GuitarExport {
    /// The bars the guitar repeats for a pattern this long: the chosen count when
    /// the pattern fits it a whole number of times, else the shortest count the
    /// pattern does fill. `refusal` in the export judges the result.
    pub fn body_for(self, pattern_bars: usize) -> u8 {
        let pattern = pattern_bars.max(1);
        let fits = |bars: &u8| usize::from(*bars).is_multiple_of(pattern);
        if fits(&self.body_bars) {
            return self.body_bars;
        }
        let even = pattern * (1 + pattern % 2);
        let offered = GUITAR_BODY_BARS.into_iter().find(fits);
        offered.unwrap_or_else(|| u8::try_from(even).unwrap_or(u8::MAX))
    }
}
impl Default for GuitarExport {
    fn default() -> Self {
        Self {
            intro: Intro::default(),
            body_bars: 4,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WrittenFile {
    pub name: String,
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
    pub app_actions_seeded: bool,
    pub legacy_imports: Vec<String>,
}
impl Settings {
    pub const VERSION: u32 = 2;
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
