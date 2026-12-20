use serde::{Deserialize, Serialize};

use crate::ids::TrackId;
use crate::phrase::Layer;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TrackColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl TrackColor {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn from_palette_index(index: usize) -> Self {
        const PALETTE: &[TrackColor] = &[
            TrackColor::rgb(0xE8, 0x6A, 0x6A),
            TrackColor::rgb(0xE8, 0xA0, 0x4A),
            TrackColor::rgb(0xD9, 0xC2, 0x4A),
            TrackColor::rgb(0x6A, 0xB8, 0x6A),
            TrackColor::rgb(0x4A, 0xA8, 0xC8),
            TrackColor::rgb(0x6A, 0x8A, 0xE8),
            TrackColor::rgb(0xA8, 0x6A, 0xE8),
            TrackColor::rgb(0xE8, 0x6A, 0xB8),
        ];
        PALETTE[index % PALETTE.len()]
    }
}

impl Default for TrackColor {
    fn default() -> Self {
        Self::from_palette_index(0)
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PlaybackMode {
    Sum,
    SelectOne {
        active: Option<u16>,
    },
}

impl Default for PlaybackMode {
    fn default() -> Self {
        Self::Sum
    }
}

impl PlaybackMode {
    pub fn active_layer(&self) -> Option<u16> {
        match self {
            Self::Sum => None,
            Self::SelectOne { active } => *active,
        }
    }

    pub fn is_layer_audible(&self, index: u16, layer_muted: bool) -> bool {
        match self {
            Self::Sum => !layer_muted,
            Self::SelectOne { active } => *active == Some(index) && !layer_muted,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
    pub name: String,
    pub color: TrackColor,
    pub layers: Vec<Layer>,
    pub playback_mode: PlaybackMode,
    pub armed: bool,
    pub muted: bool,
}

impl Track {
    pub fn new(name: impl Into<String>, color: TrackColor) -> Self {
        Self::new_with_mode(name, color, PlaybackMode::default())
    }

    pub fn new_with_mode(
        name: impl Into<String>,
        color: TrackColor,
        playback_mode: PlaybackMode,
    ) -> Self {
        Self {
            id: TrackId::new(),
            name: name.into(),
            color,
            layers: Vec::new(),
            playback_mode,
            armed: false,
            muted: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_new_has_no_layers_and_sum_mode() {
        let t = Track::new("track 1", TrackColor::default());
        assert!(t.layers.is_empty());
        assert!(!t.armed);
        assert!(!t.muted);
        assert_eq!(t.playback_mode, PlaybackMode::Sum);
    }

    #[test]
    fn track_new_with_mode_records_mode() {
        let t = Track::new_with_mode(
            "drums",
            TrackColor::default(),
            PlaybackMode::SelectOne { active: None },
        );
        assert_eq!(t.playback_mode, PlaybackMode::SelectOne { active: None });
    }

    #[test]
    fn playback_mode_sum_audible_when_unmuted() {
        let m = PlaybackMode::Sum;
        assert!(m.is_layer_audible(0, false));
        assert!(m.is_layer_audible(1, false));
        assert!(!m.is_layer_audible(0, true));
    }

    #[test]
    fn playback_mode_select_one_only_active_layer_audible() {
        let m = PlaybackMode::SelectOne { active: Some(2) };
        assert!(!m.is_layer_audible(0, false));
        assert!(!m.is_layer_audible(1, false));
        assert!(m.is_layer_audible(2, false));
        assert!(!m.is_layer_audible(2, true));
    }

    #[test]
    fn playback_mode_select_one_none_means_silent() {
        let m = PlaybackMode::SelectOne { active: None };
        assert!(!m.is_layer_audible(0, false));
        assert!(!m.is_layer_audible(1, false));
    }

    #[test]
    fn palette_indices_wrap() {
        let a = TrackColor::from_palette_index(0);
        let b = TrackColor::from_palette_index(8);
        assert_eq!(a, b);
    }

    #[test]
    fn palette_indices_differ() {
        let a = TrackColor::from_palette_index(0);
        let b = TrackColor::from_palette_index(1);
        assert_ne!(a, b);
    }
}
