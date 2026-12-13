use super::*;
fn action(
    label: impl Into<String>,
    f: impl Fn(&mut UiState) -> Result<(), String> + 'static,
) -> UiChild {
    button(label, move |u| {
        u.desk.message = f(u).err().unwrap_or_default()
    })
}
fn change(label: impl Into<String>, f: impl Fn(&mut Draft) + 'static) -> UiChild {
    button(label, move |u| {
        if let Some(d) = &mut u.desk.draft {
            f(d)
        }
        u.desk.message.clear()
    })
}
fn adjust(label: &str, n: i64, lo: i64, hi: i64, f: fn(&mut Draft, i64)) -> UiChild {
    row(vec![
        change(format!("{label} −"), move |d| f(d, (n - 1).max(lo))),
        caption(n.to_string()),
        change("+", move |d| f(d, (n + 1).min(hi))),
    ])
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
fn inspection(ui: &UiState, c: &Card) -> UiChild {
    let mut source = Set::default();
    source.cards.push(c.clone());
    let program = ui.stage.practice_program(&source, ui.transport.bpm);
    let card = &program.cards[0];
    let count = ui
        .stage
        .card_shape_geometry(c)
        .map_or(ui.stage.string_count(), |g| g.string_count);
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
    caption(format!(
        "{} · {:?} · {:?} · {} · {}",
        c.label,
        c.touch,
        c.timing.hold,
        c.setting.tuning.as_deref().unwrap_or("live"),
        notes.join("  ")
    ))
}
fn writer(ui: &UiState, d: &Draft) -> Vec<UiChild> {
    let v = &d.version;
    let mut out = vec![row(vec![
        Box::new(map_state(text_field(&d.name), |u: &mut UiState| {
            &mut u.desk.draft.as_mut().unwrap().name
        })),
        change("New version", |d| {
            d.version.id = VersionId::fresh();
            d.name = TextInput::new("Variation")
        }),
        change(
            if v.replace_all {
                "Replace all"
            } else {
                "Edit lines"
            },
            |d| d.version.replace_all ^= true,
        ),
        change("Fit", |d| {
            d.version.span = Span::Fit {
                tail: d.limit(),
                head: 0,
            }
        }),
        change("Insert", |d| {
            d.version.span = Span::Insert {
                length: d.limit(),
                bpm: d.tempo,
                beats_per_bar: 4,
            }
        }),
        adjust("Cells/beat", v.grid as i64, 1, 9600, |d, n| {
            d.version.grid = n as u16
        }),
    ])];
    out.push(match v.span {
        Span::Fit { tail, head } => row(vec![
            caption("Fit · fixed downbeat"),
            adjust("Tail", tail.into(), 0, 1024, |d, n| {
                if let Span::Fit { tail, .. } = &mut d.version.span {
                    *tail = n as u32
                }
            }),
            adjust("Head", head.into(), 0, 1024, |d, n| {
                if let Span::Fit { head, .. } = &mut d.version.span {
                    *head = n as u32
                }
            }),
        ]),
        Span::Insert {
            length,
            bpm,
            beats_per_bar,
        } => row(vec![
            caption("Insert · extra time"),
            adjust("Length", length.into(), 1, 1024, |d, n| {
                if let Span::Insert { length, .. } = &mut d.version.span {
                    *length = n as u32
                }
            }),
            adjust("Tempo", bpm.into(), 1, 999, |d, n| {
                if let Span::Insert { bpm, .. } = &mut d.version.span {
                    *bpm = n as u16
                }
            }),
            adjust("Beats/bar", beats_per_bar.into(), 1, 32, |d, n| {
                if let Span::Insert { beats_per_bar, .. } = &mut d.version.span {
                    *beats_per_bar = n as u8
                }
            }),
        ]),
    });
    for (i, line) in v.lines.iter().enumerate() {
        let mut cells = vec![change(
            format!(
                "{}Line {} · {} · {:?}",
                if d.line == i { "✓ " } else { "" },
                i + 1,
                part_label(line.part, ui.stage.string_count()),
                line.binding
            ),
            move |d| d.line = i,
        )];
        let start = d.step.min(d.limit().saturating_sub(1)) / 24 * 24;
        for j in start..(start + 24).min(d.limit()) {
            let edge = matches!(v.span,Span::Fit{tail,..} if tail==j);
            let label = line
                .events
                .iter()
                .find(|e| e.at <= j && j < e.at + e.length)
                .map_or("·".into(), |e| {
                    if e.at == j {
                        event_label(e)
                    } else {
                        "~".into()
                    }
                });
            cells.push(change(
                format!(
                    "{}{}{} {label}",
                    if edge { "┃B " } else { "" },
                    if j == d.step && d.line == i {
                        "▸"
                    } else {
                        ""
                    },
                    j
                ),
                move |d| {
                    d.step = j;
                    d.line = i
                },
            ))
        }
        out.push(row(cells));
    }
    let l = &v.lines[d.line];
    let count = ui.stage.string_count();
    let string = match l.part {
        Part::String(s) => s,
        _ => 0,
    };
    let (event, tone) = match l.part {
        Part::Voice { event, tone } => (event, tone),
        _ => (0, 0),
    };
    out.push(row(vec![
        change("+ Line", |d| {
            d.line = d.version.lines.len();
            d.version.lines.push(blank_line());
            d.step = 0
        }),
        change("Delete line", |d| {
            if d.version.lines.len() > 1 {
                d.version.lines.remove(d.line);
                d.line = 0
            }
        }),
        button("String −", move |u| {
            if let Some(d) = &mut u.desk.draft {
                d.line().part = Part::String((string + 1).min(count - 1))
            }
        }),
        caption(format!("String {}", count.saturating_sub(string))),
        change("String +", move |d| {
            d.line().part = Part::String(string.saturating_sub(1))
        }),
        change("String", move |d| d.line().part = Part::String(string)),
        change("Voice", move |d| {
            d.line().part = Part::Voice { event, tone }
        }),
        adjust("Event", event as i64 + 1, 1, 4096, |d, n| {
            if let Part::Voice { event, .. } = &mut d.line().part {
                *event = n as u32 - 1
            }
        }),
        adjust("Tone", tone as i64 + 1, 1, 128, |d, n| {
            if let Part::Voice { tone, .. } = &mut d.line().part {
                *tone = n as usize - 1
            }
        }),
    ]));
    let mut notes = vec![
        adjust("Cell", d.step.into(), 0, 1024, |d, n| d.step = n as u32),
        adjust("Duration", d.length.into(), 1, 1024, |d, n| {
            d.length = n as u32
        }),
    ];
    for a in [
        Attack::Pick,
        Attack::Tie,
        Attack::Slide,
        Attack::Hammer,
        Attack::Pull,
    ] {
        notes.push(change(
            format!("{}{:?}", if a == d.attack { "✓ " } else { "" }, a),
            move |d| d.attack = a,
        ))
    }
    out.push(row(notes));
    let mut binds = vec![];
    for (title, b) in [
        ("Contact", Binding::Contact),
        ("Pitch", Binding::Pitch),
        ("Degree A", Binding::Degree(Reference::From)),
        ("Degree B", Binding::Degree(Reference::To)),
        (
            "Key",
            Binding::Degree(Reference::Key(ui.stage.root().pitch_class())),
        ),
    ] {
        binds.push(change(title, move |d| {
            d.line().binding = b;
            d.value = match b {
                Binding::Pitch => 60,
                Binding::Degree(_) => 1,
                _ => 0,
            }
        }))
    }
    binds.push(adjust("Value", d.value.into(), 0, 127, |d, n| {
        d.value = n as u8
    }));
    if matches!(l.binding, Binding::Degree(_)) {
        binds.push(adjust("Alter", d.alter.into(), -4, 4, |d, n| {
            d.alter = n as i8
        }));
        binds.push(adjust("Octave", d.octave.into(), -1, 9, |d, n| {
            d.octave = n as i8
        }))
    }
    let note = match l.binding {
        Binding::Contact => Note::Fret(d.value),
        Binding::Pitch => Note::Midi(d.value),
        Binding::Degree(_) => Note::Degree {
            number: d.value,
            alter: d.alter,
            octave: d.octave,
        },
    };
    binds.extend([
        change(
            format!(
                "Enter {}",
                event_label(&Event {
                    at: 0,
                    length: 1,
                    note,
                    attack: d.attack
                })
            ),
            move |d| d.enter(note),
        ),
        change("Rest", |d| d.enter(Note::Rest)),
        change("Erase", |d| {
            let step = d.step;
            d.line().events.retain(|e| e.at != step)
        }),
    ]);
    out.push(row(binds));
    if l.binding == Binding::Contact {
        let mut tab = vec![
            button(
                if ui.desk.neck {
                    "Stop neck input"
                } else {
                    "Write on neck"
                },
                |u| u.desk.neck ^= true,
            ),
            change("Open", |d| d.enter(Note::Open)),
        ];
        for f in 0..=ui.stage.fret_count {
            tab.push(change(format!("{f}"), move |d| d.enter(Note::Fret(f))))
        }
        out.push(row(tab));
    }
    out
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
            super::inspection::placement_warnings(ui,p,v,&mut rows);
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
    rows.push(caption("INSPECT   ·   Departure → landing"));
    let mut toolbar = vec![
        button("Cancel", |u| u.desk.draft = None),
        button("Reverse", move |u| u.open_change(pair.reversed())),
    ];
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
    rows.push(row(toolbar));
    if let (Some(a), Some(b)) = (ui.set.card(pair.from), ui.set.card(pair.to)) {
        rows.push(inspection(ui, a));
        rows.push(inspection(ui, b));
        rows.push(super::inspection::movement(ui,a,b));
        rows.push(super::super::comparison::grid(ui, &[a, b]));
    } else {
        rows.push(caption("Endpoint removed. Choose another pair."));
        return row(rows);
    }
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
                format!("{}{}", if active { "Playing · " } else { "" }, label),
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
    rows.push(row(versions));
    rows.push(caption(
        "WRITE   ·   Edit the selected line in cells. A vertical line marks the downbeat.",
    ));
    rows.extend(writer(ui, d));
    let timing = match d.run(ui, &[Some(d.updated())], false) {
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
    rows.push(caption(timing));
    rows.push(row(vec![
        action("Hear Direct", |u| u.run_change(false, true)),
        change(if d.solo { "Solo string" } else { "All strings" }, |d| {
            d.solo ^= true
        }),
        action("Hear draft", |u| u.run_change(false, false)),
        action("Save", |u| u.commit_change(true, false)),
        action("Save & use", |u| u.commit_change(true, true)),
    ]));
    rows.push(caption(
        "PRACTISE PAIR   ·   Compare in selection order. Leave all unchecked to play the draft.",
    ));
    rows.push(row(compare));
    rows.push(row(vec![
        caption("Practice bounds in beats · 0 = whole Card"),
        adjust("Lead", d.lead.into(), 0, 128, |d, n| d.lead = n as u8),
        adjust("Landing", d.landing.into(), 0, 128, |d, n| {
            d.landing = n as u8
        }),
    ]));
    rows.push(row(vec![
        adjust("Tempo", d.tempo.into(), 1, 999, |d, n| d.tempo = n as u16),
        adjust("Passes", d.passes as i64, 1, 64, |d, n| {
            d.passes = n as usize
        }),
        adjust("Manual A beats", d.manual[0].into(), 1, 128, |d, n| {
            d.manual[0] = n as u8
        }),
        adjust("Manual B beats", d.manual[1].into(), 1, 128, |d, n| {
            d.manual[1] = n as u8
        }),
        change("Reset", |d| {
            d.rest = 0;
            d.returning = false
        }),
        adjust("Rest beats", d.rest.into(), 0, 128, |d, n| {
            d.rest = n as u8;
            d.returning = false
        }),
        change(
            if d.returning {
                "✓ Play return"
            } else {
                "Play return"
            },
            |d| d.returning = true,
        ),
        action("Practise pair", |u| u.run_change(true, false)),
        button("Stop", UiState::stop_rehearsal),
    ]));
    Box::new(el("div", rows).attr("class", "passage-editor"))
}
