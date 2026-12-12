use super::*;
use woodshed_core::{Lens, RelatedTarget};

/// C major triad on the Chord lens.
fn c_major() -> UiState {
    let mut ui = UiState::new();
    ui.stage.root_idx = 3;
    ui.stage.set_lens(Lens::Chords);
    assert!(ui.stage.select_catalog_id("chord:Major"));
    ui
}

fn target(ui: &UiState, id: &str) -> RelatedTarget {
    ui.stage.related_target_for_id(id).unwrap()
}

fn names_with(face: &NoteClockFace, role: NoteRole) -> Vec<String> {
    clockwise()
        .into_iter()
        .filter(|pitch| face.role(*pitch) == role)
        .map(note_name)
        .collect()
}

#[test]
fn the_default_swatch_is_the_current_material_with_a_faint_first_suggestion() {
    let face = note_clock_face(&c_major()).expect("the note clock is the default");
    assert_eq!(face.material_line(), "C Major: C E G");
    assert_eq!(names_with(&face, NoteRole::Root), ["C"]);
    assert_eq!(names_with(&face, NoteRole::Material), ["G", "E"]);
    assert!(!face.comparison.as_ref().expect("a suggestion").picked);
    assert!(names_with(&face, NoteRole::Added).is_empty());
    assert!(
        face.description()
            .starts_with("Note clock. C Major: C E G.")
    );
}

#[test]
fn hovering_a_row_marks_the_notes_it_adds_and_keeps_the_shared_ones() {
    let mut ui = c_major();
    ui.related_hover = Some(target(&ui, "chord:Minor"));
    let face = note_clock_face(&ui).unwrap();
    assert!(face.comparison.as_ref().unwrap().picked);
    assert_eq!(names_with(&face, NoteRole::Added), ["D#"]);
    assert_eq!(names_with(&face, NoteRole::Material), ["G", "E"]);
    assert_eq!(face.comparison_line(), "C Minor: adds D#, shares C G");
    assert!(face.description().contains("adds D#"));
}

#[test]
fn an_opened_relation_outlines_its_other_end_until_a_row_is_hovered() {
    let mut ui = c_major();
    ui.personal_link_pair = Some(("chord:Minor".into(), "chord:Major".into()));
    let face = note_clock_face(&ui).unwrap();
    assert_eq!(face.comparison.as_ref().unwrap().title, "C Minor");
    assert!(face.comparison.unwrap().picked);

    ui.related_hover = Some(target(&ui, "scale:Major"));
    let face = note_clock_face(&ui).unwrap();
    assert_eq!(face.comparison.unwrap().title, "C Major");

    // A pair between two other materials says nothing about this one.
    ui.related_hover = None;
    ui.personal_link_pair = Some(("chord:Minor".into(), "scale:Minor".into()));
    assert!(!note_clock_face(&ui).unwrap().comparison.unwrap().picked);
}

#[test]
fn a_hovered_progression_is_named_rather_than_outlined() {
    let mut ui = c_major();
    ui.related_hover = Some(RelatedTarget::Progression(0));
    let face = note_clock_face(&ui).unwrap();
    assert!(face.comparison.is_none());
    assert!(
        face.comparison_line()
            .ends_with("has no fixed set of notes")
    );
}

#[test]
fn the_graph_reading_and_unpitched_material_have_no_clock() {
    let mut ui = c_major();
    ui.app_settings.stage.related.reading = RelatedReading::Graph;
    assert!(note_clock_face(&ui).is_none());
    ui.app_settings.stage.related.reading = RelatedReading::NoteClock;
    ui.stage.progression_idx = Some(0);
    for lens in [Lens::Progressions, Lens::Exercises] {
        ui.stage.set_lens(lens);
        assert!(note_clock_face(&ui).is_none(), "{lens:?}");
    }
}

#[test]
fn every_label_and_dot_stays_inside_the_face() {
    let face = FACE as f32;
    for pitch in clockwise() {
        let (x, y) = dot_center(pitch);
        assert!((NOTE_DOT..=face - NOTE_DOT).contains(&x));
        assert!((NOTE_DOT..=face - NOTE_DOT).contains(&y));
        let (x, y) = at_radius(pitch, RING + OUTSIDE_LABEL);
        assert!((LABEL_W / 2.0..=face - LABEL_W / 2.0).contains(&x));
        assert!((LABEL_H / 2.0..=face - LABEL_H / 2.0).contains(&y));
    }
}
