use super::*;

fn chooser(ui: &UiState, key: &str) -> UiChild {
    let allowed = ui.editable_timing().and_then(|draft| {
        let ticks = window(draft)?;
        relative_interval(draft, key, &ticks)?;
        Ok(ticks)
    });
    let ok = allowed.is_ok();
    let label = match allowed {
        Ok(w) => format!(
            "Share only {key}'s timing. Allowed window: ticks {} to {}.",
            w.start, w.end
        ),
        Err(message) => message,
    };
    let mut row: Vec<UiChild> = vec![Box::new(el("p", text(label)))];
    if ok {
        if ui.places.enabled {
            let key = key.to_owned();
            let set = ui.working_sets.active_id;
            let revision = ui.arrangement_editor.surfaces.borrow().revision;
            row.push(button(
                "Share selection for a tool",
                "arrangement-tool-share",
                move |s| {
                    if s.working_sets.active_id == set
                        && s.arrangement_editor.surfaces.borrow().revision == revision
                    {
                        if let Err(reason) = s.share_timing(&key) {
                            s.arrangement_editor.notice = Some(reason);
                        }
                    }
                },
            ));
        }
        let selection = key.to_owned();
        let owner = ui.working_sets.active_id;
        let revision = ui.arrangement_editor.surfaces.borrow().revision;
        row.push(button(
            "Review timing tool…",
            "arrangement-tool-open",
            move |state| {
                let scene = state.arrangement_editor.surfaces.borrow();
                let same =
                    scene.primary.as_ref().and_then(|p| p.selected()) == Some(selection.as_str());
                if same
                    && owner == state.working_sets.active_id
                    && scene.revision == revision
                    && state.editable_timing().is_ok()
                {
                    state.arrangement_editor.timing.picker = true;
                }
            },
        ));
    }
    Box::new(el("div", row).attr("class", "arrangement-actions"))
}

pub(in super::super) fn controls(ui: &UiState, key: &str) -> UiChild {
    let timing = &ui.arrangement_editor.timing;
    let Some(grant) = &timing.grant else {
        return chooser(ui, key);
    };
    let mut row: Vec<UiChild> = Vec::new();
    let target = grant.target.clone();
    if let Some(review) = &timing.review {
        let mut changes = vec![];
        if let Ok(draft) = ui.editable_timing() {
            for op in &review.operations {
                let name = &grant.slots[op.slot as usize];
                if let Some(before) = draft.occurrence_span(name) {
                    let next = op.interval;
                    changes.push(format!(
                        "{name}: start {} → {}, length {} → {} ticks",
                        before.start,
                        u64::from(grant.origin) + next.start,
                        before.length,
                        next.end - next.start,
                    ));
                }
            }
        }
        let fingerprint: String = if timing.live.is_some() {
            grant.author.clone()
        } else {
            grant.author.chars().take(19).collect()
        };
        row.push(Box::new(
            el(
                "p",
                text(format!("Tool {fingerprint} · {}", changes.join("; "))),
            )
            .attr("role", "status"),
        ));
        if timing.live.is_none() {
            let reviewed = target.clone();
            row.push(button(
                "Apply to draft",
                "arrangement-tool-apply",
                move |state| {
                    if state
                        .arrangement_editor
                        .timing
                        .review
                        .as_ref()
                        .is_none_or(|r| r.target != reviewed)
                    {
                        return;
                    }
                    let result = state.apply_reviewed_timing();
                    state.arrangement_editor.notice = Some(match result {
                        Outcome::Applied(_) => {
                            "Timing applied to the draft. Save arrangement to keep it.".into()
                        },
                        Outcome::Refused(reason) => reason,
                        _ => "Timing changed. Review again before applying.".into(),
                    });
                },
            ));
        }
    } else if timing.live.is_none() {
        row.push(Box::new(
            el("p", text("Preparing timing comparison…")).attr("role", "status"),
        ));
    }
    if let Some(live) = &timing.live {
        row.push(Box::new(
            el("p", text(live.message.clone())).attr("role", "status"),
        ));
        if let Some(label) = live.accept {
            let offer = target.clone();
            row.push(button(label, "arrangement-tool-approve", move |s| {
                s.arrangement_editor.timing.answer_live(&offer, label);
            }));
        }
    }
    row.push(button("Cancel", "arrangement-tool-cancel", move |state| {
        if state
            .arrangement_editor
            .timing
            .grant
            .as_ref()
            .is_some_and(|g| g.target == target)
        {
            state.arrangement_editor.timing.revoke();
            state.arrangement_editor.notice = Some("Timing comparison cancelled.".into());
        }
    }));
    Box::new(el("div", row).attr("class", "arrangement-actions"))
}
