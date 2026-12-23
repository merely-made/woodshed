use super::{controls, rows};
use crate::{
    CompactCommand, FullView, NoteSummary, NotesFilter, RedshankSurfaceState,
    RepresentationSummary, cluster_key, format_date, format_time, note_clusters, percent,
};
use cambium::{button, el, text};

const CLUSTER_ROWS: usize = 4;

fn visible(state: &RedshankSurfaceState) -> Vec<&NoteSummary> {
    match (state.notes_filter, state.selected_item()) {
        (NotesFilter::ThisEpisode, Some(item)) => state
            .notes
            .iter()
            .filter(|note| note.item_id == item.id)
            .collect(),
        _ => state.notes.iter().collect(),
    }
}

fn header(state: &RedshankSurfaceState) -> FullView {
    let item = state.selected_item();
    let facts = match item {
        Some(item) => {
            let mut parts = Vec::new();
            if let Some(feed) = &item.feed_title {
                parts.push(feed.to_uppercase());
            }
            parts.push(item.source.badge().to_owned());
            if let Some(published) = &item.published {
                parts.push(if item.completed {
                    format!("COMPLETED {}", published.to_uppercase())
                } else {
                    published.to_uppercase()
                });
            } else if item.completed {
                parts.push("COMPLETED".to_owned());
            }
            parts.join(" · ")
        },
        None => "NO EPISODE SELECTED".to_owned(),
    };
    let title = item
        .map(|item| item.title.clone())
        .unwrap_or_else(|| "Nothing selected".into());
    let default_face = crate::Face::default();
    let face = item.map(|item| &item.face).unwrap_or(&default_face);
    let filter = controls::segment(
        "Notes filter",
        vec![
            (
                "this episode".to_owned(),
                state.notes_filter == NotesFilter::ThisEpisode,
                vec![CompactCommand::SetNotesFilter(NotesFilter::ThisEpisode)],
            ),
            (
                "all notes".to_owned(),
                state.notes_filter == NotesFilter::AllNotes,
                vec![CompactCommand::SetNotesFilter(NotesFilter::AllNotes)],
            ),
        ],
    );
    let export = rows::action(
        "Export W3C",
        "Export annotations as W3C Web Annotation JSON",
        "rs-row-action",
        CompactCommand::ExportAnnotations,
    );
    Box::new(
        el(
            "div",
            (
                rows::face(face, ""),
                el(
                    "div",
                    (
                        rows::micro(facts),
                        el("div", text(title)).attr("class", "rs-notes-title"),
                    ),
                )
                .attr("class", "rs-notes-identity"),
                filter,
                export,
            ),
        )
        .attr("class", "rs-notes-head"),
    )
}

fn strip(state: &RedshankSurfaceState, notes: &[&NoteSummary]) -> FullView {
    let duration = state
        .selected_item()
        .and_then(|item| item.duration_ms)
        .or_else(|| {
            notes
                .iter()
                .map(|note| note.offset_ms)
                .max()
                .map(|max| max + 1)
        })
        .unwrap_or(1);
    let mut parts: Vec<FullView> = vec![Box::new(
        el("span", text("")).attr("class", "rs-notes-track"),
    )];
    for group in note_clusters(notes) {
        let left = percent(group[0].offset_ms, Some(duration));
        for note in &group {
            parts.push(Box::new(
                el("span", text("")).attr("class", "rs-notes-tick").attr(
                    "style",
                    format!("left:{:.1}%", percent(note.offset_ms, Some(duration))),
                ),
            ));
        }
        if group.len() > 1 {
            parts.push(Box::new(
                el("span", rows::badge(group.len().to_string()))
                    .attr("class", "rs-notes-chip")
                    .attr("style", format!("left:{left:.1}%")),
            ));
        }
    }
    for note in notes.iter().filter(|note| note.end_offset_ms.is_some()) {
        let end = note.end_offset_ms.unwrap_or(note.offset_ms);
        let left = percent(note.offset_ms, Some(duration));
        let width = (percent(end, Some(duration)) - left).max(0.5);
        parts.push(Box::new(
            el("span", text(""))
                .attr("class", "rs-notes-wash")
                .attr("style", format!("left:{left:.1}%;width:{width:.1}%")),
        ));
        parts.push(Box::new(
            el(
                "span",
                text(format!(
                    "span {}–{}",
                    format_time(note.offset_ms),
                    format_time(end)
                )),
            )
            .attr("class", "rs-notes-wash-label")
            .attr("style", format!("left:{left:.1}%")),
        ));
    }
    parts.push(Box::new(
        el("span", text("0:00"))
            .attr("class", "rs-notes-end")
            .attr("style", "left:0"),
    ));
    parts.push(Box::new(
        el("span", text(format_time(duration)))
            .attr("class", "rs-notes-end")
            .attr("style", "right:0"),
    ));
    Box::new(
        el("div", parts)
            .attr("class", "rs-notes-strip")
            .attr("aria-label", "Note timeline"),
    )
}

