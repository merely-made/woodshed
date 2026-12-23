use super::*;
pub(super) fn writer(ui: &UiState, d: &Draft, count: usize, a: &Card, b: &Card) -> Vec<UiChild> {
    let v = &d.version;
    let mut out = vec![row(vec![
        Box::new(map_state(
            text_field_typed(&d.name).attr("data-woodshed-field", "passage-name"),
            |u: &mut UiState| &mut u.desk.draft.as_mut().unwrap().name,
        )),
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
        choice("Fit", matches!(v.span, Span::Fit { .. }), |d| {
            if matches!(d.version.span, Span::Fit { .. }) {
                return;
            }
            d.version.span = Span::Fit {
                tail: d.limit(),
                head: 0,
            }
        }),
        choice("Insert", matches!(v.span, Span::Insert { .. }), |d| {
            if matches!(d.version.span, Span::Insert { .. }) {
                return;
            }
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
            caption(format!(
                "Fit  ·  {:.2} beats before  /  {:.2} after",
                tail as f32 / v.grid as f32,
                head as f32 / v.grid as f32
            )),
            adjust("Tail cells", tail.into(), 0, 1024, |d, n| {
                if let Span::Fit { tail, .. } = &mut d.version.span {
                    *tail = n as u32
                }
            }),
            adjust("Head cells", head.into(), 0, 1024, |d, n| {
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
            caption(format!(
                "Insert  ·  +{:.2} beats",
                length as f32 / v.grid as f32
            )),
            adjust("Cells", length.into(), 1, 1024, |d, n| {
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

    let l = &v.lines[d.line];
    let count = count.max(1);
    let string = match l.part {
        Part::String(s) => s,
        _ => 0,
    };
    let (event, tone) = match l.part {
        Part::Voice { event, tone } => (event, tone),
        _ => (0, 0),
    };
    out.push(ruler::tag("LINE", "join-section"));
    let mut line_tools = vec![
        change("+ Voice", |d| {
            let mut lane = blank_line();
            lane.part = Part::Voice { event: 0, tone: 0 };
            lane.binding = Binding::Pitch;
            d.line = d.version.lines.len();
            d.version.lines.push(lane);
            d.value = 60;
        }),
        change("Delete line", |d| {
            d.version.lines.remove(d.line);
            if d.version.lines.is_empty() {
                d.version.lines.push(blank_line())
            }
            d.line = 0;
        }),
        choice("String", matches!(l.part, Part::String(_)), move |d| {
            d.line().part = Part::String(string)
        }),
        choice("Voice", matches!(l.part, Part::Voice { .. }), move |d| {
            d.line().part = Part::Voice { event, tone };
            if d.line().binding == Binding::Contact && d.line().events.is_empty() {
                d.line().binding = Binding::Pitch;
                d.value = 60
            }
        }),
    ];
    if matches!(l.part, Part::String(_)) {
        line_tools.extend([
            change("−", move |d| {
                d.line().part = Part::String((string + 1).min(count - 1))
            }),
            caption(part_label(l.part, count)),
            change("+", move |d| {
                d.line().part = Part::String(string.saturating_sub(1))
            }),
        ]);
    } else {
        line_tools.extend([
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
        ]);
    }
    out.push(row(line_tools));
    let mut notes = vec![
        adjust(
            "Cell",
            i64::from(d.step) + 1,
            1,
            d.limit().max(1).into(),
            |d, n| d.step = (n - 1) as u32,
        ),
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
        notes.push(choice(format!("{a:?}"), a == d.attack, move |d| {
            d.attack = a
        }))
    }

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
        if b == Binding::Contact && matches!(l.part, Part::Voice { .. }) {
            continue;
        }
        binds.push(choice(title, l.binding == b, move |d| {
            d.line().binding = b;
            d.value = match b {
                Binding::Pitch => 60,
                Binding::Degree(_) => 1,
                _ => 0,
            }
        }))
    }
    out.push(row(std::mem::take(&mut binds)));
    out.push(ruler::tag("NOTE", "join-section"));
    out.push(row(notes));
    let target = if matches!(v.span,Span::Fit{tail,..} if d.step>=tail) {
        b
    } else {
        a
    };
    let limit = ui
        .stage
        .card_fret_limit(target)
        .unwrap_or(ui.stage.fret_count);
    let (title, lo, hi) = match l.binding {
        Binding::Degree(_) => ("Degree", 1, 35),
        Binding::Contact => ("Fret", 0, i64::from(limit)),
        Binding::Pitch => ("MIDI", 0, 127),
    };
    binds.push(adjust(title, d.value.into(), lo, hi, |d, n| {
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
            d.line()
                .events
                .retain(|e| step < e.at || step >= e.at.saturating_add(e.length))
        }),
    ]);
    out.push(row(binds));
    if l.binding == Binding::Contact {
        let mut tab = vec![caption("Fret"), change("Open", |d| d.enter(Note::Open))];
        for f in target.setting.capo.unwrap_or(0)..=limit {
            tab.push(change(format!("{f}"), move |d| d.enter(Note::Fret(f))))
        }
        out.push(row(tab));
    }
    out
}
