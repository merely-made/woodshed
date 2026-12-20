use serde::{Deserialize, Serialize};

use crate::pitch::PitchClass;
pub mod arrangement;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ArpeggioDirection {
    #[default]
    UpDown,
    Up,
    Down,
}

impl ArpeggioDirection {
    pub fn next(self) -> Self {
        match self {
            Self::UpDown => Self::Up,
            Self::Up => Self::Down,
            Self::Down => Self::UpDown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::UpDown => "Up/Down",
            Self::Up => "Up",
            Self::Down => "Down",
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ScalePattern {
    Thirds,
    Fourths,
}

impl ScalePattern {
    pub const ALL: [Self; 2] = [Self::Thirds, Self::Fourths];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Thirds => "Thirds",
            Self::Fourths => "Fourths",
        }
    }

    pub const fn stable_id(self) -> &'static str {
        match self {
            Self::Thirds => "scale-thirds/v1",
            Self::Fourths => "scale-fourths/v1",
        }
    }

    pub const fn slug(self) -> &'static str {
        match self {
            Self::Thirds => "thirds",
            Self::Fourths => "fourths",
        }
    }

    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug {
            "thirds" => Some(Self::Thirds),
            "fourths" => Some(Self::Fourths),
            _ => None,
        }
    }

    pub const fn degree_distance(self) -> usize {
        match self {
            Self::Thirds => 2,
            Self::Fourths => 3,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ApproachDirection {
    Below,
    Above,
}

impl ApproachDirection {
    pub const ALL: [Self; 2] = [Self::Below, Self::Above];
    pub const fn label(self) -> &'static str {
        match self {
            Self::Below => "Below",
            Self::Above => "Above",
        }
    }
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Below => "below",
            Self::Above => "above",
        }
    }
    pub const fn stable_id(self) -> &'static str {
        match self {
            Self::Below => "chord-approach-below/v1",
            Self::Above => "chord-approach-above/v1",
        }
    }
    pub const fn fret_delta(self) -> i16 {
        match self {
            Self::Below => -1,
            Self::Above => 1,
        }
    }
    pub fn partner_fret(self, target: u8, start: u8, end: u8) -> Option<u8> {
        if target < start || target > end {
            return None;
        }
        let fret = i16::from(target) + self.fret_delta();
        (fret >= i16::from(start) && fret <= i16::from(end)).then_some(fret as u8)
    }
    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug {
            "below" => Some(Self::Below),
            "above" => Some(Self::Above),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Material {
    Scale {
        name: String,
        root: PitchClass,
    },
    ScalePattern {
        name: String,
        root: PitchClass,
        pattern: ScalePattern,
    },
    Chord {
        name: String,
        root: PitchClass,
    },
    ChordApproach {
        name: String,
        root: PitchClass,
        direction: ApproachDirection,
    },
    Riff {
        name: String,
    },
    Path {
        positions: Vec<(usize, u8)>,
        root: PitchClass,
    },
}

impl Material {
    pub fn tag(&self) -> &'static str {
        match self {
            Self::Scale { .. } => "Scale",
            Self::ScalePattern { .. } => "Scale pattern",
            Self::Chord { .. } => "Chord",
            Self::ChordApproach { .. } => "Chord approach",
            Self::Riff { .. } => "Riff",
            Self::Path { .. } => "Path",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Recipe {
    Suggestion {
        id: crate::identity::SuggestionId,
        source: String,
    },
    Progression {
        name: String,
        key: PitchClass,
    },
    Exercise {
        name: String,
    },
    PracticeSet {
        name: String,
    },
    Song {
        name: String,
        bar: usize,
    },
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Clock {
    Manual,
    Metronome,
    Song,
}

#[derive(Copy, Clone, Debug, Serialize, Deserialize)]
pub struct FretWindow {
    pub start: u8,
    pub span: u8,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MarkMode {
    #[default]
    Off,
    Solo,
    Mute,
}

impl MarkMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Solo => "Solo",
            Self::Mute => "Mute",
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Setting {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<crate::passage::Position>,
    pub instrument: String,
    #[serde(default)]
    pub tuning: Option<String>,
    #[serde(default)]
    pub capo: Option<u8>,
    #[serde(default)]
    pub voicing_idx: Option<usize>,
    #[serde(default)]
    pub voicing_fingerprint: Option<String>,
    #[serde(default)]
    pub voicing_profile: Option<String>,
    #[serde(default)]
    pub fret_window: Option<FretWindow>,
    #[serde(default)]
    pub marked: Vec<(usize, u8)>,
    #[serde(default)]
    pub mark_mode: MarkMode,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub enum Touch {
    #[default]
    Block,
    Arpeggiate {
        direction: ArpeggioDirection,
        inversion: u8,
    },
    Walk,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub enum Hold {
    #[default]
    Manual,
    Bars(u8),
    Seconds(f32),
    Reps(u16),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Timing {
    #[serde(default)]
    pub bpm: Option<f32>,
    #[serde(default)]
    pub hold: Hold,
}

pub use crate::identity::CardId;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Card {
    #[serde(default)]
    pub id: CardId,
    pub label: String,
    pub material: Material,
    pub setting: Setting,
    pub touch: Touch,
    pub timing: Timing,
    pub from: Option<Recipe>,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LoopMode {
    #[default]
    Off,
    All,
    Card,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListeningPhrase {
    pub title: String,
    pub source_page_url: String,
    pub listening_url: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WavPhraseSource {
    pub title: String,
    pub source_page_url: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WavPhrase {
    pub source: WavPhraseSource,
    pub wav_blake3: String,
    pub wav_bytes: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub region_only: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Set {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub transitions: Vec<crate::passage::Transition>,
    pub cards: Vec<Card>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progression_arrangement: Option<arrangement::SavedProgressionArrangement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music: Option<crate::notation::MusicDocument>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music_source: Option<crate::notation::MusicSourceSelection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listening_phrase: Option<ListeningPhrase>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wav_phrase: Option<WavPhrase>,
    pub cursor: usize,
    #[serde(default)]
    pub loop_mode: LoopMode,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetGraphNode {
    pub id: CardId,
    pub index: usize,
    pub number: usize,
    pub label: String,
    pub kind: &'static str,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct SetGraphEdge {
    pub from: CardId,
    pub to: CardId,
    pub kind: SetGraphEdgeKind,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SetGraphEdgeKind {
    Next,
}

impl SetGraphEdgeKind {
    pub const ALL: [Self; 1] = [Self::Next];

    pub fn label(self) -> &'static str {
        match self {
            Self::Next => "Sequence",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetGraph {
    pub nodes: Vec<SetGraphNode>,
    pub edges: Vec<SetGraphEdge>,
}

impl SetGraph {
    pub fn node(&self, id: CardId) -> Option<&SetGraphNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn with_relations(mut self, kinds: &[SetGraphEdgeKind]) -> Self {
        self.edges.retain(|edge| kinds.contains(&edge.kind));
        self
    }
}

#[cfg(test)]
mod tests;

mod sequence;