fn cluster_block(state: &RedshankSurfaceState, group: &[&NoteSummary]) -> FullView {
    let key = cluster_key(group);
    let expanded = state.cluster_expanded(key) || group.len() == 1;
    let last = group.last().map(|note| note.offset_ms).unwrap_or_default();
    let at = format_time(group[0].offset_ms);
    let head = (group.len() > 1).then(|| {
        let word = if expanded { "collapse" } else { "expand" };
        let link = button(word, move |state: &mut RedshankSurfaceState, _| {
            state.request(CompactCommand::ToggleCluster(key));
        })
        .attr("class", "rs-notes-collapse")
        .attr("aria-label", format!("{word} cluster at {at}"))
        .attr("aria-expanded", if expanded { "true" } else { "false" });
        el(
            "div",
            (
                rows::micro(format!(
                    "CLUSTER · {at}–{} · {} NOTES",
                    format_time(last),
                    group.len()
                )),
                Box::new(link) as FullView,
            ),
        )
        .attr("class", "rs-notes-cluster-head")
    });
    let shown: Vec<FullView> = if expanded {
        group
            .iter()
            .take(CLUSTER_ROWS)
            .map(|note| rows::note_row(state, note))
            .collect()
    } else {
        Vec::new()
    };
    let more = (expanded && group.len() > CLUSTER_ROWS).then(|| {
        el(
            "p",
            text(format!(
                "{} more in this cluster",
                group.len() - CLUSTER_ROWS
            )),
        )
        .attr("class", "rs-notes-more")
    });
    Box::new(el("section", (head, shown, more)).attr("class", "rs-notes-cluster"))
}

fn span_card(state: &RedshankSurfaceState, note: &NoteSummary) -> FullView {
    let end = note.end_offset_ms.unwrap_or(note.offset_ms);
    let length = end.saturating_sub(note.offset_ms);
    let privacy = if note.private { "PRIVATE" } else { "SHAREABLE" };
    let kind = note.kind().micro_word();
    let play = rows::action(
        "Play span",
        format!("Play span at {}", format_time(note.offset_ms)),
        "rs-row-action",
        CompactCommand::PlaySpan(note.id.clone()),
    );
    let edit = rows::action(
        "Edit",
        format!("Edit span at {}", format_time(note.offset_ms)),
        "rs-row-action",
        CompactCommand::BeginEditNote(note.id.clone()),
    );
    let delete = rows::action(
        "Delete",
        format!("Delete span at {}", format_time(note.offset_ms)),
        "rs-row-action",
        CompactCommand::DeleteNote(note.id.clone()),
    );
    Box::new(
        el(
            "div",
            (
                el(
                    "div",
                    (
                        el(
                            "span",
                            text(format!(
                                "{} → {} · {}",
                                format_time(note.offset_ms),
                                format_time(end),
                                format_time(length)
                            )),
                        )
                        .attr("class", "rs-notes-span-range"),
                        rows::micro(format!("{kind} · {privacy}")),
                    ),
                )
                .attr("class", "rs-notes-span-head"),
                rows::note_body(note),
                el("div", (play, edit, delete)).attr("class", "rs-row-actions"),
                rows::note_actions(state, note),
            ),
        )
        .attr("class", "rs-card rs-notes-span"),
    )
}

pub fn representation_line(summary: &RepresentationSummary) -> String {
    let heard = match summary.retrieved_at_ms {
        Some(at) => format!("the copy heard on {}", format_date(at)),
        None => "the copy you heard".to_owned(),
    };
    let digest = summary
        .short_digest
        .as_ref()
        .map_or(String::new(), |value| format!(" ({value})"));
    let evidence = match summary.matches {
        Some(true) => "All notes match this copy.",
        Some(false) => {
            "This copy differs from at least one note's copy; its timestamp may have moved."
        },
        None => {
            "Couldn't verify every note against this copy. Original timestamps may be approximate."
        },
    };
    format!("Current copy: {heard}{digest}. {evidence}")
}

fn representation(state: &RedshankSurfaceState, notes: &[&NoteSummary]) -> Option<FullView> {
    let item = state.selected_item()?;
    if notes.is_empty() {
        return None;
    }
    let body = match &item.representation {
        Some(summary) => representation_line(summary),
        None => format!(
            "No loaded receipt is available for {}. Note positions are unverified.",
            item.title
        ),
    };
    Some(Box::new(
        el(
            "div",
            (
                rows::micro("REPRESENTATION"),
                el("p", text(body)).attr("class", "rs-notes-representation-body"),
            ),
        )
        .attr("class", "rs-card rs-notes-representation"),
    ))
}

pub fn panel(state: &RedshankSurfaceState) -> FullView {
    let notes = visible(state);
    let groups = note_clusters(&notes);
    let list: Vec<FullView> = if groups.is_empty() {
        vec![rows::empty_row("No notes for this episode yet.")]
    } else {
        groups
            .iter()
            .map(|group| cluster_block(state, group))
            .collect()
    };
    let spans: Vec<FullView> = notes
        .iter()
        .filter(|note| note.end_offset_ms.is_some())
        .map(|note| span_card(state, note))
        .collect();
    let end = state
        .selected_item()
        .and_then(|item| item.duration_ms)
        .map(format_time)
        .unwrap_or_else(|| "0:00".into());
    let add = rows::action(
        format!("Add text note at {end}"),
        format!("Add text note at {end}"),
        "rs-notes-add",
        CompactCommand::BeginTextNote,
    );
    let side = el("section", (spans, representation(state, &notes), add))
        .attr("class", "rs-notes-side")
        .attr("aria-label", "Spans and representation");
    let left = el("section", list)
        .attr("class", "rs-notes-list")
        .attr("aria-label", "Notes");
    Box::new(
        el(
            "section",
            (
                header(state),
                strip(state, &notes),
                el("div", (left, side)).attr("class", "rs-notes-grid"),
            ),
        )
        .attr("class", "rs-panel rs-notes"),
    )
}

#[cfg(test)]
mod tests;
