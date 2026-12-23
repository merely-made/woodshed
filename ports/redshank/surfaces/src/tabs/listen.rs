use super::{controls, rows};
use crate::{
    CompactCommand, FullView, ItemRow, ListenPane, MenuTarget, NoteSummary, RedshankSurfaceState,
    format_span, format_time,
};
use cambium::{TextInput, button, el, lens, text, textarea};
use redshank_model::ItemId;

fn remaining_ms(state: &RedshankSurfaceState) -> u64 {
    state
        .queue
        .iter()
        .filter_map(|id| state.item(id))
        .map(|item| match item.duration_ms {
            Some(duration) if !item.completed => duration.saturating_sub(item.position_ms),
            _ => 0,
        })
        .sum()
}

fn queue_row(state: &RedshankSurfaceState, index: usize, id: &ItemId) -> FullView {
    let item = state.item(id);
    let title = item
        .map(|item| item.title.clone())
        .unwrap_or_else(|| id.0.clone());
    let playing = state
        .compact
        .now_playing
        .as_ref()
        .is_some_and(|now| &now.item_id == id);
    let listened = item.map(ItemRow::listened).unwrap_or(0.0);
    let completed = item.is_some_and(|item| item.completed);
    let source = item.map(|item| item.source).unwrap_or_default();
    let default_face = crate::Face::default();
    let face = item.map(|item| &item.face).unwrap_or(&default_face);

    let select_id = id.clone();
    let select_title = title.clone();
    let title_button = Box::new(
        button(title.clone(), move |state: &mut RedshankSurfaceState, _| {
            state.request(CompactCommand::SelectItem(select_id.clone()));
        })
        .attr("class", "rs-listen-title")
        .attr("aria-label", format!("Select {select_title}")),
    ) as FullView;

    let last = index + 1 == state.queue.len();
    let up_title = title.clone();
    let up = Box::new(
        button("Up", move |state: &mut RedshankSurfaceState, _| {
            if index > 0 {
                state.request(CompactCommand::MoveQueue {
                    from: index,
                    to: index - 1,
                });
            }
        })
        .attr("class", "rs-row-action")
        .attr("aria-label", format!("Move {up_title} up"))
        .attr("aria-disabled", if index == 0 { "true" } else { "false" })
        .attr("tabindex", if index == 0 { "-1" } else { "0" }),
    ) as FullView;
    let down_title = title.clone();
    let down = Box::new(
        button("Down", move |state: &mut RedshankSurfaceState, _| {
            if index + 1 < state.queue.len() {
                state.request(CompactCommand::MoveQueue {
                    from: index,
                    to: index + 1,
                });
            }
        })
        .attr("class", "rs-row-action")
        .attr("aria-label", format!("Move {down_title} down"))
        .attr("aria-disabled", if last { "true" } else { "false" })
        .attr("tabindex", if last { "-1" } else { "0" }),
    ) as FullView;
    let remove = rows::action(
        "Remove",
        format!("Remove {title} from queue"),
        "rs-row-action",
        CompactCommand::Dequeue(id.clone()),
    );
    let offline = if item.is_some_and(|item| item.cached_bytes.is_some()) {
        rows::action(
            "Remove download",
            format!("Remove offline download for {title}"),
            "rs-row-action",
            CompactCommand::RemoveCachedItem(id.clone()),
        )
    } else {
        rows::action(
            "Download",
            format!("Download {title} for offline listening"),
            "rs-row-action",
            CompactCommand::CacheItem(id.clone()),
        )
    };

    let pinned = item.is_some_and(|item| item.pinned);
    Box::new(
        el(
            "div",
            (
                rows::face(face, "rs-listen-face"),
                rows::pin_mark(pinned),
                el(
                    "div",
                    (
                        title_button,
                        rows::bar(listened, completed, "rs-listen-bar"),
                    ),
                )
                .attr("class", "rs-listen-cell"),
                rows::micro(source.badge()),
                rows::overflow(
                    state,
                    MenuTarget::Queue(id.clone()),
                    &title,
                    vec![up, down, remove, offline],
                ),
            ),
        )
        .attr(
            "class",
            if playing {
                "rs-row rs-row-active rs-listen-row"
            } else {
                "rs-row rs-listen-row"
            },
        ),
    )
}

