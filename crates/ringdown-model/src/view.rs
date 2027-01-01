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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadView {
    pub action: ActionId,
    pub label: String,
    pub route: Route,
    pub risk: Risk,
    pub mappings: Vec<String>,
    pub last_outcome: Option<Outcome>,
    pub unavailable: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DrumFile {
    pub name: String,
    pub bytes: u64,
    pub locked: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PatternsView {
    pub kit: Option<String>,
    pub pattern_id: Option<String>,
    pub meter: Option<(u8, u8)>,
    pub bpm: Option<f32>,
    pub export: GuitarExport,
    /// Bars in the pattern itself; 0 with no kit.
    pub pattern_bars: usize,
    pub bars: Option<u32>,
    pub untested_on_guitar: bool,
    pub refusal: Option<String>,
    pub silent: Vec<String>,
    pub problem: Option<String>,
    pub volume: Option<String>,
    pub volume_override: bool,
    pub replace: Option<String>,
    pub notice: Option<String>,
    pub eject: bool,
}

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
    pub tone_slots: Vec<ToneSlotView>,
    pub effect_catalog: EffectCatalog,
    pub tone_notice: Option<String>,
    pub live_apply: bool,
    pub guitar_status: Option<String>,
    pub link_notice: Option<String>,
    pub drum_files: Vec<DrumFile>,
    pub host_events: Vec<ActionId>,
    pub actions: Vec<ActionDef>,
    pub learning: Option<Learning>,
    pub input_notice: Option<String>,
    pub input_connected: bool,
    pub diagnostics: DiagnosticsView,
    pub link_policy: LinkPolicy,
    pub pairing: Pairing,
    pub firmware: FirmwareKey,
    pub evidence: Vec<(ActionId, Evidence)>,
    pub current_setup: Option<SetupId>,
    pub script_channel: bool,
    pub settings_problem: Option<String>,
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
