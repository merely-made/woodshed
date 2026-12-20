use serde::{Deserialize, Serialize};

use crate::sequencer::{Subdivision, TimeSignature};
use crate::sound::SampleBuffer;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChordRef {
    pub formula_name: String,
    pub root_freq_hz: f32,
    pub pitches_hz: Vec<f32>,
    pub label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bar {
    pub bpm: f32,
    pub time_signature: TimeSignature,
    pub subdivision: Subdivision,
    pub chord_ref: Option<ChordRef>,
    #[serde(skip)]
    pub backing_phrase: Option<crate::backing_phrase::BackingPhrase>,
    #[serde(skip)]
    pub audio_buffer: Option<SampleBuffer>,
    pub label: String,
    #[serde(default = "default_bar_length")]
    pub length: u8,
    #[serde(default)]
    pub legacy_clock: bool,
    #[serde(skip)]
    pub duration_seconds: Option<f64>,
}

fn default_bar_length() -> u8 {
    1
}

impl Default for Bar {
    fn default() -> Self {
        Self {
            bpm: 120.0,
            time_signature: TimeSignature::default(),
            subdivision: Subdivision::QUARTER,
            chord_ref: None,
            backing_phrase: None,
            audio_buffer: None,
            label: String::new(),
            length: 1,
            legacy_clock: false,
            duration_seconds: None,
        }
    }
}

impl Bar {
    pub fn measure_secs(&self) -> f32 {
        let quarter_seconds = 60.0 / self.bpm.max(1.0);
        let beat_seconds = if self.legacy_clock {
            quarter_seconds
        } else {
            quarter_seconds * 4.0 / self.time_signature.denominator.max(1) as f32
        };
        self.time_signature.numerator.max(1) as f32 * beat_seconds
    }

    pub(crate) fn chord_measure_secs(&self) -> f32 {
        if self.legacy_clock {
            self.time_signature.numerator.max(1) as f32 * 60.0 / self.bpm.max(1.0)
        } else {
            self.measure_secs()
        }
    }

    pub fn duration_secs(&self) -> f32 {
        if let Some(seconds) = self.duration_seconds {
            return seconds as f32;
        }
        self.measure_secs() * self.length.max(1) as f32
    }

    pub fn checked_duration_frames(&self, rate: u32) -> Result<u64, &'static str> {
        let duration = if let Some(seconds) = self.duration_seconds {
            if seconds < 0.5 {
                return Err("backing duration seconds must be at least 0.5");
            }
            if self.legacy_clock {
                return Err("absolute seconds cannot use the legacy capture clock");
            }
            audio_primitives::timing::seconds_to_frames(seconds, rate)?
        } else {
            self.duration_samples(rate as f32).max(1)
        };
        if let Some(phrase) = &self.backing_phrase {
            for event in &phrase.events {
                let seconds_event =
                    matches!(event.time, audio_primitives::timing::EventTime::Seconds(_));
                if seconds_event != self.duration_seconds.is_some() {
                    return Err("backing event timebase must match its segment duration");
                }
            }
        }
        Ok(duration)
    }

    pub fn beat_frames(&self, rate: u32) -> u64 {
        if self.legacy_clock {
            ((60.0 / self.bpm.max(1.0)) * rate as f32) as u64
        } else {
            audio_primitives::frames_per_beat(rate, self.bpm, self.time_signature.denominator)
                as u64
        }
        .max(1)
    }

    pub fn measure_frames(&self, rate: u32) -> u64 {
        self.beat_frames(rate)
            .saturating_mul(self.time_signature.numerator.max(1) as u64)
    }

    pub fn count_in_frames(&self, rate: u32) -> u64 {
        if self.legacy_clock {
            (self.time_signature.numerator.max(1) as f32 * (60.0 / self.bpm.max(1.0)) * rate as f32)
                as u64
        } else {
            self.measure_frames(rate)
        }
    }

    pub fn duration_samples(&self, sample_rate_hz: f32) -> u64 {
        if let Some(seconds) = self.duration_seconds {
            return audio_primitives::timing::seconds_to_frames(seconds, sample_rate_hz as u32)
                .unwrap_or(0);
        }
        if self.legacy_clock {
            (self.duration_secs() * sample_rate_hz).round() as u64
        } else {
            (audio_primitives::frames_per_bar(
                sample_rate_hz as u32,
                self.bpm,
                self.time_signature.numerator.max(1),
                self.time_signature.denominator,
            ) as u64)
                .saturating_mul(self.length.max(1) as u64)
        }
    }

    pub fn with_tempo(bpm: f32, time_signature: TimeSignature) -> Self {
        Self {
            bpm,
            time_signature,
            ..Self::default()
        }
    }

    pub fn duplicate(&self) -> Self {
        self.clone()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PendingChange {
    StartRecording { bar_idx: usize },
    StopRecording,
    SeekTo { bar_idx: usize },
    SetPlaying(bool),
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SongCursor {
    pub bar_idx: usize,
    pub sample_in_bar: u64,
}

#[derive(Debug, PartialEq)]
pub enum SongError {
    BarIndexOutOfRange {
        idx: usize,
        len: usize,
    },
    CannotRemoveLastBar,
}

impl std::fmt::Display for SongError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BarIndexOutOfRange { idx, len } => {
                write!(f, "bar index {idx} out of range (len {len})")
            },
            Self::CannotRemoveLastBar => {
                f.write_str("cannot remove the last bar; songs must have ≥1 bar")
            },
        }
    }
}