fn capture_label(state: &RedshankSurfaceState, capture: &crate::TextCapture) -> String {
    let title = state
        .item(&capture.anchor.item_id)
        .map(|item| item.title.clone())
        .unwrap_or_else(|| capture.anchor.item_id.0.clone());
    match capture.end_offset_ms {
        Some(end) => format!(
            "Note for {title} at {} → {}",
            format_time(capture.anchor.offset_ms),
            format_time(end)
        ),
        None => format!(
            "Note for {title} at {}",
            format_time(capture.anchor.offset_ms)
        ),
    }
}

fn editor(state: &RedshankSurfaceState) -> Option<FullView> {
    let capture = state.text_capture.as_ref()?;
    let anchor = capture.anchor.clone();
    let end_offset_ms = capture.end_offset_ms;
    let save = Box::new(
        button("Save", move |state: &mut RedshankSurfaceState, _| {
            let plain_text = state.text_editor.text().to_owned();
            if let Some(id) = state.editing_note.clone() {
                state.request(CompactCommand::EditNote { id, plain_text });
            } else if let Some(end_offset_ms) = end_offset_ms {
                state.request(CompactCommand::SaveSpanNote {
                    anchor: anchor.clone(),
                    end_offset_ms,
                    plain_text,
                });
            } else {
                state.request(CompactCommand::SaveTextNote {
                    anchor: anchor.clone(),
                    plain_text,
                });
            }
        })
        .attr("class", "rs-listen-save")
        .attr("aria-label", "Save text note")
        .attr("aria-keyshortcuts", "Control+Enter"),
    ) as FullView;
    let cancel = rows::action(
        "Cancel",
        "Cancel text note",
        "rs-row-action",
        CompactCommand::CancelTextNote,
    );
    let field = Box::new(
        el(
            "div",
            Box::new(lens(
                |input: &mut TextInput| textarea(input),
                |state: &mut RedshankSurfaceState| &mut state.text_editor,
            )) as FullView,
        )
        .attr("id", "redshank-text-editor")
        .attr("class", "rs-listen-editor-field"),
    ) as FullView;
    Some(Box::new(
        el(
            "div",
            (
                el("p", text(capture_label(state, capture)))
                    .attr("aria-label", "Captured note target"),
                field,
                el("div", (save, cancel)).attr("class", "rs-row-actions"),
            ),
        )
        .attr("class", "rs-card rs-listen-editor"),
    ))
}

fn notes_for_item(state: &RedshankSurfaceState) -> Vec<&NoteSummary> {
    match state.selected_item() {
        Some(item) => state
            .notes
            .iter()
            .filter(|note| note.item_id == item.id)
            .collect(),
        None => state.notes.iter().collect(),
    }
}

fn pane_segment(state: &RedshankSurfaceState, queued: usize, notes: usize) -> FullView {
    let options = [
        (format!("Up next · {queued}"), ListenPane::Queue),
        (format!("Notes · {notes}"), ListenPane::Notes),
    ]
    .into_iter()
    .map(|(label, pane)| {
        (
            label,
            state.listen_pane == pane,
            vec![CompactCommand::SelectListenPane(pane)],
        )
    })
    .collect();
    Box::new(el("div", controls::segment("Listen pane", options)).attr("class", "rs-listen-pane"))
}

fn pane_class(state: &RedshankSurfaceState, pane: ListenPane, base: &str) -> String {
    if state.listen_pane == pane {
        base.to_owned()
    } else {
        format!("{base} rs-pane-off")
    }
}

