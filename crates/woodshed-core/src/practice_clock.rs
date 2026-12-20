use woodshedding::{
    exercise::ExerciseParams,
    fretboard::Fretboard,
    pitch::PitchClass,
    rehearsal::{Card, CardId, Hold, MarkMode, Material, Set, Setting, Timing, Touch},
};

use crate::{ArpeggioRun, StageState, arpeggio::generate_shapes, card_shapes::CardShapeStatus};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PracticeHold {
    Beats(f64),
    Seconds(f64),
    Cued { preview: f64, seconds: f64 },
    Manual {
        phrase_beats: f64,
        tail_seconds: f64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct PracticeEvent {
    pub envelope: Option<Envelope>,
    pub ordinal: u32,
    pub at: f64,
    pub strum_seconds: f64,
    pub pitches: Vec<f32>,
    pub contacts: Vec<(usize, u8)>,
}

#[derive(Clone, Copy, Debug)]
struct NoteVisit {
    pitch: f32,
    contact: (usize, u8),
}

#[derive(Clone, Debug)]
pub struct PracticeCard {
    pub card: Card,
    pub bpm: f32,
    pub hold: PracticeHold,
    pub events: Vec<PracticeEvent>,
    pub unavailable: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct PracticeProgram {
    pub cards: Vec<PracticeCard>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveSequenceKind {
    Arpeggio,
    Exercise,
    ScaleRun,
}

fn live_setting(stage: &StageState) -> Setting {
    let tuning = stage.tuning();
    Setting {
        instrument: tuning.instrument.to_string(),
        tuning: Some(tuning.name.clone()),
        ..Setting::default()
    }
}

fn authored_hold(card: &Card) -> PracticeHold {
    match &card.timing.hold {
        Hold::Manual => PracticeHold::Manual {
            phrase_beats: 0.0,
            tail_seconds: 0.0,
        },
        Hold::Bars(bars) => PracticeHold::Beats(f64::from((*bars).max(1)) * 4.0),
        Hold::Reps(reps) => PracticeHold::Beats(f64::from((*reps).max(1)) * 4.0),
        Hold::Seconds(seconds) => PracticeHold::Seconds(f64::from((*seconds).max(0.5))),
    }
}

fn set_even_onsets(events: &mut [PracticeEvent], total: f64) {
    if events.is_empty() {
        return;
    }
    let step = total / events.len() as f64;
    for event in events {
        event.at = f64::from(event.ordinal) * step;
    }
}

fn same_pitch(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.02
}

fn same_pitches(actual: &[f32], expected: &[f32]) -> bool {
    actual.len() == expected.len()
        && actual
            .iter()
            .zip(expected)
            .all(|(actual, expected)| same_pitch(*actual, *expected))
}

#[cfg(test)]
mod passages_tests;
#[cfg(test)]
mod tests;

mod program;
mod resolve;
pub use resolve::{Envelope, extend_silence, trim_to_change};
