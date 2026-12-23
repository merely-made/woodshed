use super::*;
use crate::tabs::tests_support::playing;
use crate::tabs::tests_support::{act, click, commands, markup, open_menu, runner};
use crate::{Face, NoteSummaryBody, SourceKind, TextCapture, VoiceNotePreview};
use redshank_model::{AnnotationId, CaptureAnchor};

fn item(id: &str, title: &str) -> ItemRow {
    ItemRow {
        id: ItemId(id.into()),
        title: title.into(),
        feed_url: None,
        feed_title: None,
        face: Face::Tag("m4a".into()),
        source: SourceKind::Local,
        duration_ms: Some(120_000),
        position_ms: 80_400,
        completed: false,
        published: None,
        cached_bytes: None,
        note_count: 0,
        unavailable: None,
        pinned: false,
        representation: None,
    }
}

fn queued() -> RedshankSurfaceState {
    let mut state = RedshankSurfaceState {
        compact: playing(),
        ..Default::default()
    };
    state.items.push(item("episode-42", "Wetland"));
    state.items.push(ItemRow {
        source: SourceKind::Cloud,
        position_ms: 0,
        ..item("second", "Episode 214")
    });
    state.queue = vec![ItemId("episode-42".into()), ItemId("second".into())];
    state
}

#[test]
fn transcript_tracks_position_and_requests_seek_without_inserting_markup() {
    let mut state = queued();
    let now = state.compact.now_playing.as_mut().unwrap();
    now.position_ms = 1500;
    let source = "WEBVTT\n\n00:01.000 --> 00:03.000\n<b>Bird</b> &lt;script&gt;";
    state.transcript = Some((
        now.item_id.clone(),
        redshank_model::SavedTranscript {
            resource: Default::default(),
            final_url: "https://example.test/words.vtt".into(),
            retrieved_at_ms: 0,
            source: source.into(),
        },
        timed_text::parse(source).unwrap(),
    ));
    let mut runner = runner(state, panel);
    let html = markup_of(&runner);
    assert!(html.contains("aria-current=\"true\""));
    assert!(!html.contains("<script>"));
    click(&mut runner, "Seek transcript to 0:01: Bird <script>");
    assert_eq!(commands(&mut runner), [CompactCommand::Seek(1000)]);
}

#[test]
fn queue_rows_carry_badge_listened_width_and_the_active_ring() {
    let markup = markup(queued(), panel);
    assert!(markup.contains("rs-row-active"));
    assert!(markup.contains(">LOCAL<"));
    assert!(markup.contains(">CLOUD<"));
    assert!(markup.contains("width:67%"));
    assert!(markup.contains("2 · 2m"));
}

#[test]
fn empty_queue_and_notes_show_quiet_rows() {
    let markup = markup(RedshankSurfaceState::default(), panel);
    assert!(markup.contains("Your queue is empty."));
    assert!(markup.contains("No notes for this episode yet."));
}

#[test]
fn queue_rows_select_and_reorder() {
    let mut runner = runner(queued(), panel);
    open_menu(&mut runner, "Wetland");
    click(&mut runner, "Move Wetland up");
    assert!(commands(&mut runner).is_empty());
    click(&mut runner, "Move Wetland down");
    click(&mut runner, "Select Wetland");
    assert_eq!(
        commands(&mut runner),
        [
            CompactCommand::MoveQueue { from: 0, to: 1 },
            CompactCommand::SelectItem(ItemId("episode-42".into())),
        ]
    );
}

#[test]
fn queue_row_offers_download_then_removal() {
    let mut runner = runner(queued(), panel);
    open_menu(&mut runner, "Wetland");
    click(&mut runner, "Download Wetland for offline listening");
    assert_eq!(
        commands(&mut runner),
        [CompactCommand::CacheItem(ItemId("episode-42".into()))]
    );
    runner.update(|state| state.items[0].cached_bytes = Some(1024));
    click(&mut runner, "Remove offline download for Wetland");
    assert_eq!(
        commands(&mut runner),
        [CompactCommand::RemoveCachedItem(ItemId(
            "episode-42".into()
        ))]
    );
}

fn with_notes() -> RedshankSurfaceState {
    let mut state = queued();
    state.notes.push(NoteSummary {
        id: AnnotationId("text-one".into()),
        item_id: ItemId("episode-42".into()),
        offset_ms: 46_000,
        end_offset_ms: None,
        body: NoteSummaryBody::Text("so worried I can't speak".into()),
        private: true,
    });
    state.notes.push(NoteSummary {
        id: AnnotationId("voice-one".into()),
        item_id: ItemId("episode-42".into()),
        offset_ms: 76_000,
        end_offset_ms: None,
        body: NoteSummaryBody::Voice {
            duration_ms: 6_000,
            preview: VoiceNotePreview::Idle,
        },
        private: true,
    });
    state
}