fn transcript(state: &RedshankSurfaceState) -> Option<FullView> {
    let now = state.compact.now_playing.as_ref()?;
    let mut children: Vec<FullView> = vec![Box::new(el("h3", text("Transcript")))];
    if let Some((id, saved, parsed)) = &state.transcript
        && id == &now.item_id
    {
        children.push(Box::new(el(
            "p",
            text(format!(
                "Transcript snapshot · {}",
                saved
                    .resource
                    .language
                    .as_deref()
                    .unwrap_or("language unspecified")
            )),
        )));
        if parsed.skipped_blocks != 0 {
            children.push(Box::new(el(
                "p",
                text(format!(
                    "{} unsupported or malformed blocks omitted",
                    parsed.skipped_blocks
                )),
            )));
        }
        children.extend(super::transcript_notes::section(state, now, parsed));
        for cue in &parsed.cues {
            let position = cue.start_ms;
            let active = cue.active_at(now.position_ms);
            children.push(Box::new(
                button(
                    format!("{} {}", format_time(position), cue.text),
                    move |state: &mut RedshankSurfaceState, _| {
                        state.request(CompactCommand::Seek(position));
                    },
                )
                .attr(
                    "class",
                    if active {
                        "rs-row rs-row-active"
                    } else {
                        "rs-row"
                    },
                )
                .attr("aria-current", if active { "true" } else { "false" })
                .attr(
                    "aria-label",
                    format!("Seek transcript to {}: {}", format_time(position), cue.text),
                ),
            ));
        }
        return Some(Box::new(
            el("section", children).attr("aria-label", "Transcript"),
        ));
    }
    let item = state
        .library
        .iter()
        .find(|item| item.id() == &now.item_id)?;
    let redshank_model::LibraryItem::FeedEpisode { facts, .. } = item else {
        return None;
    };
    for resource in facts.transcripts.iter().filter(|resource| {
        resource.media_type.as_deref().is_some_and(|value| {
            value
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("text/vtt")
        })
    }) {
        let resource = resource.clone();
        let item_id = now.item_id.clone();
        let label = format!(
            "Save transcript offline ({})",
            resource
                .language
                .as_deref()
                .unwrap_or("language unspecified")
        );
        children.push(Box::new(
            button(label.clone(), move |state: &mut RedshankSurfaceState, _| {
                state.request(CompactCommand::SaveTranscript {
                    item_id: item_id.clone(),
                    resource: resource.clone(),
                });
            })
            .attr("aria-label", label),
        ));
    }
    (children.len() > 1)
        .then(|| Box::new(el("section", children).attr("aria-label", "Transcript")) as FullView)
}

pub fn panel(state: &RedshankSurfaceState) -> FullView {
    let queue: Vec<FullView> = state
        .queue
        .iter()
        .enumerate()
        .map(|(index, id)| queue_row(state, index, id))
        .collect();
    let queue_body: Vec<FullView> = if queue.is_empty() {
        vec![rows::empty_row("Your queue is empty.")]
    } else {
        queue
    };
    let up_next = el(
        "section",
        (
            rows::section_head(
                "UP NEXT",
                format!(
                    "{} · {}",
                    state.queue.len(),
                    format_span(remaining_ms(state))
                ),
            ),
            queue_body,
        ),
    )
    .attr(
        "class",
        pane_class(state, ListenPane::Queue, "rs-listen-queue"),
    )
    .attr("aria-label", "Up next");

    let notes = notes_for_item(state);
    let owned: Vec<NoteSummary> = notes.into_iter().cloned().collect();
    let title = state
        .selected_item()
        .map(|item| item.title.to_uppercase())
        .unwrap_or_else(|| "NO EPISODE".into());
    let note_rows: Vec<FullView> = if owned.is_empty() {
        vec![rows::empty_row("No notes for this episode yet.")]
    } else {
        owned
            .iter()
            .map(|note| rows::note_row(state, note))
            .collect()
    };
    let notes_section = el(
        "section",
        (
            rows::section_head(&format!("NOTES · {title}"), rows::note_mix(&owned)),
            note_rows,
            editor(state),
            transcript(state),
        ),
    )
    .attr(
        "class",
        pane_class(state, ListenPane::Notes, "rs-listen-notes"),
    )
    .attr("aria-label", "Notes");

    let segment = pane_segment(state, state.queue.len(), owned.len());
    Box::new(el("section", (segment, up_next, notes_section)).attr("class", "rs-panel rs-listen"))
}

#[cfg(test)]
mod tests;
