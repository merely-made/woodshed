use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use woodshedding::rehearsal::SetGraphEdgeKind;

use crate::arrangement::GraphArrangement;

pub const DEFAULT_SET_GRAPH_WIDTH: u32 = 520;
pub const DEFAULT_SET_GRAPH_HEIGHT: u32 = 260;
pub const MIN_SET_GRAPH_WIDTH: u32 = 360;
pub const MIN_SET_GRAPH_HEIGHT: u32 = 240;
pub const MAX_SET_GRAPH_WIDTH: u32 = 960;
pub const MAX_SET_GRAPH_HEIGHT: u32 = 720;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingsPage {
    #[default]
    General,
    Appearance,
    Instrument,
    Tuning,
    Stage,
    Fretboard,
    Metronome,
    Tuner,
    Rehearsal,
    Looper,
    AudioMidi,
    Accessibility,
    Suggestions,
}

impl SettingsPage {
    pub const ALL: [(SettingsPage, &'static str); 13] = [
        (Self::General, "General"),
        (Self::Appearance, "Appearance"),
        (Self::Instrument, "Instrument"),
        (Self::Tuning, "Tuning"),
        (Self::Stage, "Stage"),
        (Self::Suggestions, "Suggestions"),
        (Self::Fretboard, "Fretboard"),
        (Self::Metronome, "Metronome"),
        (Self::Tuner, "Tuner"),
        (Self::Rehearsal, "Rehearsal"),
        (Self::Looper, "Looper"),
        (Self::AudioMidi, "Audio and MIDI"),
        (Self::Accessibility, "Accessibility"),
    ];
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceSettings {
    pub theme: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme_choice: Option<tabard::theme::choice::ThemeChoice>,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: "Walnut".into(),
            theme_choice: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstrumentSettings {}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TuningSettings {
    pub tuning_idx: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelatedGraphScope {
    Mere,
    #[default]
    Selection,
}

impl RelatedGraphScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Mere => "Whole mere",
            Self::Selection => "Selection",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Mere => Self::Selection,
            Self::Selection => Self::Mere,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelatedReading {
    #[default]
    NoteClock,
    Graph,
}

impl RelatedReading {
    pub fn label(self) -> &'static str {
        match self {
            Self::NoteClock => "Note clock",
            Self::Graph => "Graph",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::NoteClock => Self::Graph,
            Self::Graph => Self::NoteClock,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RelatedSettings {
    pub use_history: bool,
    pub show_neighborhood: bool,
    pub dismissed_ids: Vec<String>,
    pub reading: RelatedReading,
    pub graph_scope: RelatedGraphScope,
    pub relation_depth: u8,
    pub arrangement: GraphArrangement,
}

impl Default for RelatedSettings {
    fn default() -> Self {
        Self {
            use_history: true,
            show_neighborhood: true,
            dismissed_ids: Vec::new(),
            reading: RelatedReading::NoteClock,
            graph_scope: RelatedGraphScope::Selection,
            relation_depth: 1,
            arrangement: GraphArrangement::Radial,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StageGraphReading {
    #[default]
    Set,
    CircleOfFifths,
    Tonnetz,
    PitchMotion,
}

impl StageGraphReading {
    pub const ALL: [Self; 4] = [
        Self::Set,
        Self::CircleOfFifths,
        Self::Tonnetz,
        Self::PitchMotion,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Set => "Set",
            Self::CircleOfFifths => "Circle of fifths",
            Self::Tonnetz => "Tonnetz",
            Self::PitchMotion => "Pitch motion",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Set => Self::CircleOfFifths,
            Self::CircleOfFifths => Self::Tonnetz,
            Self::Tonnetz => Self::PitchMotion,
            Self::PitchMotion => Self::Set,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StageContextSettings {
    pub enabled: bool,
    pub node_limit: usize,
}

impl Default for StageContextSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            node_limit: 24,
        }
    }
}

impl StageContextSettings {
    pub fn node_limit(&self) -> usize {
        self.node_limit.clamp(12, 36)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StageSettings {
    pub related: RelatedSettings,
    pub set_graph_reading: StageGraphReading,
    pub context: StageContextSettings,
    pub set_arrangement: GraphArrangement,
    pub set_graph_width: u32,
    pub set_graph_height: u32,
    pub visible_set_relations: BTreeSet<SetGraphEdgeKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_set_sequence_edges: Option<bool>,
}

impl Default for StageSettings {
    fn default() -> Self {
        Self {
            related: RelatedSettings::default(),
            set_graph_reading: StageGraphReading::default(),
            context: StageContextSettings::default(),
            set_arrangement: GraphArrangement::Snake,
            set_graph_width: DEFAULT_SET_GRAPH_WIDTH,
            set_graph_height: DEFAULT_SET_GRAPH_HEIGHT,
            visible_set_relations: SetGraphEdgeKind::ALL.into_iter().collect(),
            show_set_sequence_edges: None,
        }
    }
}

impl StageSettings {
    pub fn set_graph_size(&self) -> (u32, u32) {
        (
            self.set_graph_width
                .clamp(MIN_SET_GRAPH_WIDTH, MAX_SET_GRAPH_WIDTH),
            self.set_graph_height
                .clamp(MIN_SET_GRAPH_HEIGHT, MAX_SET_GRAPH_HEIGHT),
        )
    }

    pub fn resize_set_graph(&mut self, width: u32, height: u32) {
        self.set_graph_width = width.clamp(MIN_SET_GRAPH_WIDTH, MAX_SET_GRAPH_WIDTH);
        self.set_graph_height = height.clamp(MIN_SET_GRAPH_HEIGHT, MAX_SET_GRAPH_HEIGHT);
    }

    pub fn reset_set_graph_size(&mut self) {
        self.set_graph_width = DEFAULT_SET_GRAPH_WIDTH;
        self.set_graph_height = DEFAULT_SET_GRAPH_HEIGHT;
    }

    pub fn adopt_legacy_relation_visibility(&mut self) {
        let Some(shown) = self.show_set_sequence_edges.take() else {
            return;
        };
        if shown {
            self.visible_set_relations.insert(SetGraphEdgeKind::Next);
        } else {
            self.visible_set_relations.remove(&SetGraphEdgeKind::Next);
        }
    }

    pub fn shows_relation(&self, kind: SetGraphEdgeKind) -> bool {
        self.visible_set_relations.contains(&kind)
    }

    pub fn toggle_relation(&mut self, kind: SetGraphEdgeKind) {
        if !self.visible_set_relations.remove(&kind) {
            self.visible_set_relations.insert(kind);
        }
    }

    pub fn visible_relations(&self) -> Vec<SetGraphEdgeKind> {
        self.visible_set_relations.iter().copied().collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FretboardSettings {
    pub board_layout: String,
    pub marker_style: String,
    #[serde(default)]
    pub neck_start: u8,
    #[serde(default)]
    pub neck_end: Option<u8>,
    #[serde(default = "default_orientation")]
    pub orientation: String,
}

fn default_orientation() -> String {
    "Horizontal".into()
}

impl Default for FretboardSettings {
    fn default() -> Self {
        Self {
            board_layout: "Two pane".into(),
            marker_style: "Sharp".into(),
            neck_start: 0,
            neck_end: None,
            orientation: default_orientation(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MetronomeSettings {
    pub bpm: f32,
}

impl Default for MetronomeSettings {
    fn default() -> Self {
        Self { bpm: 120.0 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunerSettings {}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RehearsalSettings {}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LooperSettings {
    #[serde(default)]
    pub guitar_events: GuitarEvents,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioMidiSettings {}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccessibilitySettings {
    #[serde(default)]
    pub reduce_motion: bool,
    #[serde(default)]
    pub distinguish_root: bool,
    #[serde(default = "default_text_scale")]
    pub text_scale: String,
}

fn default_text_scale() -> String {
    "Normal".into()
}

impl Default for AccessibilitySettings {
    fn default() -> Self {
        Self {
            reduce_motion: false,
            distinguish_root: false,
            text_scale: default_text_scale(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowSettings {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub maximized: bool,
}

mod guitar_events;
pub use guitar_events::{GuitarEventRoute, GuitarEvents, LooperTransport};
mod suggestions;
pub use suggestions::{
    SuggestionPlacement, SuggestionSettings, SuggestionSourceChoice, default_stale_after_days,
};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    #[serde(rename = "settings_page")]
    pub page: SettingsPage,
    #[serde(flatten)]
    pub appearance: AppearanceSettings,
    #[serde(flatten)]
    pub instrument: InstrumentSettings,
    #[serde(flatten)]
    pub tuning: TuningSettings,
    #[serde(flatten)]
    pub stage: StageSettings,
    #[serde(flatten)]
    pub fretboard: FretboardSettings,
    #[serde(flatten)]
    pub metronome: MetronomeSettings,
    #[serde(flatten)]
    pub tuner: TunerSettings,
    #[serde(flatten)]
    pub rehearsal: RehearsalSettings,
    #[serde(flatten)]
    pub looper: LooperSettings,
    #[serde(flatten)]
    pub audio_midi: AudioMidiSettings,
    #[serde(flatten)]
    pub accessibility: AccessibilitySettings,
    #[serde(flatten)]
    pub suggestions: SuggestionSettings,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appearance_keeps_legacy_names_and_round_trips_shared_choices() {
        for name in ["Walnut", "Slate", "Ember", "Light", "Dusk", "Meadow", "Parchment"] {
            let settings: AppSettings =
                serde_json::from_value(serde_json::json!({"theme": name})).unwrap();
            assert_eq!(settings.appearance.theme, name);
            assert!(settings.appearance.theme_choice.is_none());
            assert!(
                serde_json::to_value(&settings)
                    .unwrap()
                    .get("theme_choice")
                    .is_none()
            );
        }
        let mut settings = AppSettings::default();
        settings.appearance.theme_choice = Some(tabard::theme::choice::ThemeChoice::new(
            "theme:my-slate",
            Some(tabard::theme::registry::Mode::HcLight),
        ));
        let json = serde_json::to_value(&settings).unwrap();
        assert_eq!(json["theme"], "Walnut");
        assert_eq!(json["theme_choice"]["theme_mode"], "hc_light");
        assert_eq!(
            serde_json::from_value::<AppSettings>(json).unwrap(),
            settings
        );
    }

    #[test]
    fn musical_context_preferences_preserve_legacy_settings_and_bound_work() {
        let mut settings: AppSettings =
            serde_json::from_str(r#"{"set_arrangement":"Circle","set_graph_width":640}"#).unwrap();
        assert_eq!(settings.stage.set_graph_reading, StageGraphReading::Set);
        assert_eq!(settings.stage.set_arrangement, GraphArrangement::Circle);
        assert_eq!(settings.stage.set_graph_width, 640);
        settings.stage.set_graph_reading = StageGraphReading::CircleOfFifths;
        settings.stage.context.node_limit = usize::MAX;
        assert_eq!(settings.stage.context.node_limit(), 36);
        settings.stage.context.enabled = false;
        let restored: AppSettings =
            serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert_eq!(restored, settings);
        settings.stage.context.node_limit = 0;
        assert_eq!(settings.stage.context.node_limit(), 12);
    }

    #[test]
    fn settings_saved_before_the_note_clock_open_on_it_and_keep_a_chosen_graph() {
        let mut settings: AppSettings = serde_json::from_str(
            r#"{"related":{"show_neighborhood":false,"arrangement":"Circle"}}"#,
        )
        .unwrap();
        let related = &mut settings.stage.related;
        assert_eq!(related.reading, RelatedReading::NoteClock);
        assert_eq!(related.arrangement, GraphArrangement::Circle);
        assert!(!related.show_neighborhood);
        related.reading = related.reading.next();
        assert_eq!(related.reading, RelatedReading::Graph);

        let saved = settings.clone().into_local_checkpoint().unwrap();
        assert_eq!(crate::storage::partition::decode_settings(&saved).unwrap(), settings);

        let mut wire: serde_json::Value = serde_json::from_str(&saved).unwrap();
        wire["device"]["stage"]["related"]
            .as_object_mut()
            .unwrap()
            .remove("reading")
            .expect("the reading is this device's view");
        let old = crate::storage::partition::decode_settings(&wire.to_string()).unwrap();
        assert_eq!(old.stage.related.reading, RelatedReading::NoteClock);
    }

    #[test]
    fn persona_settings_do_not_serialize_window_geometry() {
        let json = serde_json::to_value(AppSettings::default()).unwrap();
        assert!(json.get("window").is_none());
    }

    #[test]
    fn stage_canvas_size_migrates_and_clamps_at_the_settings_boundary() {
        let mut settings = serde_json::from_str::<AppSettings>("{}").unwrap();
        assert_eq!(
            settings.stage.set_graph_size(),
            (DEFAULT_SET_GRAPH_WIDTH, DEFAULT_SET_GRAPH_HEIGHT)
        );

        settings.stage.resize_set_graph(1, u32::MAX);
        assert_eq!(
            settings.stage.set_graph_size(),
            (MIN_SET_GRAPH_WIDTH, MAX_SET_GRAPH_HEIGHT)
        );
        settings.stage.reset_set_graph_size();
        assert_eq!(
            settings.stage.set_graph_size(),
            (DEFAULT_SET_GRAPH_WIDTH, DEFAULT_SET_GRAPH_HEIGHT)
        );
    }
}
