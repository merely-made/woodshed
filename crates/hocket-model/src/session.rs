use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::ids::{PhraseId, SessionId};
use crate::phrase::Phrase;
use crate::track::{PlaybackMode, Track, TrackColor};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TimeSignature {
    pub numerator: u8,
    pub denominator: u8,
}

impl TimeSignature {
    pub const fn new(numerator: u8, denominator: u8) -> Self {
        Self { numerator, denominator }
    }
}

impl Default for TimeSignature {
    fn default() -> Self {
        Self::new(4, 4)
    }
}

pub mod defaults {
    pub const TRACK_COUNT: usize = 4;
    pub const BARS_PER_PHRASE: u8 = 4;
    pub const BPM: f32 = 120.0;
    pub const MASTER_CLOCK_ENABLED: bool = true;
    pub const COUNT_IN_BARS: u8 = 1;
}

pub mod deeler_defaults {
    pub const TRACK_COUNT: usize = 10;
    pub const BARS_PER_PHRASE: u8 = 4;
    pub const BPM: f32 = 120.0;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: SessionId,
    pub bpm: f32,
    pub time_signature: TimeSignature,
    pub bars_per_phrase: u8,
    pub default_playback_mode: PlaybackMode,
    pub master_clock_enabled: bool,
    pub count_in_bars: u8,
    pub tracks: Vec<Track>,
    pub phrases: BTreeMap<PhraseId, Phrase>,
}

impl Session {
    pub fn new_default() -> Self {
        Self::new_with_track_count(defaults::TRACK_COUNT, PlaybackMode::Sum)
    }

    pub fn new_deeler_profile() -> Self {
        Self::new_with_track_count(
            deeler_defaults::TRACK_COUNT,
            PlaybackMode::SelectOne { active: None },
        )
    }

    pub fn new_with_track_count(
        track_count: usize,
        default_playback_mode: PlaybackMode,
    ) -> Self {
        let mut tracks = Vec::with_capacity(track_count);
        for i in 0..track_count {
            tracks.push(Track::new_with_mode(
                format!("track {}", i + 1),
                TrackColor::from_palette_index(i),
                default_playback_mode,
            ));
        }
        Self {
            id: SessionId::new(),
            bpm: defaults::BPM,
            time_signature: TimeSignature::default(),
            bars_per_phrase: defaults::BARS_PER_PHRASE,
            default_playback_mode,
            master_clock_enabled: defaults::MASTER_CLOCK_ENABLED,
            count_in_bars: defaults::COUNT_IN_BARS,
            tracks,
            phrases: BTreeMap::new(),
        }
    }

    pub fn track(&self, id: crate::ids::TrackId) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn track_mut(&mut self, id: crate::ids::TrackId) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_default_is_looper_profile() {
        let s = Session::new_default();
        assert_eq!(s.bpm, 120.0);
        assert_eq!(s.time_signature, TimeSignature::new(4, 4));
        assert_eq!(s.bars_per_phrase, 4);
        assert_eq!(s.tracks.len(), 4);
        assert_eq!(s.default_playback_mode, PlaybackMode::Sum);
        for t in &s.tracks {
            assert_eq!(t.playback_mode, PlaybackMode::Sum);
        }
        assert!(s.phrases.is_empty());
    }

    #[test]
    fn new_default_tracks_start_empty() {
        let s = Session::new_default();
        for t in &s.tracks {
            assert!(t.layers.is_empty(), "tracks start with no layers");
        }
    }

    #[test]
    fn new_deeler_profile_has_ten_select_one_tracks() {
        let s = Session::new_deeler_profile();
        assert_eq!(s.tracks.len(), 10);
        assert_eq!(
            s.default_playback_mode,
            PlaybackMode::SelectOne { active: None }
        );
        for t in &s.tracks {
            assert_eq!(t.playback_mode, PlaybackMode::SelectOne { active: None });
            assert!(t.layers.is_empty());
        }
    }

    #[test]
    fn new_with_track_count_respects_count_and_mode() {
        let s = Session::new_with_track_count(7, PlaybackMode::SelectOne { active: None });
        assert_eq!(s.tracks.len(), 7);
        for t in &s.tracks {
            assert_eq!(t.playback_mode, PlaybackMode::SelectOne { active: None });
        }
    }
}