impl std::error::Error for SongError {}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Song {
    pub bars: Vec<Bar>,
    pub one_shot: bool,
    pub cursor: SongCursor,
    pub playing: bool,
    pub recording: bool,
    #[serde(skip)]
    pub pending: Vec<PendingChange>,
    pub name: String,
    #[serde(default = "default_true")]
    pub click_enabled: bool,
    #[serde(default)]
    pub record_replace: bool,
}

fn default_true() -> bool {
    true
}

impl Default for Song {
    fn default() -> Self {
        Self::new()
    }
}

impl Song {
    pub fn new() -> Self {
        Self {
            bars: vec![Bar::default()],
            one_shot: false,
            cursor: SongCursor::default(),
            playing: false,
            recording: false,
            pending: Vec::new(),
            name: String::from("Untitled Song"),
            click_enabled: true,
            record_replace: false,
        }
    }

    pub fn len(&self) -> usize {
        self.bars.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bars.is_empty()
    }

    pub fn current_bar(&self) -> &Bar {
        &self.bars[self.cursor.bar_idx]
    }

    pub fn current_bar_mut(&mut self) -> &mut Bar {
        &mut self.bars[self.cursor.bar_idx]
    }

    pub fn bar(&self, idx: usize) -> Result<&Bar, SongError> {
        self.bars.get(idx).ok_or(SongError::BarIndexOutOfRange {
            idx,
            len: self.bars.len(),
        })
    }

    pub fn bar_mut(&mut self, idx: usize) -> Result<&mut Bar, SongError> {
        let len = self.bars.len();
        self.bars
            .get_mut(idx)
            .ok_or(SongError::BarIndexOutOfRange { idx, len })
    }

    pub fn add_bar(&mut self) -> usize {
        let template = self.current_bar().clone();
        let mut new = template;
        new.audio_buffer = None;
        new.legacy_clock = false;
        new.label.clear();
        self.bars.push(new);
        self.bars.len() - 1
    }

    pub fn insert_bar(&mut self, idx: usize, bar: Bar) -> Result<(), SongError> {
        if idx > self.bars.len() {
            return Err(SongError::BarIndexOutOfRange {
                idx,
                len: self.bars.len(),
            });
        }
        self.bars.insert(idx, bar);
        if self.cursor.bar_idx >= idx {
            self.cursor.bar_idx += 1;
        }
        Ok(())
    }

