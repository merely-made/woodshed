use core::fmt;

use crate::interval::Interval;
use crate::pitch::{Pitch, TranspositionError};

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ScaleCategory {
    Diatonic,
    Pentatonic,
    Blues,
    Bebop,
    Symmetric,
    AlteredMinor,
    Exotic,
    NonTertiary,
}

impl fmt::Display for ScaleCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ScaleCategory::Diatonic => "Diatonic",
            ScaleCategory::Pentatonic => "Pentatonic",
            ScaleCategory::Blues => "Blues",
            ScaleCategory::Bebop => "Bebop",
            ScaleCategory::Symmetric => "Symmetric",
            ScaleCategory::AlteredMinor => "Altered Minor",
            ScaleCategory::Exotic => "Exotic",
            ScaleCategory::NonTertiary => "Non-Tertiary",
        })
    }
}

#[derive(Copy, Clone, Debug)]
pub struct ScaleFormula {
    pub name: &'static str,
    pub intervals: &'static [Interval],
    pub category: ScaleCategory,
}

impl ScaleFormula {
    pub fn apply_to(&self, root: Pitch) -> Result<Vec<Pitch>, TranspositionError> {
        self.intervals
            .iter()
            .map(|iv| root.transposed_by(*iv))
            .collect()
    }

    pub fn degree_count(&self) -> usize {
        self.intervals.len()
    }
}

pub fn catalog() -> &'static [ScaleFormula] {
    CATALOG
}

pub fn catalog_in_category(category: ScaleCategory) -> impl Iterator<Item = &'static ScaleFormula> {
    catalog().iter().filter(move |f| f.category == category)
}

pub fn recognize(pitches: &[Pitch]) -> Vec<&'static ScaleFormula> {
    if pitches.is_empty() {
        return vec![];
    }
    let root_midi = pitches[0].midi();
    let observed: Vec<i32> = pitches
        .iter()
        .map(|p| (p.midi() - root_midi).rem_euclid(12))
        .collect();
    catalog()
        .iter()
        .filter(|f| {
            if f.intervals.len() != observed.len() {
                return false;
            }
            f.intervals
                .iter()
                .zip(observed.iter())
                .all(|(iv, &s)| iv.semitones().rem_euclid(12) == s)
        })
        .collect()
}

use crate::interval::Interval as I;

#[cfg(test)]
mod tests;

mod formulas;

use formulas::CATALOG;
