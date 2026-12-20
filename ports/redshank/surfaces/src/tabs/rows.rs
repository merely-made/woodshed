use crate::{
    CompactCommand, Face, FullView, MenuTarget, NoteKind, NoteSummary, NoteSummaryBody,
    RedshankSurfaceState, VoiceNotePreview, format_time,
};
use cambium::{button, button_with, el, text};
use redshank_model::NotePrivacy;

fn more_dots() -> FullView {
    let dots: Vec<FullView> = (0..3)
        .map(|_| Box::new(el("span", text("")).attr("class", "rs-more-dot")) as FullView)
        .collect();
    Box::new(el("span", dots).attr("class", "rs-more-dots"))
}

pub fn micro(value: impl Into<String>) -> FullView {
    Box::new(el("span", text(value.into())).attr("class", "rs-micro"))
}

pub fn badge(value: impl Into<String>) -> FullView {
    Box::new(el("span", text(value.into())).attr("class", "rs-badge"))
}

pub fn kbd(value: impl Into<String>) -> FullView {
    Box::new(el("span", text(value.into())).attr("class", "rs-kbd"))
}

pub fn face(face: &Face, extra: &str) -> FullView {
    let class = if extra.is_empty() {
        "rs-face".to_owned()
    } else {
        format!("rs-face {extra}")
    };
    match face {
        Face::Artwork(url) => Box::new(
            el("span", text(""))
                .attr("class", class)
                .attr("data-artwork", url.clone()),
        ),
        Face::Tag(tag) => Box::new(el("span", text(tag.clone())).attr("class", class)),
    }
}

pub fn section_head(word: &str, summary: impl Into<String>) -> FullView {
    Box::new(
        el("div", (micro(word.to_owned()), micro(summary.into()))).attr("class", "rs-section-head"),
    )
}

pub fn action(
    label: impl Into<String>,
    aria: impl Into<String>,
    class: &'static str,
    command: CompactCommand,
) -> FullView {
    let aria = aria.into();
    Box::new(
        button(label.into(), move |state: &mut RedshankSurfaceState, _| {
            state.request(command.clone());
        })
        .attr("class", class)
        .attr("aria-label", aria),
    )
}

pub fn inert(label: impl Into<String>, aria: impl Into<String>, class: &'static str) -> FullView {
    Box::new(
        button(label.into(), |_: &mut RedshankSurfaceState, _| {})
            .attr("class", class)
            .attr("aria-label", aria.into())
            .attr("aria-disabled", "true")
            .attr("tabindex", "-1"),
    )
}

pub fn empty_row(message: &str) -> FullView {
    Box::new(el("p", text(message.to_owned())).attr("class", "rs-row rs-empty"))
}

pub fn bar(fraction: f32, dim: bool, class: &'static str) -> FullView {
    let width = (fraction * 100.0).clamp(0.0, 100.0);
    let fill = el("span", text(""))
        .attr(
            "class",
            if dim {
                "rs-bar-fill rs-bar-done"
            } else {
                "rs-bar-fill"
            },
        )
        .attr("style", format!("width:{width:.0}%"));
    Box::new(el("div", fill).attr("class", class))
}

pub fn note_mix(notes: &[NoteSummary]) -> String {
    let voice = notes
        .iter()
        .filter(|note| note.kind() == NoteKind::Voice)
        .count();
    format!("{} text · {voice} voice", notes.len() - voice)
}

fn voice_status(duration_ms: u64, preview: &VoiceNotePreview) -> String {
    let duration = format_time(duration_ms);
    match preview {
        VoiceNotePreview::Idle => format!("{duration} · your voice"),
        VoiceNotePreview::Loading => format!("{duration} · loading"),
        VoiceNotePreview::Playing { position_ms } => {
            format!("{} / {duration}", format_time(*position_ms))
        },
        VoiceNotePreview::Ended => format!("{duration} · finished"),
        VoiceNotePreview::Unavailable(message) => format!("{duration} · {message}"),
    }
}

fn voice_bars() -> FullView {
    const HEIGHTS: [u32; 9] = [6, 12, 9, 16, 7, 11, 5, 13, 8];
    let bars: Vec<FullView> = HEIGHTS
        .iter()
        .map(|height| {
            Box::new(
                el("span", text(""))
                    .attr("class", "rs-voice-bar")
                    .attr("style", format!("height:{height}px")),
            ) as FullView
        })
        .collect();
    Box::new(el("span", bars).attr("class", "rs-voice-bars"))
}

fn preview_control(id: &redshank_model::AnnotationId, preview: &VoiceNotePreview) -> FullView {
    let id = id.clone();
    let (label, command) = match preview {
        VoiceNotePreview::Idle => ("Play", CompactCommand::PlayVoiceNote(id)),
        VoiceNotePreview::Loading | VoiceNotePreview::Playing { .. } => {
            ("Stop", CompactCommand::StopVoiceNote(id))
        },
        VoiceNotePreview::Ended => ("Replay", CompactCommand::PlayVoiceNote(id)),
        VoiceNotePreview::Unavailable(_) => ("Retry", CompactCommand::PlayVoiceNote(id)),
    };
    action(
        label,
        format!("{label} voice note"),
        "rs-note-preview",
        command,
    )
}

pub fn note_body(note: &NoteSummary) -> FullView {
    match &note.body {
        NoteSummaryBody::Text(body) => {
            Box::new(el("span", text(body.clone())).attr("class", "rs-note-text"))
        },
        NoteSummaryBody::Voice {
            duration_ms,
            preview,
        } => Box::new(
            el(
                "span",
                (
                    preview_control(&note.id, preview),
                    voice_bars(),
                    el("span", text(voice_status(*duration_ms, preview)))
                        .attr("class", "rs-note-voice-time"),
                ),
            )
            .attr("class", "rs-note-voice"),
        ),
    }
}

