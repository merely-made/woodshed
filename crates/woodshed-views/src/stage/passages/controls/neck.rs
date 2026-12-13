//! The workbench neck uses the physical setup under the time cursor. It
//! doesn't change the catalog neck or reuse the Stage leaf's hit bounds.
use super::*;
use woodshedding::pitch::{Pitch, Spelling};

pub(super) fn view(
    ui: &UiState,
    d: &Draft,
    a: &Card,
    b: &Card,
    left: &diagrams::Shape,
    right: &diagrams::Shape,
) -> UiChild {
    let after = matches!(d.version.span,Span::Fit{tail,..} if d.step>=tail);
    let c = if after { b } else { a };
    let ctx = woodshedding::card_shapes::ShapeContext {
        tuning: ui.stage.tuning(),
        fret_start: ui.stage.fret_start,
        fret_count: ui.stage.fret_count,
    };
    let Ok(tuning) = ctx.resolve_card_tuning(c) else {
        return caption("The selected Card's tuning is unavailable.");
    };
    // The same fret isn't the same note on a different setup. Don't
    // spell the other endpoint's contacts using this Card's tuning.
    let shared_setup = ctx
        .resolve_card_tuning(if after { a } else { b })
        .ok()
        .as_ref()
        == Some(&tuning);
    let limit = tuning.instrument.standard_fret_count();
    let capo = c.setting.capo.unwrap_or(0);
    let mut rows = vec![];
    let writing = ui.desk.page == Page::Write && ui.desk.neck;
    let selected = &d.version.lines[d.line];
    let mut heading = vec![ruler::tag("FRET", "join-string")];
    for f in 0..=limit {
        heading.push(ruler::tag(f.to_string(), "join-fret"))
    }
    rows.push(ruler::strip(heading));
    for (s, p) in tuning.strings.iter().enumerate().rev() {
        let number = tuning.string_count() - s;
        let mut cells = vec![ruler::tag(format!("{number}   {p}"), "join-string")];
        for f in 0..=limit {
            let from = (!after || shared_setup) && left.marks.contains_key(&(s, f));
            let to = (after || shared_setup) && right.marks.contains_key(&(s, f));
            let color = match (from, to) {
                (true, true) => " join-fret-both",
                (true, false) => " join-fret-a",
                (false, true) => " join-fret-b",
                _ => "",
            };
            let picked = selected.part == Part::String(s)
                && selected.events.iter().any(|e| {
                    matches!(e.note,Note::Fret(x) if x==f) || e.note == Note::Open && f == capo
                });
            let class = format!(
                "join-fret{color}{}",
                if picked { " join-fret-picked" } else { "" }
            );
            let n = Pitch::from_midi(p.midi() + i32::from(f), Spelling::Sharps);
            let name = if from || to || picked || writing {
                format!("{}{}", n.name, n.accidental)
            } else {
                "·".into()
            };
            if writing && f >= capo {
                cells.push(Box::new(clickable(
                    el("button", text(name))
                        .attr("class", class)
                        .attr("aria-label", format!("String {number}, fret {f}, {n}")),
                    move |u: &mut UiState, _| {
                        u.write_contact(s, f);
                    },
                )));
            } else {
                cells.push(ruler::tag(name, class))
            }
        }
        rows.push(ruler::strip(cells));
    }
    let mut key = vec![
        caption(format!(
            "{}  ·  {}  ·  capo {capo}",
            if after { "B" } else { "A" },
            tuning.name
        )),
        ruler::tag("A", "join-fret-a join-key"),
        ruler::tag("Both", "join-fret-both join-key"),
        ruler::tag("B", "join-fret-b join-key"),
    ];
    if !shared_setup {
        key.push(caption(
            "Different tunings · showing the setup at this cell only",
        ))
    }
    if ui.desk.page == Page::Write && selected.binding == Binding::Contact {
        key.push(button(
            if writing {
                "Stop neck input"
            } else {
                "Write on neck"
            },
            |u| u.desk.neck ^= true,
        ));
    }
    Box::new(
        el(
            "div",
            (row(key), el("div", rows).attr("class", "join-neck")),
        )
        .attr("class", "join-neck-panel"),
    )
}