#[test]
fn note_rows_show_type_word_anchor_and_open_at() {
    let markup = markup(with_notes(), panel);
    assert!(markup.contains(">TEXT<"));
    assert!(markup.contains(">VOICE<"));
    assert!(markup.contains("Open at 0:46"));
    assert!(markup.contains("0:06 · your voice"));
    assert!(markup.contains("NOTES · WETLAND"));
    assert!(markup.contains("1 text · 1 voice"));
}

#[test]
fn note_rows_open_edit_delete_and_play() {
    let mut runner = runner(with_notes(), panel);
    open_menu(&mut runner, "note at 0:46");
    click(&mut runner, "Open note at 0:46");
    click(&mut runner, "Edit note at 0:46");
    click(&mut runner, "Delete note at 0:46");
    click(&mut runner, "Play voice note");
    assert_eq!(
        commands(&mut runner),
        [
            CompactCommand::OpenNote(AnnotationId("text-one".into())),
            CompactCommand::BeginEditNote(AnnotationId("text-one".into())),
            CompactCommand::DeleteNote(AnnotationId("text-one".into())),
            CompactCommand::PlayVoiceNote(AnnotationId("voice-one".into())),
        ]
    );
}

#[test]
fn privacy_only_note_menu_keeps_privacy_without_edit_or_delete() {
    let mut state = with_notes();
    state.note_row_actions = crate::NoteRowActions::PrivacyOnly;
    let mut runner = runner(state, panel);
    open_menu(&mut runner, "note at 0:46");
    let html = markup_of(&runner);
    assert!(html.contains("Make shareable: note at 0:46"));
    assert!(!html.contains("Edit note at 0:46"));
    assert!(!html.contains("Delete note at 0:46"));
    click(&mut runner, "Make shareable: note at 0:46");
    assert_eq!(
        commands(&mut runner),
        [CompactCommand::SetNotePrivacy {
            id: AnnotationId("text-one".into()),
            privacy: redshank_model::NotePrivacy::Shareable,
        }]
    );
}

#[test]
fn playing_voice_note_reports_progress_and_stops() {
    let mut state = with_notes();
    state.notes[1].body = NoteSummaryBody::Voice {
        duration_ms: 6_000,
        preview: VoiceNotePreview::Playing { position_ms: 2_000 },
    };
    let mut runner = runner(state, panel);
    assert!(markup_of(&runner).contains("0:02 / 0:06"));
    click(&mut runner, "Stop voice note");
    assert_eq!(
        commands(&mut runner),
        [CompactCommand::StopVoiceNote(AnnotationId(
            "voice-one".into()
        ))]
    );
}

fn markup_of(runner: &crate::tabs::tests_support::Runner) -> String {
    runner.dom().borrow().outer_html(runner.root())
}

fn capture_state(end_offset_ms: Option<u64>) -> RedshankSurfaceState {
    let mut state = queued();
    state.text_capture = Some(TextCapture {
        anchor: CaptureAnchor {
            fingerprint: None,
            item_id: ItemId("episode-42".into()),
            offset_ms: 62_000,
            end_offset_ms,
            pressed_offset_ms: None,
            representation: redshank_model::RepresentationReceipt {
                complete_digest: Some("blake3:frozen".into()),
                ..Default::default()
            },
        },
        draft: String::new(),
        end_offset_ms,
    });
    state.set_text_draft("typed after capture");
    state
}

