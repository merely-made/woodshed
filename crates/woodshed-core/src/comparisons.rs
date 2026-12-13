//! Positions are explicit playable paths. The viewport only limits their discovery.
use super::*;
use crate::harmony::KeyedCatalogRef;
use woodshedding::passage::Position as BoxPath;
#[derive(Clone, Debug)]
pub struct Choice {
    source: (usize, usize, usize),
    path: BoxPath,
}
impl StageState {
    pub fn chosen_position(&self) -> Option<&BoxPath> {
        self.box_choice
            .as_ref()
            .filter(|p| {
                self.lens == Lens::Scales
                    && p.source == (self.tuning_idx, self.root_idx, self.scale_idx)
            })
            .map(|p| &p.path)
    }
    pub fn choose_position(&mut self, path: Option<BoxPath>) {
        self.scale_run_playing = false;
        self.scale_run_active = None;
        self.scale_run_step = 0;
        self.box_choice = path.map(|path| Choice {
            source: (self.tuning_idx, self.root_idx, self.scale_idx),
            path,
        });
    }
    pub fn positions(&self, width: u8) -> Vec<BoxPath> {
        if self.lens != Lens::Scales {
            return vec![];
        }
        let dots = self.dots();
        let mut boxes = vec![];
        let limit = self
            .tuning()
            .instrument
            .standard_fret_count()
            .min(self.fret_count);
        for start in self.fret_start..=limit {
            let end = start.saturating_add(width.max(1) - 1).min(limit);
            let mut notes = dots
                .iter()
                .filter(|p| p.fret >= start && p.fret <= end)
                .collect::<Vec<_>>();
            if !notes.iter().any(|n| n.fret == start) || !notes.iter().any(|n| n.is_root) {
                continue;
            }
            let classes = notes
                .iter()
                .map(|n| pitch_class(n.frequency))
                .collect::<std::collections::BTreeSet<_>>();
            if classes.len() < self.scale().intervals.len() {
                continue;
            }
            notes.sort_by(|a, b| {
                a.frequency
                    .total_cmp(&b.frequency)
                    .then(a.fret.cmp(&b.fret))
                    .then(a.string_index.cmp(&b.string_index))
            });
            boxes.push(BoxPath {
                pattern: format!("Frets {start}–{end}"),
                revision: 1,
                contacts: notes.iter().map(|n| (n.string_index, n.fret)).collect(),
            });
        }
        boxes
    }
}
pub fn pitch_class(hz: f32) -> u8 {
    ((69. + 12. * (hz / 440.).log2()).round() as i32).rem_euclid(12) as u8
}
#[derive(Debug, Clone)]
pub struct Cell {
    pub pc: u8,
    pub degree: u8,
    pub label: String,
}
pub fn cells(card: &Card) -> Vec<Cell> {
    let Some(k) = KeyedCatalogRef::from_card(card) else {
        return vec![];
    };
    let intervals = match &card.material {
        Material::Scale { name, .. } | Material::ScalePattern { name, .. } => scale_catalog()
            .iter()
            .find(|s| s.name == name)
            .map(|s| &s.intervals[..]),
        Material::Chord { name, .. } | Material::ChordApproach { name, .. } => chord_catalog()
            .iter()
            .find(|s| s.name == name)
            .map(|s| &s.intervals[..]),
        _ => None,
    };
    let root = Pitch::from_midi(
        48 + i32::from(k.root.value()) + i32::from(card.setting.capo.unwrap_or(0)),
        Spelling::Sharps,
    );
    intervals
        .unwrap_or_default()
        .iter()
        .filter_map(|&i| {
            let p = root.transposed_by(i).ok()?;
            let d = i.number() - 1;
            let delta =
                i.semitones() - [0, 2, 4, 5, 7, 9, 11][usize::from(d % 7)] - 12 * i32::from(d / 7);
            let accidental =
                if delta < 0 { "♭" } else { "♯" }.repeat(delta.unsigned_abs() as usize);
            Some(Cell {
                pc: p.pitch_class(),
                degree: d + 1,
                label: format!("{}{} {accidental}{}", p.name, p.accidental, d + 1),
            })
        })
        .collect()
}
#[derive(Debug, Clone)]
pub struct Match {
    pub key: KeyedCatalogRef,
    pub reason: String,
    pub rank: (u8, bool, u32, usize),
}
pub fn matches(card: &Card) -> Vec<Match> {
    let Some(source) = KeyedCatalogRef::from_card(card) else {
        return vec![];
    };
    let mask = |k: &KeyedCatalogRef| {
        k.pitch_classes()
            .unwrap_or_default()
            .iter()
            .fold(0u16, |m, p| m | (1 << p.value()))
    };
    let a = mask(&source);
    let mut out = vec![];
    let formulas = scale_catalog()
        .iter()
        .map(|s| woodshed_graph::scale_id(s.name))
        .chain(chord_catalog().iter().flat_map(|c| {
            [
                woodshed_graph::chord_id(c.name),
                woodshed_graph::arpeggio_id(c.name),
            ]
        }));
    for (index, formula_id) in formulas.enumerate() {
        let k = KeyedCatalogRef {
            formula_id,
            root: PitchClass::new(0),
        };
        let m = mask(&k);
        for n in 0..12 {
            let root = PitchClass::new(n);
            if k.formula_id == source.formula_id && root == source.root {
                continue;
            }
            let b = ((m << n) | (m >> (12 - n))) & 4095;
            if b == 0 {
                continue;
            }
            let shared = (a & b).count_ones();
            let gone = a & !b;
            let added = b & !a;
            let notes = |bits: u16| {
                (0..12)
                    .filter(|i| bits & (1 << i) != 0)
                    .map(|i| ROOT_NAMES[(i + 3) % 12])
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let (kind, reason) = match (gone.count_ones(), added.count_ones()) {
                (0, 0) => (0, "Same notes".into()),
                (_, 0) => (1, format!("Inside · {shared} notes")),
                (0, _) => (2, format!("Adds {}", notes(added))),
                (1, 1) => (3, format!("{} → {}", notes(gone), notes(added))),
                _ if source.formula_id == k.formula_id => (4, format!("Moved · {shared} shared")),
                _ => continue,
            };
            out.push(Match {
                key: KeyedCatalogRef {
                    formula_id: k.formula_id.clone(),
                    root,
                },
                reason,
                rank: (
                    kind,
                    root != source.root,
                    (gone | added).count_ones(),
                    index,
                ),
            });
        }
    }
    out.sort_by_key(|m| m.rank);
    out
}
