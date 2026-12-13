//! The Related swatch's note clock: the current material as a shape on the
//! circle of fifths, with one suggestion outlined over it. The leaf
//! (`leaf_sync::note_clock`) paints the shapes and dots; the note names are DOM
//! text laid over it, as on the fretboard.

use cambium::{custom_leaf, el, text};
use woodshed_core::harmony::KeyedCatalogRef;
use woodshed_core::note_clock::{NoteClock, NoteRole, clockwise, position, rising_from};
use woodshed_core::settings::RelatedReading;
use woodshedding::pitch::{Pitch, PitchClass, Spelling};

use super::{NEIGHBORHOOD_LEAF_KEY, RELATED_LIMIT, UiChild, UiState};

/// Side of the square face, logical pixels.
pub const FACE: u32 = 220;
const RING: f32 = 80.0;
/// Radius of a labelled note; hours outside both materials get [`SMALL_DOT`].
pub const NOTE_DOT: f32 = 13.0;
pub const SMALL_DOT: f32 = 3.0;
/// Outside labels sit this much further out than their dot.
const OUTSIDE_LABEL: f32 = 15.0;
const LABEL_W: f32 = 26.0;
const LABEL_H: f32 = 18.0;

/// The suggestion laid over the current material.
pub struct Comparison {
    pub title: String,
    /// Hovered or opened through Claims. At rest the first suggestion with
    /// fixed notes is outlined faintly and its added notes stay unmarked.
    pub picked: bool,
}

pub struct NoteClockFace {
    pub clock: NoteClock,
    pub title: String,
    pub comparison: Option<Comparison>,
    /// Text for a picked suggestion that has no notes to outline.
    unplaced: Option<String>,
}

/// The face to draw, or `None` when the Graph reading applies: it is chosen in
/// settings, or the current material has no fixed pitch-class set.
pub fn note_clock_face(ui: &UiState) -> Option<NoteClockFace> {
    if ui.app_settings.stage.related.reading != RelatedReading::NoteClock {
        return None;
    }
    let current = ui.stage.keyed_material()?;
    let mut face = NoteClockFace {
        clock: NoteClock::of(&current)?,
        title: current.label()?,
        comparison: None,
        unplaced: None,
    };
    if let Some(key) = ui.candidate_key() {
        face.compare(&key, true)
    } else if let Some(id) = picked_suggestion(ui, &current) {
        match ui.stage.keyed_at_root(id.clone()) {
            Some(keyed) => face.compare(&keyed, true),
            None => {
                let name = id.split_once(':').map_or(id.as_str(), |(_, name)| name);
                face.unplaced = Some(format!("{name} has no fixed set of notes"));
            },
        }
    } else if let Some(keyed) = ui
        .stage
        .related_material_configured(
            &ui.practice_history,
            &ui.app_settings.stage.related,
            RELATED_LIMIT,
        )
        .iter()
        .find_map(|item| ui.stage.keyed_related(item.target))
    {
        face.compare(&keyed, false);
    }
    Some(face)
}

/// The hovered row, else the other end of a relation opened from here.
fn picked_suggestion(ui: &UiState, current: &KeyedCatalogRef) -> Option<String> {
    if let Some(target) = ui.related_hover {
        return Some(ui.stage.related_target_id(target));
    }
    let (from, to) = ui.personal_link_pair.as_ref()?;
    if *from == current.formula_id {
        Some(to.clone())
    } else if *to == current.formula_id {
        Some(from.clone())
    } else {
        None
    }
}

impl NoteClockFace {
    fn compare(&mut self, keyed: &KeyedCatalogRef, picked: bool) {
        self.clock.compared = keyed.pitch_classes();
        self.comparison = self.clock.compared.is_some().then(|| Comparison {
            title: keyed.label().unwrap_or_else(|| keyed.formula_id.clone()),
            picked,
        });
    }