#[test]
fn editor_is_hidden_until_capture_then_saves_the_frozen_anchor() {
    let hidden = markup(queued(), panel);
    assert!(!hidden.contains("<textarea") && !hidden.contains(r#"role="textbox""#));
    let mut runner = runner(capture_state(None), panel);
    assert!(
        markup_of(&runner).contains(r#"role="textbox""#),
        "the editor is Cambium's app-owned textbox"
    );
    assert!(markup_of(&runner).contains("Note for Wetland at 1:02"));
    click(&mut runner, "Save text note");
    let saved = commands(&mut runner);
    assert!(matches!(
        &saved[0],
        CompactCommand::SaveTextNote { plain_text, anchor }
            if plain_text == "typed after capture"
                && anchor.representation.complete_digest.as_deref() == Some("blake3:frozen")
    ));
}

#[test]
fn span_capture_saves_a_span_note() {
    let mut runner = runner(capture_state(Some(90_000)), panel);
    assert!(markup_of(&runner).contains("1:02 → 1:30"));
    click(&mut runner, "Save text note");
    assert!(matches!(
        &commands(&mut runner)[0],
        CompactCommand::SaveSpanNote { end_offset_ms, .. } if *end_offset_ms == 90_000
    ));
}

#[test]
fn the_overflow_menu_opens_one_row_at_a_time() {
    let mut runner = runner(queued(), panel);
    assert!(!markup_of(&runner).contains("Move Wetland up"));
    let opened = act(&mut runner, "More actions for Wetland");
    assert_eq!(
        opened,
        [CompactCommand::ToggleMenu(Some(crate::MenuTarget::Queue(
            ItemId("episode-42".into())
        )))]
    );
    let markup = markup_of(&runner);
    assert!(markup.contains("Move Wetland up"));
    assert!(markup.contains("aria-haspopup=\"menu\""));
    assert!(markup.contains("aria-expanded=\"true\""));
    act(&mut runner, "More actions for Episode 214");
    let markup = markup_of(&runner);
    assert!(!markup.contains("Move Wetland up"));
    assert!(markup.contains("Move Episode 214 up"));
    assert_eq!(markup.matches("role=\"menu\"").count(), 1);
    let shut = act(&mut runner, "More actions for Episode 214");
    assert_eq!(shut, [CompactCommand::ToggleMenu(None)]);
    assert!(!markup_of(&runner).contains("role=\"menu\""));
}

#[test]
fn note_body_has_a_separate_wrapping_actions_row() {
    let markup = markup(with_notes(), panel);
    let row = markup.find("rs-row rs-note-row").expect("note row");
    let heading = markup[row..].find("rs-note-heading").unwrap() + row;
    let body = markup[heading..].find("rs-note-text").unwrap() + heading;
    let tail = markup[body..].find("rs-row-tail").unwrap() + body;
    assert!(
        markup[body..tail].contains("</div>"),
        "the body heading closes before actions"
    );
    assert!(markup[body..tail].contains("so worried I can't speak"));
}

#[test]
fn long_note_wraps_inside_narrow_listen_panel() {
    use genet_livery::{
        Device, InteractionStates, StyleSet, TextSystem, layout_with_text_system,
        resolve_styles,
    };
    use layout_dom_api::{LayoutDom, LocalName, Namespace};

    let mut state = with_notes();
    state.listen_pane = ListenPane::Notes;
    state.notes.truncate(1);
    state.notes[0].body = NoteSummaryBody::Text(
        "The redshank returns to the shoreline at low tide, where the stones hold a long account of changing weather and water. ".repeat(4),
    );
    let runner = runner(state, panel);
    let handle = runner.dom();
    let dom = handle.borrow();
    let mut nodes = vec![dom.document()];
    let mut text = None;
    while let Some(node) = nodes.pop() {
        if dom.attribute(node, &Namespace::default(), &LocalName::from("class"))
            == Some("rs-note-text")
        {
            text = Some(node);
        }
        nodes.extend(dom.dom_children(node));
    }
    let text = text.expect("note text");
    let sheet = crate::theme::sheet();
    let styles = resolve_styles(
        &*dom,
        &StyleSet::cambium(&[&sheet]),
        &Device::screen(511.0, 502.0),
        &InteractionStates::default(),
    );
    let mut text_system = TextSystem::new();
    let (_, fragments) = layout_with_text_system(
        &*dom,
        &styles,
        511.0,
        502.0,
        Device::screen(511.0, 502.0).viewport_sizes,
        &mut text_system,
        &std::collections::HashMap::new(),
    )
    .expect("note layout");
    let fragment = fragments.get(text).expect("note text fragment");
    assert!(fragment.width < 511.0, "note must fit panel: {fragment:?}");
    let lines = fragments
        .inline_scroll_bounds(text)
        .expect("note line bounds");
    assert!(lines.height > 30.0, "long note must wrap: {lines:?}");
}

#[test]
fn the_note_menu_flips_privacy_per_note() {
    let mut runner = runner(with_notes(), panel);
    act(&mut runner, "More actions for note at 0:46");
    assert!(markup_of(&runner).contains("Make shareable: note at 0:46"));
    assert_eq!(
        act(&mut runner, "Make shareable: note at 0:46"),
        [CompactCommand::SetNotePrivacy {
            id: AnnotationId("text-one".into()),
            privacy: redshank_model::NotePrivacy::Shareable,
        }]
    );
    let mut shareable = with_notes();
    shareable.notes[0].private = false;
    let mut reversed = crate::tabs::tests_support::runner(shareable, panel);
    act(&mut reversed, "More actions for note at 0:46");
    assert_eq!(
        act(&mut reversed, "Make private: note at 0:46"),
        [CompactCommand::SetNotePrivacy {
            id: AnnotationId("text-one".into()),
            privacy: redshank_model::NotePrivacy::Private,
        }]
    );
}

#[test]
fn the_phone_segment_counts_both_sections_and_marks_one_off() {
    let mut runner = runner(with_notes(), panel);
    let markup = markup_of(&runner);
    assert!(markup.contains("Listen pane: Up next · 2"));
    assert!(markup.contains("Listen pane: Notes · 2"));
    assert!(markup.contains("rs-listen-notes rs-pane-off"));
    let chosen = act(&mut runner, "Listen pane: Notes · 2");
    assert_eq!(
        chosen,
        [CompactCommand::SelectListenPane(crate::ListenPane::Notes)]
    );
    let markup = markup_of(&runner);
    assert!(markup.contains("rs-listen-queue rs-pane-off"));
    assert!(!markup.contains("rs-listen-notes rs-pane-off"));
}

#[test]
fn a_pinned_queue_row_carries_the_mark() {
    let mut state = queued();
    state.items[0].pinned = true;
    assert!(markup(state, panel).contains("rs-pin-mark"));
}
