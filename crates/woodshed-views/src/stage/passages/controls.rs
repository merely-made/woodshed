mod write;
use write::writer;
mod neck;
mod practice;
mod ruler;
use super::*;
fn action(
    label: impl Into<String>,
    f: impl Fn(&mut UiState) -> Result<(), String> + 'static,
) -> UiChild {
    let title = label.into();
    let class = if matches!(title.as_str(), "Save & use" | "Practise pair") {
        "t-btn join-primary"
    } else {
        "t-btn"
    };
    Box::new(clickable(
        el("button", text(title)).attr("class", class),
        move |u: &mut UiState, _| u.desk.message = f(u).err().unwrap_or_default(),
    ))
}
fn change(label: impl Into<String>, f: impl Fn(&mut Draft) + 'static) -> UiChild {
    button(label, move |u| {
        if let Some(d) = &mut u.desk.draft {
            f(d)
        }
        u.desk.message.clear()
    })
}
fn choice(label: impl Into<String>, selected: bool, f: impl Fn(&mut Draft) + 'static) -> UiChild {
    Box::new(clickable(
        el("button", text(label.into()))
            .attr(
                "class",
                if selected {
                    "t-btn join-choice join-chosen"
                } else {
                    "t-btn join-choice"
                },
            )
            .attr("aria-pressed", selected.to_string()),
        move |u: &mut UiState, _| {
            if let Some(d) = &mut u.desk.draft {
                f(d)
            }
            u.desk.message.clear()
        },
    ))
}
fn adjust(label: &str, n: i64, lo: i64, hi: i64, f: fn(&mut Draft, i64)) -> UiChild {
    let step = |sign: &'static str, by: i64| -> UiChild {
        let name = format!("{} {label}", if by > 0 { "Increase" } else { "Decrease" });
        Box::new(clickable(
            el("button", text(sign))
                .attr("class", "t-btn step-key")
                .attr("aria-label", name),
            move |u: &mut UiState, _| {
                if let Some(d) = &mut u.desk.draft {
                    f(d, (n + by).clamp(lo, hi));
                }
                u.desk.message.clear()
            },
        ))
    };
    Box::new(
        el(
            "div",
            (
                el("div", text(label.to_owned())).attr("class", "step-label"),
                step("−", -1),
                el("div", text(n.to_string())).attr("class", "step-value"),
                step("+", 1),
            ),
        )
        .attr("class", "join-step"),
    )
}
fn part_label(p: Part, count: usize) -> String {
    match p {
        Part::String(index) => format!("String {}", count.saturating_sub(index)),
        Part::Voice { event, tone } => format!("Voice {}:{}", event + 1, tone.saturating_add(1)),
    }
}
fn event_label(e: &Event) -> String {
    let a = match e.attack {
        Attack::Pick => "",
        Attack::Tie => "tie ",
        Attack::Hammer => "h",
        Attack::Pull => "p",
        Attack::Slide => "slide ",
    };
    let n = match e.note {
        Note::Rest => "rest".into(),
        Note::Open => "open".into(),
        Note::Fret(f) => f.to_string(),
        Note::Midi(n) => {
            woodshedding::pitch::Pitch::from_midi(n.into(), woodshedding::pitch::Spelling::Sharps)
                .to_string()
        },
        Note::Degree {
            number,
            alter,
            octave,
        } => format!(
            "{}{} ({octave})",
            if alter < 0 { "♭" } else { "♯" }.repeat(alter.unsigned_abs() as usize),
            number
        ),
    };
    format!("{a}{n}")
}
fn inspection(ui: &UiState, c: &Card, shape: &diagrams::Shape) -> UiChild {
    let mut source = Set::default();
    source.cards.push(c.clone());
    let program = ui.stage.practice_program(&source, ui.transport.bpm);
    let card = &program.cards[0];
    let count = shape.count;
    let mut notes = card
        .events
        .iter()
        .flat_map(|e| e.contacts.iter().zip(&e.pitches))
        .take(16)
        .map(|(&(i, f), &hz)| {
            let pitch = woodshedding::pitch::Pitch::from_midi(
                (69. + 12. * (hz / 440.).log2()).round() as i32,
                woodshedding::pitch::Spelling::Sharps,
            );
            format!("s{}:{} {pitch}", count.saturating_sub(i), f)
        })
        .collect::<Vec<_>>();
    if let Some(reason) = &card.unavailable {
        notes.push(reason.clone())
    }
    if card.events.len() > 16 {
        notes.push("…".into())
    }
    let title = format!(
        "{}  ·  {}  ·  {}  ·  {}",
        c.label,
        super::super::set_tray::touch_label(&c.touch),
        super::super::set_tray::hold_label(&c.timing.hold),
        c.setting.tuning.as_deref().unwrap_or("live")
    );
    Box::new(
        el(
            "div",
            (
                shape.diagram(),
                el(
                    "div",
                    (
                        el("div", text(title)).attr("class", "join-title"),
                        caption(notes.join("  ")),
                    ),
                )
                .attr("class", "set-info"),
            ),
        )
        .attr("class", "join-end"),
    )
}
pub(in super::super) fn panel(ui: &UiState) -> UiChild {
    let mut rows = vec![];
    if let Some(msg) = &ui.card_timing_notice {
        rows.push(caption(msg.clone()))
    }
    if !ui.desk.message.is_empty() {
        rows.push(caption(ui.desk.message.clone()))
    }
    if let Some((owner, _, after)) = &ui.desk.undo {
        if *owner == ui.working_sets.active_id && after == &ui.set.transitions {
            rows.push(button("Undo change", |u| {
                if let Some((id, before, after)) = u.desk.undo.take() {
                    if id == u.working_sets.active_id && after == u.set.transitions {
                        u.set.transitions = before;
                        u.desk.draft = None
                    }
                }
            }))
        }
    }
    for t in &ui.set.transitions {
        let p = t.pair;
        if let Some(v) = t.active().filter(|v| matches!(v.span, Span::Insert { .. })) {
            super::inspection::placement_warnings(ui, p, v, &mut rows);
        }
        if !ui
            .set
            .cards
            .windows(2)
            .any(|w| w[0].id == p.from && w[1].id == p.to)
        {
            let name = t.active().map_or("Direct", |v| v.name.as_str());
            rows.push(button(
                format!("Off sequence · {name} · inspect or reassign"),
                move |u| u.open_change(p),
            ));
        }
    }
    let Some(d) = ui
        .desk
        .draft
        .as_ref()
        .filter(|d| d.owner == ui.working_sets.active_id)
    else {
        return row(rows);
    };
    let pair = d.pair;
    let title = |id| ui.set.card(id).map_or("Removed", |c| c.label.as_str());
    let empty = d.version.lines.iter().all(|l| l.events.is_empty());
    let saved = d
        .original
        .as_ref()
        .is_some_and(|t| t.pair == pair && t.versions.contains(&d.updated()));
    let dirty = !empty && !saved
        || d.original
            .as_ref()
            .is_some_and(|t| t.versions.iter().any(|v| v.id == d.version.id) && !saved);
    let mut modes = Vec::<UiChild>::new();
    for (page, label) in [
        (Page::Inspect, "Inspect"),
        (Page::Write, "Write"),
        (Page::Practise, "Practise"),
    ] {
        let active = page == ui.desk.page;
        modes.push(Box::new(clickable(
            el("button", text(label))
                .attr(
                    "class",
                    if active {
                        "t-btn join-mode join-here"
                    } else {
                        "t-btn join-mode"
                    },
                )
                .attr("aria-pressed", active.to_string()),
            move |u: &mut UiState, _| {
                u.desk.page = page;
                u.desk.neck = false
            },
        )));
    }
    let alerts = std::mem::take(&mut rows);
    rows.insert(
        0,
        Box::new(
            el(
                "div",
                (
                    button(
                        if dirty {
                            "← Back · discard draft"
                        } else {
                            "← Back"
                        },
                        |u| {
                            if u.pair_running() {
                                u.stop_rehearsal()
                            }
                            u.desk.draft = None;
                            u.desk.neck = false;
                            u.desk.message.clear()
                        },
                    ),
                    el(
                        "div",
                        text(format!("{}   →   {}", title(pair.from), title(pair.to))),
                    )
                    .attr("class", "join-pair"),
                    el("div", modes).attr("class", "join-modes"),
                ),
            )
            .attr("class", "join-heading"),
        ),
    );
    if !alerts.is_empty() {
        rows.push(row(alerts))
    }
    let mut toolbar = vec![button("Reverse", move |u| u.open_change(pair.reversed()))];
    for w in ui.set.cards.windows(2) {
        let p = Pair {
            from: w[0].id,
            to: w[1].id,
        };
        if p == pair {
            continue;
        }
        let stamp = endpoints(&ui.set, p);
        toolbar.push(change(
            format!("Move to {} → {}", w[0].label, w[1].label),
            move |d| {
                d.pair = p;
                d.endpoints = stamp.clone()
            },
        ))
    }
    let (Some(a), Some(b)) = (ui.set.card(pair.from), ui.set.card(pair.to)) else {
        rows.push(caption("Endpoint removed. Choose another pair."));
        rows.push(row(toolbar));
        return Box::new(el("div", rows).attr("class", "passage-editor"));
    };
    let mut versions = vec![action("Use Direct", |u| u.commit_change(false, true))];
    let mut compare = vec![];
    for (id, label) in std::iter::once((None, "Direct".to_owned())).chain(
        d.original
            .iter()
            .flat_map(|t| &t.versions)
            .map(|v| (Some(v.id), v.name.clone())),
    ) {
        if let Some(v) = d
            .original
            .as_ref()
            .and_then(|t| t.versions.iter().find(|v| Some(v.id) == id))
            .cloned()
        {
            let active = d.original.as_ref().and_then(|t| t.selected) == id;
            versions.push(change(
                format!("{}{}", if active { "In Set · " } else { "" }, label),
                move |d| d.load(v.clone()),
            ))
        }
        compare.push(change(
            format!(
                "{}{}",
                if d.compare.contains(&id) { "✓ " } else { "" },
                label
            ),
            move |d| {
                if d.compare.contains(&id) {
                    d.compare.retain(|i| *i != id)
                } else {
                    d.compare.push(id)
                }
            },
        ))
    }
    let left = diagrams::Shape::card(ui, a);
    let right = diagrams::Shape::card(ui, b);
    let timing = match d.run(ui, &[(!empty).then(|| d.updated())], false) {
        Err(e) => e,
        Ok((p, _)) => {
            let duration = |i: usize| match p.cards[i].hold {
                PracticeHold::Seconds(s) => s,
                PracticeHold::Beats(b) => b * 60. / f64::from(p.cards[i].bpm),
                _ => 0.,
            };
            format!(
                "Practice · B at {:.3}s · end {:.3}s",
                duration(0),
                duration(0) + duration(1)
            )
        },
    };
    let mut listen = vec![action("Hear Direct", |u| u.run_change(false, true))];
    if !empty {
        listen.push(action("Hear draft", |u| u.run_change(false, false)));
        if matches!(d.version.lines[d.line].part, Part::String(_)) {
            listen.push(choice("Solo string", d.solo, |d| d.solo ^= true));
        }
    }
    if ui.pair_running() {
        listen.push(button("Stop", UiState::stop_rehearsal))
    }
    listen.push(caption(timing));
    if ui.desk.page == Page::Write {
        listen.push(action("Save", |u| u.commit_change(true, false)));
        listen.push(action("Save & use", |u| u.commit_change(true, true)));
    }
    rows.push(Box::new(
        el("div", listen).attr("class", "join-tools join-listen"),
    ));
    rows.push(neck::view(ui, d, a, b, &left, &right));
    let mut details = Vec::new();
    let section = |title: &str| ruler::tag(title, "join-section");
    match ui.desk.page {
        Page::Inspect => {
            details.push(section("DEPARTURE  /  LANDING"));
            details.push(Box::new(
                el("div", (inspection(ui, a, &left), inspection(ui, b, &right)))
                    .attr("class", "join-ends"),
            ));
            details.push(super::inspection::movement(ui, a, b));
            details.push(row(vec![
                section("NOTES  /  DEGREES"),
                super::super::comparison::alignment(ui),
            ]));
            details.push(super::super::comparison::grid(ui, &[a, b]));
            versions.extend(toolbar);
            details.push(row(versions));
        },
        Page::Write => {
            details.push(section("PASSAGE"));
            if versions.len() > 1 {
                details.push(row(versions))
            }
            details.extend(writer(ui, d, left.count.max(right.count), a, b));
        },
        Page::Practise => {
            details.push(section("PRACTISE PAIR"));
            details.extend(practice::tools(d, compare, a, b));
        },
    }
    let name = d.name.text().trim();
    let state = if empty {
        "Direct".to_owned()
    } else if saved {
        format!("Saved  ·  {name}")
    } else {
        format!("Draft  ·  {name}")
    };
    let hint = if ui.desk.page == Page::Write {
        "Select a cell and enter a note.  ·  ~ sustain   × unused   … several frets"
    } else {
        "Select a cell to write.  ·  ~ sustain   × unused   … several frets"
    };
    let tab = el(
        "div",
        (
            row(vec![section("TAB"), caption(state)]),
            ruler::score(d, &left, &right),
            caption(hint),
        ),
    )
    .attr("class", "join-tab");
    rows.push(Box::new(
        el(
            "div",
            (tab, el("div", details).attr("class", "join-detail")),
        )
        .attr("class", "join-bench"),
    ));
    Box::new(el("div", rows).attr("class", "passage-editor"))
}
