// SPDX-License-Identifier: MPL-2.0
//! Plain projections the screens read. The session fills them; views never
//! reach past them to a device. Neutral mirrors only: no private protocol type.
use crate::{
    ActionDef, ActionId, DiagnosticsView, Evidence, FirmwareKey, GuitarExport, Learning,
    LinkPolicy, MidiPorts, Outcome, Pairing, Report, Risk, Route, Setup, SetupId,
};
use crate::{EffectCatalog, ToneSlotView};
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

/// A pattern file on the guitar's disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrumFile {
    pub name: String,
    pub bytes: u64,
    /// True unless name and hash match a file Ringdown wrote (G7).
    pub locked: bool,
}

/// The Patterns screen's projection: the selected pattern, the export shape
/// and the USB write state. The kit selection itself is the session's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PatternsView {
    /// "Kit · pattern" when a kit is loaded.
    pub kit: Option<String>,
    pub pattern_id: Option<String>,
    pub meter: Option<(u8, u8)>,
    pub bpm: Option<f32>,
    pub export: GuitarExport,
    /// Bars in the file Send would write, when it can be built.
    pub bars: Option<u32>,
    /// Any shape but the observed five-bar 4/4 one.
    pub untested_on_guitar: bool,
    /// Why the file cannot be built.
    pub problem: Option<String>,
    /// The mounted volume, when found.
    pub volume: Option<String>,
    /// The volume is a chosen folder rather than found by label.
    pub volume_override: bool,
    /// A file waiting on the replace question.
    pub replace: Option<String>,
    pub notice: Option<String>,
    /// A file was written to the mounted volume: the screen asks the player
    /// to eject it before unplugging.
    pub eject: bool,
}

/// Everything the surface reads, in one struct. Later phases add to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub routes: Vec<RouteState>,
    pub armed: bool,
    pub battery: Option<u8>,
    pub profile_names: Vec<String>,
    pub active_profile: usize,
    pub pads: Vec<PadView>,
    pub last_report: Option<Report>,
    pub notice: Option<String>,
    pub setups: Vec<Setup>,
    pub app_link_present: bool,
    /// The nine slots as Ringdown knows them; empty without an app link.
    pub tone_slots: Vec<ToneSlotView>,
    pub effect_catalog: EffectCatalog,
    /// Snapshot, restore, import and apply results, in words.
    pub tone_notice: Option<String>,
    /// Knob, gain and sustain edits are written as they are made.
    pub live_apply: bool,
    /// What the guitar said about itself over the app link, when read.
    pub guitar_status: Option<String>,
    /// A link-policy suggestion for Connection (the pedal dropped soon after
    /// the app link connected). Never acted on by itself.
    pub link_notice: Option<String>,
    pub drum_files: Vec<DrumFile>,
    /// Presses of [`crate::MappingTarget::Host`] mappings, for the host to route.
    pub host_events: Vec<ActionId>,
    /// The active profile's whole action list, hidden ones included, for the
    /// Inputs screen.
    pub actions: Vec<ActionDef>,
    pub learning: Option<Learning>,
    /// Arming, learning and input status, in the words the old panel used.
    pub input_notice: Option<String>,
    /// True when a MIDI input is open, so controller learning can start.
    pub input_connected: bool,
    pub diagnostics: DiagnosticsView,
    pub link_policy: LinkPolicy,
    pub pairing: Pairing,
    /// The guitar the evidence below belongs to.
    pub firmware: FirmwareKey,
    /// Evidence for the active profile's actions on `firmware`, in list order.
    pub evidence: Vec<(ActionId, Evidence)>,
    /// The setup last loaded, if any.
    pub current_setup: Option<SetupId>,
    /// Whether the opt-in stdio script channel is running.
    pub script_channel: bool,
    /// A settings file that could not be read or written. While a read
    /// problem stands, nothing is written over the file.
    pub settings_problem: Option<String>,
    /// MIDI port pickers for Connection. The host fills this when it has no
    /// other place for them (the Ringdown app); the session leaves it `None`.
    pub ports: Option<MidiPorts>,
    pub patterns: PatternsView,
}
impl Default for Snapshot {
    fn default() -> Self {
        Self {
            routes: [Route::Pedal, Route::App, Route::Usb]
                .into_iter()
                .map(RouteState::off)
                .collect(),
            armed: false,
            battery: None,
            profile_names: Vec::new(),
            active_profile: 0,
            pads: Vec::new(),
            last_report: None,
            notice: None,
            setups: Vec::new(),
            app_link_present: false,
            tone_slots: Vec::new(),
            effect_catalog: EffectCatalog::default(),
            tone_notice: None,
            live_apply: false,
            guitar_status: None,
            link_notice: None,
            drum_files: Vec::new(),
            host_events: Vec::new(),
            actions: Vec::new(),
            learning: None,
            input_notice: None,
            input_connected: false,
            diagnostics: DiagnosticsView::default(),
            link_policy: LinkPolicy::default(),
            pairing: Pairing::default(),
            firmware: FirmwareKey::unknown(),
            evidence: Vec::new(),
            current_setup: None,
            script_channel: false,
            settings_problem: None,
            ports: None,
            patterns: PatternsView::default(),
        }
    }
}
impl Snapshot {
    pub fn route(&self, route: Route) -> RouteState {
        self.routes
            .iter()
            .find(|state| state.route == route)
            .cloned()
            .unwrap_or_else(|| RouteState::off(route))
    }
}
