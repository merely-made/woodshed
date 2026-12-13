use super::*;
use woodshed_core::shape_movement::ShapeStringMovement;

pub(super) fn movement(ui: &UiState, a: &Card, b: &Card) -> UiChild {
    let mut result = Vec::new();
    let count = ui
        .stage
        .card_shape_geometry(a)
        .map_or(ui.stage.string_count(), |g| g.string_count);
    if let Ok(m) = ui.stage.compare_cards(a, b) {
        for item in m.per_string {
            let s = count.saturating_sub(item.string_index());
            let action = match item {
                ShapeStringMovement::Held { .. } => "same contact".to_owned(),
                ShapeStringMovement::Moved {
                    from_fret, to_fret, ..
                } => format!("{from_fret} → {to_fret}"),
                ShapeStringMovement::Added { .. } => "added".to_owned(),
                ShapeStringMovement::Dropped { .. } => "dropped".to_owned(),
            };
            result.push(caption(format!("s{s} · {action}")));
        }
    } else {
        result.push(caption(
            "Select two shapes in the same tuning to compare string movement.",
        ));
    }
    row(result)
}

pub(super) fn placement_warnings(ui: &UiState, p: Pair, v: &Version, rows: &mut Vec<UiChild>) {
    let Span::Insert { length, bpm, .. } = v.span else {
        return;
    };
    let Some(i) = ui.set.index_of(p.from) else {
        return;
    };
    if ui.set.id_at(i + 1) != Some(p.to)
        && !(ui.set.loop_mode == woodshedding::rehearsal::LoopMode::All
            && i + 1 == ui.set.cards.len()
            && ui.set.id_at(0) == Some(p.to))
    {
        return;
    }
    let id = woodshed_core::loop_plan::LoopSegmentId {
        set: ui.working_sets.active_id,
        card: p.from,
    };
    let beats = f64::from(length) / f64::from(v.grid);
    let extra = beats * 60. / f64::from(bpm);
    let c = &ui.set.cards[i];
    let tempo = c.timing.bpm.unwrap_or(ui.looper.inherited_bpm);
    if let Some(a) = &ui.set.progression_arrangement {
        let span = |card| {
            a.alignment
                .cards
                .iter()
                .find(|x| x.card == card)?
                .placement
                .as_ref()
                .map(|x| x.span)
        };
        if let (Some(from), Some(to)) = (span(p.from), span(p.to)) {
            let gap = to
                .start
                .saturating_sub(from.start.saturating_add(from.length));
            if f64::from(gap) * 60. / (4. * f64::from(tempo)) + 1e-8 < extra {
                rows.push(caption(format!("{} · insertion needs {extra:.3}s. Realign the fixed score placements; music retained.",v.name)))
            }
        }
    }
    let duration = match c.timing.hold {
        Hold::Seconds(n) => Some(f64::from(n) + extra),
        Hold::Bars(n) => {
            Some(f64::from(n) * f64::from(ui.looper.beats) * 60. / f64::from(tempo) + extra)
        },
        _ => None,
    };
    let differs = |seconds: Option<f64>, bpm: f32, beats: u8, bars: u8| {
        duration.is_none()
            || seconds != duration
            || bpm != tempo
            || beats != ui.looper.beats
            || bars != 0
    };
    if ui
        .loop_captures
        .takes
        .iter()
        .any(|t| t.id == id && differs(t.seconds, t.bpm, t.beats, t.bars))
        || ui.recorder_links.links.iter().any(|t| {
            t.id == id
                && differs(
                    t.timing.seconds,
                    t.timing.bpm,
                    t.timing.beats,
                    t.timing.bars,
                )
        })
    {
        rows.push(caption(format!(
            "{} · original take kept. Realign its clock before playing it with this insertion.",
            v.name
        )))
    }
}
