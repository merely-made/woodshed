use crate::chord::ChordFormula;
use crate::interval::Interval;
use crate::pitch::{Accidental, NoteName, Pitch, TranspositionError};
use crate::scale::ScaleFormula;
use crate::tuning::Tuning;

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Position {
    pub string_index: usize,
    pub fret: u8,
    pub pitch: Pitch,
    pub interval_from_root: Option<Interval>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum StringPlay {
    Muted,
    Played {
        fret: u8,
        pitch: Pitch,
        interval_from_root: Option<Interval>,
    },
}

impl StringPlay {
    pub fn is_played(self) -> bool {
        matches!(self, StringPlay::Played { .. })
    }
    pub fn fret(self) -> Option<u8> {
        match self {
            StringPlay::Played { fret, .. } => Some(fret),
            StringPlay::Muted => None,
        }
    }
    pub fn pitch(self) -> Option<Pitch> {
        match self {
            StringPlay::Played { pitch, .. } => Some(pitch),
            StringPlay::Muted => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ChordVoicing {
    pub strings: Vec<StringPlay>,
}

#[derive(Clone, Debug)]
pub struct BoundedVoicingSearch {
    pub voicings: Vec<ChordVoicing>,
    pub complete: bool,
}

impl ChordVoicing {
    pub fn fret_span(&self) -> u8 {
        let frets: Vec<u8> = self
            .strings
            .iter()
            .filter_map(|s| match s {
                StringPlay::Played { fret, .. } if *fret > 0 => Some(*fret),
                _ => None,
            })
            .collect();
        if frets.is_empty() {
            return 0;
        }
        frets.iter().max().copied().unwrap() - frets.iter().min().copied().unwrap()
    }

    pub fn lowest_fretted_position(&self) -> u8 {
        self.strings
            .iter()
            .filter_map(|s| match s {
                StringPlay::Played { fret, .. } if *fret > 0 => Some(*fret),
                _ => None,
            })
            .min()
            .unwrap_or(0)
    }

    pub fn played_string_count(&self) -> usize {
        self.strings.iter().filter(|s| s.is_played()).count()
    }

    pub fn fret_pattern(&self) -> Vec<Option<u8>> {
        self.strings.iter().map(|s| s.fret()).collect()
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BassConstraint {
    Root,
    AnyChordTone,
    Pitch(u8),
}

#[derive(Clone, Debug)]
pub struct Fretboard {
    pub tuning: Tuning,
    pub fret_count: u8,
}

impl Fretboard {
    pub fn new(tuning: Tuning, fret_count: u8) -> Self {
        Self { tuning, fret_count }
    }

    pub fn pitch_at(&self, string_index: usize, fret: u8) -> Pitch {
        let open = self.tuning.strings[string_index];
        let target_midi = open.midi() + fret as i32;
        Pitch::from_midi(target_midi, crate::pitch::Spelling::Sharps)
    }

    pub fn positions_for_scale(
        &self,
        scale: &ScaleFormula,
        root: Pitch,
    ) -> Result<Vec<Position>, TranspositionError> {
        let pitches = scale.apply_to(root)?;
        Ok(self.positions_for_pitch_set(&pitches, scale.intervals))
    }

    pub fn positions_for_chord(
        &self,
        chord: &ChordFormula,
        root: Pitch,
    ) -> Result<Vec<Position>, TranspositionError> {
        let pitches = chord.apply_to(root)?;
        Ok(self.positions_for_pitch_set(&pitches, chord.intervals))
    }

    fn positions_for_pitch_set(&self, pitches: &[Pitch], intervals: &[Interval]) -> Vec<Position> {
        let mut result = Vec::new();
        for (string_index, &open) in self.tuning.strings.iter().enumerate() {
            for fret in 0..=self.fret_count {
                let target_midi = open.midi() + fret as i32;
                let target_pc = target_midi.rem_euclid(12) as u8;
                if let Some(degree_idx) = pitches.iter().position(|p| p.pitch_class() == target_pc)
                {
                    let canonical = pitches[degree_idx];
                    let pitch = respell_at_midi(canonical.name, canonical.accidental, target_midi);
                    result.push(Position {
                        string_index,
                        fret,
                        pitch,
                        interval_from_root: Some(intervals[degree_idx]),
                    });
                }
            }
        }
        result
    }

    pub fn find_chord_voicings(
        &self,
        chord: &ChordFormula,
        root: Pitch,
        lowest_fret: u8,
        max_fret_span: u8,
    ) -> Result<Vec<ChordVoicing>, TranspositionError> {
        self.find_chord_voicings_for_bass(
            chord,
            root,
            lowest_fret,
            max_fret_span,
            BassConstraint::Root,
        )
    }

    pub fn find_chord_voicings_bounded(
        &self,
        chord: &ChordFormula,
        root: Pitch,
        lowest_fret: u8,
        max_fret_span: u8,
        max_combinations: usize,
        max_results: usize,
    ) -> Result<BoundedVoicingSearch, TranspositionError> {
        self.find_chord_voicings_for_bass_bounded(
            chord,
            root,
            lowest_fret,
            max_fret_span,
            BassConstraint::Root,
            max_combinations,
            max_results,
        )
    }

    pub fn find_chord_voicings_for_bass(
        &self,
        chord: &ChordFormula,
        root: Pitch,
        lowest_fret: u8,
        max_fret_span: u8,
        bass: BassConstraint,
    ) -> Result<Vec<ChordVoicing>, TranspositionError> {
        Ok(self
            .find_chord_voicings_for_bass_bounded(
                chord,
                root,
                lowest_fret,
                max_fret_span,
                bass,
                usize::MAX,
                usize::MAX,
            )?
            .voicings)
    }

    pub fn find_chord_voicings_for_bass_bounded(
        &self,
        chord: &ChordFormula,
        root: Pitch,
        lowest_fret: u8,
        max_fret_span: u8,
        bass: BassConstraint,
        max_combinations: usize,
        max_results: usize,
    ) -> Result<BoundedVoicingSearch, TranspositionError> {
        let chord_pitches = chord.apply_to(root)?;
        let required_pcs: Vec<u8> = {
            let mut s: Vec<u8> = chord_pitches.iter().map(|p| p.pitch_class()).collect();
            s.sort_unstable();
            s.dedup();
            s
        };
        let mut allowed_pcs = required_pcs.clone();
        if let BassConstraint::Pitch(pc) = bass {
            if !allowed_pcs.contains(&pc) {
                allowed_pcs.push(pc);
            }
        }

        let upper = lowest_fret
            .saturating_add(max_fret_span)
            .min(self.fret_count);

        let per_string: Vec<Vec<StringPlay>> = self
            .tuning
            .strings
            .iter()
            .map(|&open| {
                let mut opts = vec![StringPlay::Muted];
                let lowest_in_window = if lowest_fret == 0 { 0 } else { lowest_fret };
                for fret in 0..=upper {
                    if fret > 0 && fret < lowest_in_window {
                        continue;
                    }
                    let target_midi = open.midi() + fret as i32;
                    let target_pc = target_midi.rem_euclid(12) as u8;
                    if !allowed_pcs.contains(&target_pc) {
                        continue;
                    }
                    let (pitch, interval_from_root) = match chord_pitches
                        .iter()
                        .position(|p| p.pitch_class() == target_pc)
                    {
                        Some(idx) => {
                            let canonical = chord_pitches[idx];
                            (
                                respell_at_midi(canonical.name, canonical.accidental, target_midi),
                                Some(chord.intervals[idx]),
                            )
                        },
                        None => {
                            (
                                Pitch::from_midi(target_midi, crate::pitch::Spelling::Sharps),
                                None,
                            )
                        },
                    };
                    opts.push(StringPlay::Played {
                        fret,
                        pitch,
                        interval_from_root,
                    });
                }
                opts
            })
            .collect();

        let counts: Vec<usize> = per_string.iter().map(|v| v.len()).collect();
        let total = counts
            .iter()
            .try_fold(1usize, |product, count| product.checked_mul(*count));
        let work = total.unwrap_or(usize::MAX).min(max_combinations);
        let mut complete = total == Some(work);
        if max_results == 0 {
            return Ok(BoundedVoicingSearch {
                voicings: Vec::new(),
                complete: false,
            });
        }
        let root_pc = root.pitch_class();
        let mut result = Vec::new();
        for i in 0..work {
            let mut idx = i;
            let combo: Vec<StringPlay> = per_string
                .iter()
                .zip(counts.iter())
                .map(|(opts, &count)| {
                    let pick = idx % count;
                    idx /= count;
                    opts[pick]
                })
                .collect();
            if let Some(v) =
                self.validate_voicing(combo, &required_pcs, root_pc, max_fret_span, bass)
            {
                result.push(v);
                if result.len() >= max_results {
                    complete = false;
                    break;
                }
            }
        }
        Ok(BoundedVoicingSearch {
            voicings: result,
            complete,
        })
    }

    fn validate_voicing(
        &self,
        combo: Vec<StringPlay>,
        required_pcs: &[u8],
        root_pc: u8,
        max_fret_span: u8,
        bass: BassConstraint,
    ) -> Option<ChordVoicing> {
        let played_count = combo.iter().filter(|s| s.is_played()).count();
        if played_count < 3 {
            return None;
        }
        let lowest_played = combo
            .iter()
            .filter_map(|s| match s {
                StringPlay::Played { pitch, .. } => Some(*pitch),
                _ => None,
            })
            .min_by_key(|pitch| pitch.midi())?
            .pitch_class();
        let bass_ok = match bass {
            BassConstraint::Root => lowest_played == root_pc,
            BassConstraint::AnyChordTone => required_pcs.contains(&lowest_played),
            BassConstraint::Pitch(pc) => lowest_played == pc,
        };
        if !bass_ok {
            return None;
        }
        let mut present: Vec<u8> = combo
            .iter()
            .filter_map(|s| match s {
                StringPlay::Played { pitch, .. } => Some(pitch.pitch_class()),
                _ => None,
            })
            .collect();
        present.sort_unstable();
        present.dedup();
        for pc in required_pcs {
            if !present.contains(pc) {
                return None;
            }
        }
        let voicing = ChordVoicing { strings: combo };
        if voicing.fret_span() > max_fret_span {
            return None;
        }
        Some(voicing)
    }
}

fn respell_at_midi(name: NoteName, accidental: Accidental, target_midi: i32) -> Pitch {
    let semitone_in_octave = name.semitone_offset() + accidental.semitone_offset();
    let octave = (target_midi - semitone_in_octave).div_euclid(12) - 1;
    Pitch::new(name, accidental, octave as i8)
}

#[cfg(test)]
mod tests;
