use audio_packs::{PackEdit, PackSelection};
use audio_pattern::{Sound, Step};
use cambium::{AnyView, GenetCtx, GenetElement, button, el, text};
use sceno_backdrops::template::Span;
use scenomise::span_edit::SpanEdit;

pub type Child<S> = Box<dyn AnyView<S, (), GenetCtx, GenetElement>>;
#[derive(Clone, Debug)]
pub enum PackAction {
    Bundled,
    Import,
    Clear,
    ExportMidi,
    AddLoop,
    Pattern {
        revision: String,
        id: String,
    },
    Edit {
        revision: String,
        edit: PackEdit,
    },
    /// Show this bar's steps. The host keeps it as view state.
    ShowBar(usize),
}

#[derive(Clone, Copy)]
pub struct PanelClasses {
    pub panel: &'static str,
    pub button: &'static str,
    pub row: &'static str,
}

pub fn panel<S: 'static>(
    selection: Option<&PackSelection>,
    notice: &str,
    busy: bool,
    add_loop: bool,
    bar: usize,
    act: fn(&mut S, PackAction),
) -> Child<S> {
    panel_with_classes(
        selection,
        notice,
        busy,
        add_loop,
        bar,
        act,
        PanelClasses {
            panel: "audio-pack-panel",
            button: "t-btn",
            row: "transport",
        },
    )
}

pub fn panel_with_classes<S: 'static>(
    selection: Option<&PackSelection>,
    notice: &str,
    busy: bool,
    add_loop: bool,
    bar: usize,
    act: fn(&mut S, PackAction),
    classes: PanelClasses,
) -> Child<S> {
    let mut children: Vec<Child<S>> = vec![
        Box::new(el("h3", text("Drum kit"))),
        Box::new(
            el("p", text(notice))
                .attr("role", "status")
                .attr("data-pack-status", "true"),
        ),
    ];
    if busy {
        return Box::new(
            el("section", children)
                .attr("aria-label", "Drum kit")
                .attr("class", classes.panel)
                .attr("style", "display:flex;flex-direction:column"),
        );
    }
    let controls: Vec<Child<S>> = [
        ("Basic drums", PackAction::Bundled, "pack-bundled"),
        ("Load kit folder", PackAction::Import, "pack-import"),
        ("Clear kit", PackAction::Clear, "pack-clear"),
    ]
    .into_iter()
    .map(|(label, action, key)| {
        Box::new(
            button(label, move |s: &mut S, _: cambium::PointerClick| {
                act(s, action.clone())
            })
            .attr("data-action", key)
            .attr("class", classes.button),
        ) as Child<S>
    })
    .collect();
    children.push(Box::new(el("div", controls).attr("class", classes.row)));
    if let Some(selection) = selection {
        let p = selection.pattern();
        children.push(Box::new(el(
            "p",
            text(format!(
                "{} · {} · {}/{} · {} steps per beat",
                selection.name().unwrap_or(&selection.identity().id),
                selection.pattern_id(),
                p.time_signature.numerator,
                p.time_signature.denominator,
                p.subdivision.divisions_per_beat
            )),
        )));
        children.push(Box::new(el("p", text("Click a step: rest → hit → accent → rest. Arrows move a hit one step; occupied destinations are refused."))));
        let revision = selection.revision();
        let choices: Vec<Child<S>> = selection
            .pattern_ids()
            .unwrap_or_default()
            .into_iter()
            .map(|id| {
                let action = PackAction::Pattern {
                    revision: revision.clone(),
                    id: id.clone(),
                };
                Box::new(
                    button(id, move |s: &mut S, _: cambium::PointerClick| {
                        act(s, action.clone())
                    })
                    .attr("class", classes.button),
                ) as Child<S>
            })
            .collect();
        children.push(Box::new(el("div", choices).attr("class", classes.row)));
        let bars = p.bars();
        let bar = bar.min(bars - 1);
        children.push(bar_row(bar, bars, &revision, act, classes));
        let shown = bar * p.steps_per_bar();
        let place = if bars > 1 {
            format!(" bar {}", bar + 1)
        } else {
            String::new()
        };
        for (track, t) in p.tracks.iter().enumerate() {
            let mut row: Vec<Child<S>> = vec![Box::new(el("span", text(&t.name)))];
            for (label, edit) in [
                (
                    if t.muted { "Unmute" } else { "Mute" },
                    PackEdit::MuteTrack(track),
                ),
                ("Sample level −", PackEdit::Gain { track, delta: -0.1 }),
                ("Sample level +", PackEdit::Gain { track, delta: 0.1 }),
            ] {
                let action = PackAction::Edit {
                    revision: revision.clone(),
                    edit,
                };
                row.push(Box::new(
                    button(label, move |s: &mut S, _: cambium::PointerClick| {
                        act(s, action.clone())
                    })
                    .attr("aria-label", format!("{label} {}", t.name))
                    .attr("class", classes.button),
                ));
            }
            if let Sound::Sample { gain, .. } = &t.sound {
                row.push(Box::new(el("span", text(format!("{gain:.1}")))));
            }
            children.push(Box::new(el("div", row).attr("class", classes.row)));
            let steps: Vec<Child<S>> = t
                .steps
                .iter()
                .enumerate()
                .skip(shown)
                .take(p.steps_per_bar())
                .map(|(step, value)| {
                    let number = step - shown + 1;
                    let label = match value {
                        Step::Empty => "·",
                        Step::Active { accent: false } => "●",
                        _ => "◆",
                    };
                    let action = PackAction::Edit {
                        revision: revision.clone(),
                        edit: PackEdit::CycleStep { track, step },
                    };
                    let mut cell: Vec<Child<S>> = vec![Box::new(
                        button(
                            format!("{number} {label}"),
                            move |s: &mut S, _: cambium::PointerClick| act(s, action.clone()),
                        )
                        .attr(
                            "aria-label",
                            format!("{}{place} step {number} {label}", t.name),
                        )
                        .attr("data-action", format!("pack-step-{track}-{step}"))
                        .attr("class", classes.button),
                    )];
                    if *value != Step::Empty {
                        for (label, delta) in [("←", -1.0), ("→", 1.0)] {
                            if let Ok(span) = SpanEdit::Move.apply(
                                Span {
                                    start: step as u32,
                                    length: 1,
                                },
                                delta,
                                t.steps.len() as u32,
                                1,
                            ) {
                                if span.start as usize == step {
                                    continue;
                                }
                                let action = PackAction::Edit {
                                    revision: revision.clone(),
                                    edit: PackEdit::MoveHit {
                                        track,
                                        from: step,
                                        to: span.start as usize,
                                    },
                                };
                                cell.push(Box::new(
                                    button(label, move |s: &mut S, _: cambium::PointerClick| {
                                        act(s, action.clone())
                                    })
                                    .attr(
                                        "aria-label",
                                        format!("Move {}{place} step {number} {label}", t.name),
                                    )
                                    .attr("class", classes.button),
                                ));
                            }
                        }
                    }
                    Box::new(el("div", cell).attr(
                        "style",
                        "display:flex;gap:2px;align-items:center;flex-shrink:0",
                    )) as Child<S>
                })
                .collect();
            children.push(Box::new(el("div", steps).attr(
                "style",
                "display:flex;flex-wrap:wrap;gap:4px;margin-bottom:12px",
            )));
        }
        children.push(Box::new(
            button("Export MIDI", move |s: &mut S, _: cambium::PointerClick| {
                act(s, PackAction::ExportMidi)
            })
            .attr("data-action", "pack-export-midi")
            .attr("class", classes.button),
        ));
        if add_loop {
            children.push(Box::new(
                button(
                    "Add drum loop to armed track",
                    move |s: &mut S, _: cambium::PointerClick| act(s, PackAction::AddLoop),
                )
                .attr("data-action", "pack-add-loop")
                .attr("class", classes.button),
            ));
        }
    }
    Box::new(
        el("section", children)
            .attr("aria-label", "Drum kit")
            .attr("class", classes.panel)
            .attr("style", "display:flex;flex-direction:column"),
    )
}

