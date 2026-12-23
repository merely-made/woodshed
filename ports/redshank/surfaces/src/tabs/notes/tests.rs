use super::*;
use crate::tabs::tests_support::{act, click, commands, markup, playing, runner};
use crate::{Face, ItemRow, NoteSummaryBody, SourceKind};
use redshank_model::{AnnotationId, ItemId};

fn note(id: &str, offset_ms: u64, end_offset_ms: Option<u64>) -> NoteSummary {
    NoteSummary {
        id: AnnotationId(id.into()),
        item_id: ItemId("episode-42".into()),
        offset_ms,
        end_offset_ms,
        body: NoteSummaryBody::Text(format!("note {id}")),
        private: true,
    }
}

fn notes_state() -> RedshankSurfaceState {
    let mut state = RedshankSurfaceState {
        compact: playing(),
        ..Default::default()
    };
    state.items.push(ItemRow {
        id: ItemId("episode-42".into()),
        title: "The Evolution of Teeth".into(),
        feed_url: None,
        feed_title: Some("In Our Time".into()),
        face: Face::Tag("mp3".into()),
        source: SourceKind::Offline,
        duration_ms: Some(2_832_000),
        position_ms: 2_832_000,
        completed: true,
        published: Some("Sep 12".into()),
        cached_bytes: Some(4096),
        note_count: 11,
        unavailable: None,
        pinned: false,
        representation: Some(crate::RepresentationSummary {
            retrieved_at_ms: Some(1_757_635_200_000),
            short_digest: Some("c41f9ab2".into()),
            matches: Some(true),
        }),
    });
    for index in 0..10u64 {
        state.notes.push(note(
            &format!("point-{index}"),
            250_000 + index * 1_000,
            None,
        ));
    }
    state
        .notes
        .push(note("span-one", 1_080_000, Some(1_290_000)));
    state
}

#[test]
fn selected_clip_export_requires_owner_capability_and_a_shareable_note() {
    let id = AnnotationId("selected-note".into());
    for (available, private) in [(false, false), (true, true), (true, false)] {
        let mut state = notes_state();
        let mut selected = note(&id.0, 18_000, None);
        selected.private = private;
        state.notes = vec![selected];
        state.note_clip_export_available = available;
        state.open_menu = Some(crate::MenuTarget::Note(id.clone()));
        let mut view = runner(state, panel);
        let html = view.dom().borrow().outer_html(view.root());
        assert_eq!(html.contains("Export note clip"), available && !private);
        if available && !private {
            click(&mut view, "Export note clip at 0:18");
            assert_eq!(
                commands(&mut view),
                [CompactCommand::ExportNoteClip(id.clone())]
            );
        }
    }
}

#[test]
fn the_header_reads_the_selected_item_facts() {
    let markup = markup(notes_state(), panel);
    assert!(markup.contains("IN OUR TIME · OFFLINE · COMPLETED SEP 12"));
    assert!(markup.contains("The Evolution of Teeth"));
    assert!(markup.contains("Add text note at 47:12"));
}

#[test]
fn the_cluster_chip_counts_its_notes_and_the_list_truncates() {
    let mut state = notes_state();
    state.seed_expanded_clusters();
    let markup = markup(state, panel);
    assert!(markup.contains("CLUSTER · 4:10–4:19 · 10 NOTES"));
    assert!(markup.contains("rs-notes-chip"));
    assert!(markup.contains(">10<"));
    assert!(markup.contains("6 more in this cluster"));
}

#[test]
fn the_strip_places_ticks_and_a_span_wash() {
    let markup = markup(notes_state(), panel);
    assert!(markup.contains("rs-notes-tick"));
    assert!(markup.contains("rs-notes-wash"));
    assert!(markup.contains("span 18:00–21:30"));
    assert!(markup.contains(">47:12<"));
}

#[test]
fn the_span_card_plays_edits_and_deletes() {
    let mut runner = runner(notes_state(), panel);
    assert!(
        runner
            .dom()
            .borrow()
            .outer_html(runner.root())
            .contains("18:00 → 21:30 · 3:30")
    );
    click(&mut runner, "Play span at 18:00");
    click(&mut runner, "Edit span at 18:00");
    click(&mut runner, "Delete span at 18:00");
    assert_eq!(
        commands(&mut runner),
        [
            CompactCommand::PlaySpan(AnnotationId("span-one".into())),
            CompactCommand::BeginEditNote(AnnotationId("span-one".into())),
            CompactCommand::DeleteNote(AnnotationId("span-one".into())),
        ]
    );
}

#[test]
fn unproven_and_different_notes_show_an_explicit_approximate_action() {
    use redshank_model::RepresentationIdentity;
    let id = AnnotationId("span-one".into());
    for (identity, message) in [
        (
            RepresentationIdentity::Unproven,
            "Couldn't verify this copy.",
        ),
        (RepresentationIdentity::Different, "This copy differs."),
    ] {
        let mut state = notes_state();
        state.note_identities.insert(id.clone(), identity);
        let mut runner = runner(state, panel);
        assert!(
            runner
                .dom()
                .borrow()
                .outer_html(runner.root())
                .contains(message)
        );
        click(&mut runner, "Open note at approximate time 18:00");
        assert_eq!(
            commands(&mut runner),
            [CompactCommand::OpenNoteApproximately(id.clone())]
        );
    }
    let mut state = notes_state();
    state
        .note_identities
        .insert(id, RepresentationIdentity::Same);
    assert!(!markup(state, panel).contains("Open note at approximate time 18:00"));
}