pub fn note_anchor(note: &NoteSummary) -> FullView {
    Box::new(
        el(
            "span",
            (
                micro(note.kind().micro_word()),
                el("span", text(format_time(note.offset_ms))).attr("class", "rs-note-time"),
            ),
        )
        .attr("class", "rs-note-anchor"),
    )
}

pub fn overflow(
    state: &RedshankSurfaceState,
    target: MenuTarget,
    subject: &str,
    actions: Vec<FullView>,
) -> FullView {
    let open = state.menu_is_open(&target);
    let next = (!open).then_some(target);
    let trigger = Box::new(
        button_with(more_dots(), move |state: &mut RedshankSurfaceState, _| {
            state.request(CompactCommand::ToggleMenu(next.clone()));
        })
        .attr("class", "rs-row-more")
        .attr("aria-label", format!("More actions for {subject}"))
        .attr("aria-haspopup", "menu")
        .attr("aria-expanded", if open { "true" } else { "false" }),
    ) as FullView;
    let menu = open.then(|| {
        el("span", actions)
            .attr("class", "rs-row-actions")
            .attr("role", "menu")
            .attr("aria-label", format!("Actions for {subject}"))
    });
    Box::new(el("span", (trigger, menu)).attr("class", "rs-row-menu"))
}

pub fn note_actions(state: &RedshankSurfaceState, note: &NoteSummary) -> FullView {
    let at = format_time(note.offset_ms);
    let open_at = action(
        format!("Open at {at}"),
        format!("Open note at {at}"),
        "rs-note-open",
        CompactCommand::OpenNote(note.id.clone()),
    );
    let identity = state.note_identity(&note.id);
    let alignment = state.note_alignments.get(&note.id).map(|alignment| {
        use crate::NoteAlignment;
        match alignment {
            NoteAlignment::Unavailable(reason) => {
                Box::new(el("span", text(reason.clone())).attr("class", "rs-note-alignment"))
                    as FullView
            },
            NoteAlignment::Download => action(
                "Download to realign",
                "Download to realign this note",
                "rs-note-open",
                CompactCommand::CacheItem(note.item_id.clone()),
            ),
            NoteAlignment::Ready => action(
                "Realign",
                format!("Realign note at {at}"),
                "rs-note-open",
                CompactCommand::RealignNote(note.id.clone()),
            ),
            NoteAlignment::Running => {
                Box::new(el("span", text("Searching downloaded audio...")).attr("role", "status"))
            },
            NoteAlignment::Aligned {
                position_ms,
                score_per_mille,
            } => action(
                format!(
                    "Open aligned estimate {} (score {:.1}%)",
                    format_time(*position_ms),
                    f32::from(*score_per_mille) / 10.0
                ),
                format!("Open aligned estimate for note at {at}"),
                "rs-note-open",
                CompactCommand::OpenAlignedNote(note.id.clone()),
            ),
        }
    });
    let warning = (identity != redshank_model::RepresentationIdentity::Same).then(|| {
        let message = match identity {
            redshank_model::RepresentationIdentity::Different => "This copy differs.",
            _ => "Couldn't verify this copy.",
        };
        el(
            "span",
            (
                el("span", text(message)).attr("role", "status"),
                action(
                    "Open at approximate time",
                    format!("Open note at approximate time {at}"),
                    "rs-note-open",
                    CompactCommand::OpenNoteApproximately(note.id.clone()),
                ),
            ),
        )
        .attr("class", "rs-note-identity")
    });
    let mut actions = Vec::new();
    if note.kind() == NoteKind::Text && state.note_row_actions == crate::NoteRowActions::Full {
        actions.push(action(
            "Edit",
            format!("Edit note at {at}"),
            "rs-row-action",
            CompactCommand::BeginEditNote(note.id.clone()),
        ));
    }
    if state.note_clip_export_available && !note.private {
        actions.push(action(
            "Export note clip",
            format!("Export note clip at {at}"),
            "rs-row-action",
            CompactCommand::ExportNoteClip(note.id.clone()),
        ));
    }
    let (privacy_label, privacy) = if note.private {
        ("Make shareable", NotePrivacy::Shareable)
    } else {
        ("Make private", NotePrivacy::Private)
    };
    actions.push(action(
        privacy_label,
        format!("{privacy_label}: note at {at}"),
        "rs-row-action",
        CompactCommand::SetNotePrivacy {
            id: note.id.clone(),
            privacy,
        },
    ));
    if state.note_row_actions == crate::NoteRowActions::Full {
        actions.push(action(
            "Delete",
            format!("Delete note at {at}"),
            "rs-row-action",
            CompactCommand::DeleteNote(note.id.clone()),
        ));
    }
    let menu = overflow(
        state,
        MenuTarget::Note(note.id.clone()),
        &format!("note at {at}"),
        actions,
    );
    Box::new(el("span", (open_at, warning, alignment, menu)).attr("class", "rs-row-tail"))
}

pub fn note_row(state: &RedshankSurfaceState, note: &NoteSummary) -> FullView {
    Box::new(
        el(
            "div",
            (
                el("div", (note_anchor(note), note_body(note))).attr("class", "rs-note-heading"),
                note_actions(state, note),
            ),
        )
        .attr("class", "rs-row rs-note-row"),
    )
}

pub fn pin_mark(pinned: bool) -> Option<FullView> {
    pinned.then(|| {
        Box::new(
            el("span", text(""))
                .attr("class", "rs-pin-mark")
                .attr("aria-label", "Pinned"),
        ) as FullView
    })
}