const LENGTHS: [usize; 5] = [2, 4, 8, 12, 16];

fn bar_row<S: 'static>(
    bar: usize,
    bars: usize,
    revision: &str,
    act: fn(&mut S, PackAction),
    classes: PanelClasses,
) -> Child<S> {
    let control = |label: String, name: String, action: PackAction| {
        button(label, move |s: &mut S, _: cambium::PointerClick| {
            act(s, action.clone())
        })
        .attr("aria-label", name)
        .attr("class", classes.button)
    };
    let edit = |label: &str, name: String, edit: PackEdit| {
        let revision = revision.to_string();
        Box::new(control(
            label.into(),
            name,
            PackAction::Edit { revision, edit },
        )) as Child<S>
    };
    let mut row: Vec<Child<S>> = vec![Box::new(el(
        "span",
        text(format!("Bar {} of {bars}", bar + 1)),
    ))];
    if bars > 1 {
        row.extend((0..bars).map(|index| {
            let number = index + 1;
            let label = if index == bar {
                format!("[{number}]")
            } else {
                number.to_string()
            };
            Box::new(
                control(
                    label,
                    format!("Show bar {number}"),
                    PackAction::ShowBar(index),
                )
                .attr("aria-pressed", (index == bar).to_string()),
            ) as Child<S>
        }));
    }
    let number = bar + 1;
    row.push(edit(
        "Duplicate bar",
        format!("Duplicate bar {number}"),
        PackEdit::DuplicateBar(bar),
    ));
    row.push(edit(
        "Clear bar",
        format!("Clear bar {number}"),
        PackEdit::ClearBar(bar),
    ));
    if bars > 1 {
        row.push(edit(
            "Remove bar",
            format!("Remove bar {number}"),
            PackEdit::RemoveBar(bar),
        ));
    }
    row.extend(
        LENGTHS
            .into_iter()
            .filter(|length| *length > bars)
            .map(|length| {
                edit(
                    &format!("Repeat to {length}"),
                    format!("Repeat the pattern to {length} bars"),
                    PackEdit::ExtendTo(length),
                )
            }),
    );
    Box::new(el("div", row).attr("class", classes.row))
}
