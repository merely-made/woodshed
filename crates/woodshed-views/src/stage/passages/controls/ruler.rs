//! One shared time axis: long passages page in groups of cells. The heavy
//! line belongs to the downbeat, not the first event in the destination.
use super::*;

const PAGE: u32 = 12;
pub(super) fn offset(span: Span) -> u32 {
    match span {
        Span::Fit { tail, .. } => tail,
        Span::Insert { length, .. } => length,
    }
}
fn beat(j: u32, span: Span, grid: u16) -> (String, &'static str) {
    let origin = match span {
        Span::Fit { tail, .. } => i64::from(tail),
        Span::Insert { .. } => 0,
    };
    let delta = i64::from(j) - origin;
    let n = delta.div_euclid(i64::from(grid));
    let sub = delta.rem_euclid(i64::from(grid));
    if sub != 0 {
        return (format!("·{}", sub + 1), "");
    }
    if j == offset(span) {
        return ("B · 1".into(), " downbeat");
    }
    (
        if n < 0 {
            format!("A {n}")
        } else {
            format!(
                "{} {}",
                if matches!(span, Span::Insert { .. }) {
                    "+"
                } else {
                    "B"
                },
                n + 1
            )
        },
        " beat-start",
    )
}
pub(super) fn tag(t: impl Into<String>, class: impl Into<String>) -> UiChild {
    Box::new(el("div", text(t.into())).attr("class", class.into()))
}
pub(super) fn strip(cells: Vec<UiChild>) -> UiChild {
    Box::new(el("div", cells).attr("class", "beat-row"))
}
fn event_at(line: &Line, step: u32) -> Option<&Event> {
    let i = line.events.partition_point(|e| e.at <= step);
    line.events
        .get(i.checked_sub(1)?)
        .filter(|e| step < e.at.saturating_add(e.length))
}
fn select(d: &mut Draft, i: usize, j: u32) {
    if d.line != i {
        d.value = match d.version.lines[i].binding {
            Binding::Degree(_) => 1,
            Binding::Pitch => 60,
            Binding::Contact => 0,
        };
    }
    d.line = i;
    d.step = j;
    if let Some(e) = event_at(&d.version.lines[i], j).copied() {
        d.step = e.at;
        d.length = e.length;
        d.attack = e.attack;
        match e.note {
            Note::Rest => (),
            Note::Fret(f) | Note::Midi(f) => d.value = f,
            Note::Open => d.value = 0,
            Note::Degree {
                number,
                alter,
                octave,
            } => {
                d.value = number;
                d.alter = alter;
                d.octave = octave;
            },
        }
    }
}
fn edge(shape: &diagrams::Shape, s: usize) -> String {
    if s >= shape.count {
        return "·".into();
    }
    let mut values = shape.marks.keys().filter(|(i, _)| *i == s).map(|&(_, f)| f);
    let Some(first) = values.next() else {
        return if shape.marks.is_empty() { "·" } else { "×" }.into();
    };
    if let Some(second) = values.next() {
        return if values.next().is_some() {
            "…".into()
        } else {
            format!("{first} / {second}")
        };
    }
    first.to_string()
}
pub(super) fn score(d: &Draft, a: &diagrams::Shape, b: &diagrams::Shape) -> UiChild {
    let v = &d.version;
    let start = d.step.min(d.limit().saturating_sub(1)) / PAGE * PAGE;
    let end = (start + PAGE).min(d.limit());
    let landing = offset(v.span);
    let mut head = vec![
        tag("STRING", "lane-name"),
        tag("A", "beat-key beat-edge beat-before"),
    ];
    for j in start..end {
        let (label, edge) = beat(j, v.span, v.grid);
        head.push(tag(label, format!("beat-key{edge}")));
    }
    let edge_class = if landing == end {
        "beat-key beat-edge beat-after downbeat"
    } else {
        "beat-key beat-edge beat-after"
    };
    head.push(tag(if landing == end { "B · 1" } else { "B" }, edge_class));
    let mut rows = vec![strip(head)];
    let count = a.count.max(b.count);
    let mut parts = Vec::new();
    // The top row is string 1. Include all matching authored lanes, even if
    // the same part occurs twice; the resolver explains conflicts at Save.
    for s in (0..count).rev() {
        let part = Part::String(s);
        let before = parts.len();
        for (i, l) in v.lines.iter().enumerate().filter(|(_, l)| l.part == part) {
            parts.push((part, Some((i, l))));
        }
        if parts.len() == before {
            parts.push((part, None))
        }
    }
    for (i, l) in v.lines.iter().enumerate() {
        if !matches!(l.part,Part::String(s) if s<count) {
            parts.push((l.part, Some((i, l))))
        }
    }
    for (part, line) in parts {
        let active = line.is_some_and(|(i, _)| i == d.line);
        let name = part_label(part, count);
        let mut cells = vec![tag(
            &name,
            if active {
                "lane-name lane-active"
            } else {
                "lane-name"
            },
        )];
        let side = |shape: &diagrams::Shape| match part {
            Part::String(s) => edge(shape, s),
            _ => "·".into(),
        };
        cells.push(tag(side(a), "beat-key beat-edge beat-before"));
        for j in start..end {
            let note = line.and_then(|(_, l)| event_at(l, j));
            let label = note.map_or("·".into(), |e| {
                if e.at == j {
                    event_label(e)
                } else {
                    "~".into()
                }
            });
            let (_, edge) = beat(j, v.span, v.grid);
            let selected = d.step == j && active;
            let state = match (selected, note.is_some()) {
                (true, true) => " beat-selected beat-written",
                (true, false) => " beat-selected",
                (_, true) => " beat-written",
                _ => "",
            };
            let index = line.map(|(i, _)| i);
            cells.push(Box::new(clickable(
                el("button", text(label))
                    .attr("class", format!("beat-key beat-cell{edge}{state}"))
                    .attr("aria-pressed", selected.to_string())
                    .attr(
                        "aria-label",
                        format!(
                            "{name}, cell {}: {}",
                            j + 1,
                            note.map_or_else(|| "empty".into(), event_label)
                        ),
                    ),
                move |u: &mut UiState, _| {
                    if let Some(d) = &mut u.desk.draft {
                        if u.desk.page != Page::Write {
                            u.desk.page = Page::Write
                        }
                        if let Some(i) = index {
                            if i < d.version.lines.len() {
                                select(d, i, j)
                            }
                        } else {
                            d.select_part(part);
                            d.step = j
                        }
                        u.desk.message.clear();
                    }
                },
            )));
        }
        cells.push(tag(side(b), edge_class));
        rows.push(strip(cells))
    }
    let paging = (d.limit() > PAGE).then(|| {
        row(vec![
            change("Earlier", move |d| d.step = start.saturating_sub(PAGE)),
            caption(format!("Cells {}–{} of {}", start + 1, end, d.limit())),
            change("Later", move |d| {
                d.step = end.min(d.limit().saturating_sub(1))
            }),
        ])
    });
    Box::new(
        el(
            "div",
            (paging, el("div", rows).attr("class", "beat-scroll")),
        )
        .attr("class", "beat-grid"),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fractional_tail_counts_back_from_downbeat() {
        let span = Span::Fit { tail: 3, head: 2 };
        assert_eq!(beat(0, span, 2).0, "·2");
        assert_eq!(beat(1, span, 2).0, "A -1");
        assert_eq!(beat(3, span, 2).0, "B · 1");
        assert_eq!(
            beat(
                0,
                Span::Insert {
                    length: 3,
                    bpm: 120,
                    beats_per_bar: 4
                },
                2
            )
            .0,
            "+ 1"
        );
    }
}