#[test]
fn alignment_actions_preserve_note_and_item_identity() {
    use crate::NoteAlignment;
    let id = AnnotationId("alignment-note".into());
    for (alignment, visible_label, accessible_label, expected) in [
        (
            NoteAlignment::Ready,
            ">Realign<",
            "Realign note at 0:18",
            CompactCommand::RealignNote(id.clone()),
        ),
        (
            NoteAlignment::Download,
            "Download to realign",
            "Download to realign this note",
            CompactCommand::CacheItem(ItemId("episode-42".into())),
        ),
        (
            NoteAlignment::Aligned {
                position_ms: 48_000,
                score_per_mille: 975,
            },
            "Open aligned estimate 0:48 (score 97.5%)",
            "Open aligned estimate for note at 0:18",
            CompactCommand::OpenAlignedNote(id.clone()),
        ),
    ] {
        let mut state = notes_state();
        state.notes = vec![note("alignment-note", 18_000, None)];
        state.note_alignments.insert(id.clone(), alignment);
        let mut runner = runner(state, panel);
        let html = runner.dom().borrow().outer_html(runner.root());
        assert!(html.contains(visible_label), "{html}");
        click(&mut runner, accessible_label);
        assert_eq!(commands(&mut runner), [expected]);
    }
}

#[test]
fn running_and_missing_fingerprint_explain_the_state_without_a_realign_action() {
    use crate::NoteAlignment;
    for (alignment, message) in [
        (NoteAlignment::Running, "Searching downloaded audio..."),
        (
            NoteAlignment::Unavailable("This note has no captured audio fingerprint".into()),
            "This note has no captured audio fingerprint",
        ),
    ] {
        let mut state = notes_state();
        state.notes = vec![note("alignment-note", 18_000, None)];
        state
            .note_alignments
            .insert(AnnotationId("alignment-note".into()), alignment);
        let mut runner = runner(state, panel);
        let html = runner.dom().borrow().outer_html(runner.root());
        assert!(html.contains(message), "{html}");
        assert!(!html.contains("Realign note at 0:18"));
        assert!(!html.contains("Download to realign this note"));
        assert!(!html.contains("Open aligned estimate"));
        click(&mut runner, "Open note at approximate time 0:18");
        assert_eq!(
            commands(&mut runner),
            [CompactCommand::OpenNoteApproximately(AnnotationId(
                "alignment-note".into()
            ))]
        );
    }
}

#[test]
fn the_filter_segment_and_export_emit_commands() {
    let mut runner = runner(notes_state(), panel);
    click(&mut runner, "Notes filter: all notes");
    click(&mut runner, "Export annotations as W3C Web Annotation JSON");
    click(&mut runner, "Add text note at 47:12");
    assert_eq!(
        commands(&mut runner),
        [
            CompactCommand::SetNotesFilter(NotesFilter::AllNotes),
            CompactCommand::ExportAnnotations,
            CompactCommand::BeginTextNote,
        ]
    );
}

#[test]
fn the_representation_card_reads_the_projected_receipt() {
    let markup = markup(notes_state(), panel);
    assert!(markup.contains("REPRESENTATION"));
    assert!(markup.contains("Current copy: the copy heard on Sep 12 (c41f9ab2)."));
    assert!(markup.contains("All notes match this copy."));
}

#[test]
fn the_representation_card_says_only_what_the_receipt_supports() {
    let drift = representation_line(&RepresentationSummary {
        retrieved_at_ms: Some(1_757_635_200_000),
        short_digest: Some("c41f9ab2".into()),
        matches: Some(false),
    });
    assert!(drift.contains("differs"));
    let no_digest = representation_line(&RepresentationSummary {
        retrieved_at_ms: Some(1_757_635_200_000),
        short_digest: None,
        matches: None,
    });
    assert!(no_digest.contains("Couldn't verify"));
    let undated = representation_line(&RepresentationSummary {
        retrieved_at_ms: None,
        short_digest: Some("c41f9ab2".into()),
        matches: None,
    });
    assert!(undated.contains("the copy you heard"));
    let mut state = notes_state();
    state.items[0].representation = None;
    assert!(markup(state, panel).contains("Note positions are unverified."));
}

#[test]
fn cluster_collapse_keeps_the_header_and_drops_the_rows() {
    let mut runner = runner(notes_state(), panel);
    let markup = runner.dom().borrow().outer_html(runner.root());
    assert!(markup.contains("CLUSTER"));
    assert!(!markup.contains("note point-0"));
    assert!(markup.contains("expand cluster at 4:10"));
    let opened = act(&mut runner, "expand cluster at 4:10");
    assert_eq!(opened, [CompactCommand::ToggleCluster(250_000)]);
    let markup = runner.dom().borrow().outer_html(runner.root());
    assert!(markup.contains("note point-0"));
    assert!(markup.contains("collapse cluster at 4:10"));
    act(&mut runner, "collapse cluster at 4:10");
    assert!(
        !runner
            .dom()
            .borrow()
            .outer_html(runner.root())
            .contains("note point-0")
    );
}

#[test]
fn the_playhead_cluster_is_the_one_seeded_open() {
    let mut state = notes_state();
    state.notes.push(note("far-one", 900_000, None));
    state.compact.now_playing.as_mut().unwrap().position_ms = 900_000;
    state.seed_expanded_clusters();
    assert_eq!(state.expanded_clusters, vec![900_000]);
    assert!(!state.cluster_expanded(250_000));
}

#[test]
fn an_empty_episode_shows_the_quiet_row() {
    let mut state = notes_state();
    state.notes.clear();
    assert!(markup(state, panel).contains("No notes for this episode yet."));
}
