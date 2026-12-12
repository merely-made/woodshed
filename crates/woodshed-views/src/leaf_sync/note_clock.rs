//! Paints the Related note clock (`stage::note_clock`) in the theme's colours.

use std::hash::{Hash, Hasher};

use sprigging::{ColorF, Leaf, PaintCx, Path, Size, SizeHint, round_stroke};
use tinct::Srgb;
use woodshed_core::note_clock::{NoteRole, clockwise, outline};
use woodshedding::pitch::PitchClass;

use crate::stage::UiState;
use crate::stage::note_clock::{FACE, NOTE_DOT, NoteClockFace, SMALL_DOT, dot_center};

fn ink(color: Srgb, alpha: f32) -> ColorF {
    ColorF {
        r: f32::from(color.r) / 255.0,
        g: f32::from(color.g) / 255.0,
        b: f32::from(color.b) / 255.0,
        a: alpha,
    }
}

pub(super) struct NoteClockLeaf {
    roles: [(PitchClass, NoteRole); 12],
    material: Vec<(f32, f32)>,
    /// The suggestion's outline, and whether it is picked or resting.
    compared: Option<(Vec<(f32, f32)>, bool)>,
    palette: tinct::Palette,
}

impl NoteClockLeaf {
    pub(super) fn new(face: &NoteClockFace, ui: &UiState) -> Self {
        let points = |notes| outline(notes).into_iter().map(dot_center).collect();
        Self {
            roles: clockwise().map(|pitch| (pitch, face.role(pitch))),
            material: points(&face.clock.material),
            compared: face
                .clock
                .compared
                .as_ref()
                .zip(face.comparison.as_ref())
                .map(|(notes, comparison)| (points(notes), comparison.picked)),
            palette: ui.appearance.resolve(&ui.app_settings.appearance).palette,
        }
    }

    /// Everything the paint reads, for the sync's rebuild signature.
    pub(super) fn hash_into(&self, state: &mut impl Hasher) {
        self.roles.hash(state);
        for (x, y) in self
            .material
            .iter()
            .chain(self.compared.iter().flat_map(|(points, _)| points))
        {
            x.to_bits().hash(state);
            y.to_bits().hash(state);
        }
        self.compared.as_ref().map(|(_, picked)| picked).hash(state);
        for color in [
            self.palette.primary,
            self.palette.secondary,
            self.palette.tertiary,
            self.palette.surface_2,
            self.palette.text_dim,
            self.palette.text_header,
        ] {
            [color.r, color.g, color.b, color.a].hash(state);
        }
    }
}

fn closed(points: &[(f32, f32)]) -> sprigging::PathData {
    let mut path = Path::new();
    for (index, &(x, y)) in points.iter().enumerate() {
        path = if index == 0 {
            path.move_to(x, y)
        } else {
            path.line_to(x, y)
        };
    }
    path.close().build()
}

impl Leaf for NoteClockLeaf {
    fn measure(&mut self, _known: SizeHint, _available: SizeHint) -> Size {
        Size {
            width: FACE as f32,
            height: FACE as f32,
        }
    }

    fn paint(&mut self, cx: &mut PaintCx<'_>) {
        let p = &self.palette;
        let center = FACE as f32 / 2.0;
        let (_, top) = dot_center(PitchClass::new(0));
        cx.stroke_path(
            Path::circle(center, center, center - top),
            round_stroke(ink(p.text_dim, 0.22), 1.0),
        );
        cx.fill_path(closed(&self.material), ink(p.primary, 0.28));
        cx.stroke_path(
            closed(&self.material),
            round_stroke(ink(p.primary, 0.9), 1.5),
        );
        if let Some((points, picked)) = &self.compared {
            let (alpha, width) = if *picked { (1.0, 2.0) } else { (0.35, 1.0) };
            cx.stroke_path(closed(points), round_stroke(ink(p.tertiary, alpha), width));
        }
        for (pitch, role) in self.roles {
            let (x, y) = dot_center(pitch);
            match role {
                NoteRole::Outside => {
                    cx.fill_path(Path::circle(x, y, SMALL_DOT), ink(p.text_dim, 0.55));
                },
                // Hollow as well as differently coloured, so added notes read
                // without relying on hue.
                NoteRole::Added => {
                    cx.fill_path(Path::circle(x, y, NOTE_DOT), ink(p.surface_2, 1.0));
                    cx.stroke_path(
                        Path::circle(x, y, NOTE_DOT - 1.0),
                        round_stroke(ink(p.secondary, 1.0), 2.0),
                    );
                },
                NoteRole::Root | NoteRole::Material => {
                    cx.fill_path(Path::circle(x, y, NOTE_DOT), ink(p.primary, 1.0));
                    if role == NoteRole::Root {
                        cx.stroke_path(
                            Path::circle(x, y, NOTE_DOT + 3.0),
                            round_stroke(ink(p.text_header, 1.0), 2.0),
                        );
                    }
                },
            }
        }
    }

    fn paint_dirty(&self) -> bool {
        false
    }
}