    /// What an hour is drawn as. Added notes are marked only for a picked
    /// suggestion.
    pub fn role(&self, pitch: PitchClass) -> NoteRole {
        match self.clock.role(pitch) {
            NoteRole::Added if !self.comparison.as_ref().is_some_and(|c| c.picked) => {
                NoteRole::Outside
            },
            role => role,
        }
    }

    fn material_line(&self) -> String {
        format!("{}: {}", self.title, self.names(&self.clock.material))
    }

    fn comparison_line(&self) -> String {
        let Some(comparison) = &self.comparison else {
            return self.unplaced.clone().unwrap_or_default();
        };
        let (shared, added) = (self.clock.shared(), self.clock.added());
        let mut parts = Vec::new();
        if !added.is_empty() {
            parts.push(format!("adds {}", self.names(&added)));
        }
        if !shared.is_empty() {
            parts.push(format!("shares {}", self.names(&shared)));
        }
        format!("{}: {}", comparison.title, parts.join(", "))
    }

    /// The accessible reading: both materials and their note names.
    pub fn description(&self) -> String {
        let comparison = self.comparison_line();
        let mut label = format!("Note clock. {}.", self.material_line());
        if !comparison.is_empty() {
            label.push_str(&format!(" {comparison}."));
        }
        label
    }

    fn names(&self, notes: &std::collections::BTreeSet<PitchClass>) -> String {
        rising_from(self.clock.root, notes)
            .into_iter()
            .map(note_name)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// The centre of a pitch class's dot on the face.
pub fn dot_center(pitch: PitchClass) -> (f32, f32) {
    at_radius(pitch, RING)
}

fn at_radius(pitch: PitchClass, radius: f32) -> (f32, f32) {
    let (x, y) = position(pitch);
    let center = FACE as f32 / 2.0;
    (center + x * radius, center + y * radius)
}

fn note_name(pitch: PitchClass) -> String {
    let pitch = Pitch::from_midi(60 + i32::from(pitch.value()), Spelling::Sharps);
    format!("{}{}", pitch.name, pitch.accidental)
}

pub(super) fn view(face: &NoteClockFace) -> UiChild {
    let labels: Vec<UiChild> = clockwise()
        .into_iter()
        .map(|pitch| {
            let role = face.role(pitch);
            let (class, (x, y)) = match role {
                NoteRole::Root | NoteRole::Material => {
                    ("note-clock-label note-clock-in", dot_center(pitch))
                },
                NoteRole::Added => ("note-clock-label note-clock-added", dot_center(pitch)),
                NoteRole::Outside => (
                    "note-clock-label note-clock-outside",
                    at_radius(pitch, RING + OUTSIDE_LABEL),
                ),
            };
            Box::new(el("div", text(note_name(pitch))).attr("class", class).attr(
                "style",
                format!(
                    "left:{:.1}px;top:{:.1}px;width:{LABEL_W}px;height:{LABEL_H}px",
                    x - LABEL_W / 2.0,
                    y - LABEL_H / 2.0
                ),
            )) as UiChild
        })
        .collect();
    Box::new(
        el(
            "div",
            (
                el(
                    "div",
                    (
                        custom_leaf::<UiState, ()>(NEIGHBORHOOD_LEAF_KEY, FACE, FACE),
                        el("div", labels)
                            .attr("class", "note-clock-labels")
                            .attr("aria-hidden", "true"),
                    ),
                )
                .attr("class", "note-clock-face")
                .attr("role", "img")
                .attr("aria-label", face.description())
                .attr("style", format!("width:{FACE}px;height:{FACE}px")),
                el("div", text(face.material_line())).attr("class", "note-clock-material"),
                el("div", text(face.comparison_line())).attr("class", "note-clock-comparison"),
            ),
        )
        .attr("class", "note-clock")
        .attr("style", format!("width:{FACE}px")),
    )
}

#[cfg(test)]
mod tests;