    pub fn remove_bar(&mut self, idx: usize) -> Result<Bar, SongError> {
        if self.bars.len() == 1 {
            return Err(SongError::CannotRemoveLastBar);
        }
        if idx >= self.bars.len() {
            return Err(SongError::BarIndexOutOfRange {
                idx,
                len: self.bars.len(),
            });
        }
        let removed = self.bars.remove(idx);
        if self.cursor.bar_idx >= idx && self.cursor.bar_idx > 0 {
            self.cursor.bar_idx -= 1;
        }
        if self.cursor.bar_idx >= self.bars.len() {
            self.cursor.bar_idx = self.bars.len() - 1;
        }
        Ok(removed)
    }

    pub fn copy_bar(&self, idx: usize) -> Result<Bar, SongError> {
        self.bar(idx).map(|b| b.duplicate())
    }

    pub fn paste_bar(&mut self, idx: usize, bar: Bar) -> Result<(), SongError> {
        let len = self.bars.len();
        let slot = self
            .bars
            .get_mut(idx)
            .ok_or(SongError::BarIndexOutOfRange { idx, len })?;
        *slot = bar;
        Ok(())
    }

    pub fn move_bar(&mut self, from: usize, to: usize) -> Result<(), SongError> {
        let len = self.bars.len();
        if from >= len {
            return Err(SongError::BarIndexOutOfRange { idx: from, len });
        }
        if to >= len {
            return Err(SongError::BarIndexOutOfRange { idx: to, len });
        }
        if from == to {
            return Ok(());
        }
        let bar = self.bars.remove(from);
        self.bars.insert(to, bar);
        Ok(())
    }

    pub fn queue(&mut self, change: PendingChange) {
        self.pending.push(change);
    }

    pub fn clear_pending(&mut self) {
        self.pending.clear();
    }

    pub fn on_bar_boundary(&mut self) -> usize {
        let n = self.pending.len();
        let changes = std::mem::take(&mut self.pending);
        for change in changes {
            match change {
                PendingChange::StartRecording { bar_idx } => {
                    self.recording = self.cursor.bar_idx == bar_idx;
                },
                PendingChange::StopRecording => {
                    self.recording = false;
                },
                PendingChange::SeekTo { bar_idx } => {
                    if bar_idx < self.bars.len() {
                        self.cursor.bar_idx = bar_idx;
                        self.cursor.sample_in_bar = 0;
                    }
                },
                PendingChange::SetPlaying(p) => {
                    self.playing = p;
                },
            }
        }
        n
    }

    pub fn advance(&mut self, frames: u64, sample_rate_hz: f32) -> bool {
        if !self.playing || frames == 0 {
            return false;
        }
        let mut remaining = frames;
        let mut crossed = false;
        while remaining > 0 {
            let bar_len = self.current_bar().duration_samples(sample_rate_hz);
            if bar_len == 0 {
                break;
            }
            let until_boundary = bar_len.saturating_sub(self.cursor.sample_in_bar);
            if remaining < until_boundary {
                self.cursor.sample_in_bar += remaining;
                break;
            }
            remaining -= until_boundary;
            crossed = true;
            self.cursor.sample_in_bar = 0;
            let next_idx = self.cursor.bar_idx + 1;
            if next_idx >= self.bars.len() {
                if self.one_shot {
                    self.playing = false;
                    break;
                }
                self.cursor.bar_idx = 0;
            } else {
                self.cursor.bar_idx = next_idx;
            }
            self.on_bar_boundary();
        }
        crossed
    }

    pub fn duration_secs(&self) -> f32 {
        self.bars.iter().map(|b| b.duration_secs()).sum()
    }

    pub fn attach_buffer(&mut self, idx: usize, buffer: SampleBuffer) -> Result<(), SongError> {
        let bar = self.bar_mut(idx)?;
        bar.audio_buffer = Some(buffer);
        bar.legacy_clock = false;
        Ok(())
    }

    pub fn detach_buffer(&mut self, idx: usize) -> Result<Option<SampleBuffer>, SongError> {
        let bar = self.bar_mut(idx)?;
        bar.legacy_clock = false;
        Ok(bar.audio_buffer.take())
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod clock_tests;
