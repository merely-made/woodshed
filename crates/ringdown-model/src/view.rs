// SPDX-License-Identifier: MPL-2.0
//! Plain projections the screens read. The session fills them; views never
//! reach past them to a device. Neutral mirrors only: no private protocol type.
use crate::{ActionId, Outcome, Report, Risk, Route, SetupId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    #[default]
    Off,
    Connecting,
    Ready,
    Lost,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteState {
    pub route: Route,
    pub phase: Phase,
    /// Device, last error or status line; empty when there is nothing to say.
    pub detail: String,
}
impl RouteState {
    pub fn off(route: Route) -> Self {
        Self {
            route,
            phase: Phase::Off,
            detail: String::new(),
        }
    }
}

/// One pad on the Play screen, in profile order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadView {
    pub action: ActionId,
    pub label: String,
    pub route: Route,
    pub risk: Risk,
    /// Keyboard and controller labels, as the mapping row shows them.
    pub mappings: Vec<String>,
    pub last_outcome: Option<Outcome>,
    /// Why the pad cannot fire now; `None` when it can.
    pub unavailable: Option<String>,
}

/// What Ringdown knows of a slot. Never "read from the guitar".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToneState {
    /// Edited here, not sent.
    Local,
    /// The last acknowledged write.
    Sent,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToneSlotView {
    /// 0..=8.
    pub slot: u8,
    pub state: ToneState,
    pub tone: Option<ToneSpec>,
}

/// Neutral mirror of one effect knob in a chain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToneParam {
    pub key: String,
    pub value: f64,
}

/// Neutral mirror of one effect in a chain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToneEffect {
    pub kind: String,
    pub preset: String,
    pub bypass: bool,
    pub params: Vec<ToneParam>,
}

/// Neutral mirror of a bank: name, gain, feedback suppression, chain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToneSpec {
    pub name: String,
    pub gain_db: f32,
    pub feedback_suppression: bool,
    pub chain: Vec<ToneEffect>,
    /// `None` means never written.
    #[serde(default)]
    pub sustain_killed: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectParamInfo {
    pub key: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub unit: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectKindInfo {
    pub name: String,
    pub params: Vec<EffectParamInfo>,
}

/// The effect kinds and parameter ranges an app link reports.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EffectCatalog {
    pub kinds: Vec<EffectKindInfo>,
}

/// A pattern file on the guitar's disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrumFile {
    pub name: String,
    pub bytes: u64,
    /// True unless name and hash match a file Ringdown wrote (G7).
    pub locked: bool,
}

/// Everything the surface reads, in one struct. Later phases add to it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub routes: Vec<RouteState>,
    pub armed: bool,
    pub battery: Option<u8>,
    pub profile_names: Vec<String>,
    pub active_profile: usize,
    pub pads: Vec<PadView>,
    pub last_report: Option<Report>,
    pub notice: Option<String>,
    pub setups: Vec<(SetupId, String)>,
    pub app_link_present: bool,
    pub tone_slots: Vec<ToneSlotView>,
    pub effect_catalog: EffectCatalog,
    pub drum_files: Vec<DrumFile>,
    /// Presses of [`crate::MappingTarget::Host`] mappings, for the host to route.
    pub host_events: Vec<ActionId>,
}
