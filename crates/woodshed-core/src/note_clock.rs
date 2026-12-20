use std::collections::BTreeSet;

use woodshedding::pitch::PitchClass;

use crate::harmony::KeyedCatalogRef;
use crate::{RelatedTarget, StageState};

pub fn clockwise() -> [PitchClass; 12] {
    std::array::from_fn(|hour| PitchClass::new((hour * 7 % 12) as u8))
}

pub fn hour(pitch: PitchClass) -> u8 {
    pitch.value() * 7 % 12
}

pub fn position(pitch: PitchClass) -> (f32, f32) {
    let angle = f32::from(hour(pitch)) / 12.0 * std::f32::consts::TAU;
    (angle.sin(), -angle.cos())
}

pub fn outline(notes: &BTreeSet<PitchClass>) -> Vec<PitchClass> {
    clockwise()
        .into_iter()
        .filter(|pitch| notes.contains(pitch))
        .collect()
}

pub fn rising_from(root: PitchClass, notes: &BTreeSet<PitchClass>) -> Vec<PitchClass> {
    (0..12)
        .map(|step| PitchClass::new((root.value() + step) % 12))
        .filter(|pitch| notes.contains(pitch))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NoteRole {
    Root,
    Material,
    Added,
    Outside,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NoteClock {
    pub root: PitchClass,
    pub material: BTreeSet<PitchClass>,
    pub compared: Option<BTreeSet<PitchClass>>,
}

impl NoteClock {
    pub fn of(material: &KeyedCatalogRef) -> Option<Self> {
        Some(Self {
            root: material.root,
            material: material.pitch_classes()?,
            compared: None,
        })
    }

    pub fn role(&self, pitch: PitchClass) -> NoteRole {
        if self.material.contains(&pitch) {
            if pitch == self.root {
                NoteRole::Root
            } else {
                NoteRole::Material
            }
        } else if self
            .compared
            .as_ref()
            .is_some_and(|set| set.contains(&pitch))
        {
            NoteRole::Added
        } else {
            NoteRole::Outside
        }
    }

    pub fn shared(&self) -> BTreeSet<PitchClass> {
        self.compared
            .as_ref()
            .map(|set| set.intersection(&self.material).copied().collect())
            .unwrap_or_default()
    }

    pub fn added(&self) -> BTreeSet<PitchClass> {
        self.compared
            .as_ref()
            .map(|set| set.difference(&self.material).copied().collect())
            .unwrap_or_default()
    }
}

impl StageState {
    pub fn keyed_material(&self) -> Option<KeyedCatalogRef> {
        self.keyed_at_root(self.catalog_id()?)
    }

    pub fn keyed_related(&self, target: RelatedTarget) -> Option<KeyedCatalogRef> {
        self.keyed_at_root(self.related_target_id(target))
    }

    pub fn keyed_at_root(&self, formula_id: String) -> Option<KeyedCatalogRef> {
        let keyed = KeyedCatalogRef {
            formula_id,
            root: PitchClass::new(9 + self.root_idx as u8),
        };
        keyed.to_material().map(|_| keyed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Lens;

    fn keyed(id: &str, root: u8) -> KeyedCatalogRef {
        KeyedCatalogRef {
            formula_id: id.into(),
            root: PitchClass::new(root),
        }
    }

    fn values(notes: impl IntoIterator<Item = PitchClass>) -> Vec<u8> {
        notes.into_iter().map(PitchClass::value).collect()
    }

    #[test]
    fn the_clock_runs_in_fifths_clockwise_from_c() {
        assert_eq!(values(clockwise()), [0, 7, 2, 9, 4, 11, 6, 1, 8, 3, 10, 5]);
        for (index, pitch) in clockwise().into_iter().enumerate() {
            assert_eq!(usize::from(hour(pitch)), index);
        }
        let near = |(x, y): (f32, f32), (ex, ey): (f32, f32)| {
            assert!((x - ex).abs() < 1e-5 && (y - ey).abs() < 1e-5, "{x} {y}");
        };
        near(position(PitchClass::new(0)), (0.0, -1.0));
        near(position(PitchClass::new(9)), (1.0, 0.0));
        near(position(PitchClass::new(6)), (0.0, 1.0));
        near(position(PitchClass::new(3)), (-1.0, 0.0));
    }

    #[test]
    fn a_major_scale_is_seven_neighbouring_hours() {
        let notes = keyed("scale:Major", 0).pitch_classes().unwrap();
        assert_eq!(values(outline(&notes)), [0, 7, 2, 9, 4, 11, 5]);
        assert_eq!(
            values(rising_from(PitchClass::new(0), &notes)),
            [0, 2, 4, 5, 7, 9, 11]
        );
        assert_eq!(
            values(rising_from(PitchClass::new(7), &notes)),
            [7, 9, 11, 0, 2, 4, 5]
        );
    }

    #[test]
    fn a_comparison_separates_shared_notes_from_added_ones() {
        let mut clock = NoteClock::of(&keyed("chord:Major", 0)).unwrap();
        assert!(clock.shared().is_empty() && clock.added().is_empty());
        assert_eq!(clock.role(PitchClass::new(9)), NoteRole::Outside);
        clock.compared = keyed("chord:Minor", 9).pitch_classes();
        assert_eq!(values(clock.shared()), [0, 4]);
        assert_eq!(values(clock.added()), [9]);
        for (pitch, role) in [
            (0, NoteRole::Root),
            (4, NoteRole::Material),
            (7, NoteRole::Material),
            (9, NoteRole::Added),
            (2, NoteRole::Outside),
        ] {
            assert_eq!(clock.role(PitchClass::new(pitch)), role, "pc {pitch}");
        }
    }

    #[test]
    fn scales_chords_and_arpeggios_have_a_clock_and_other_lenses_do_not() {
        let mut stage = StageState::new();
        stage.root_idx = 3;
        for lens in [Lens::Scales, Lens::Chords, Lens::Arpeggios] {
            stage.set_lens(lens);
            let keyed = stage.keyed_material().expect("a keyed material");
            assert_eq!(keyed.root, PitchClass::new(0));
            let clock = NoteClock::of(&keyed).expect("a pitch-class set");
            assert_eq!(clock.role(PitchClass::new(0)), NoteRole::Root);
        }
        stage.progression_idx = Some(0);
        for lens in [Lens::Progressions, Lens::Exercises] {
            stage.set_lens(lens);
            assert!(stage.catalog_id().is_some());
            assert!(stage.keyed_material().is_none(), "{lens:?}");
        }
        assert!(stage.keyed_related(RelatedTarget::Progression(0)).is_none());
        assert!(stage.keyed_related(RelatedTarget::Chord(0)).is_some());
    }
}
