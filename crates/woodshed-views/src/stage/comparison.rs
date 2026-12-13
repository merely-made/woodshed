use super::passages::{button, row};
use super::*;
use std::collections::BTreeSet;
use woodshed_core::comparisons::{self, Match};

#[derive(Default)]
pub(super) struct Comparison {
    by_degree: bool,
    width: u8,
    pinned: Option<KeyedCatalogRef>,
    focus: Option<KeyedCatalogRef>,
    pub(super) highlight: Option<u8>,
    group: u8,
    all: bool,
    hidden: BTreeSet<(KeyedCatalogRef, KeyedCatalogRef)>,
    cached: std::cell::RefCell<Option<(KeyedCatalogRef, Vec<Match>)>>,
}
impl UiState {
    pub(super) fn candidate_key(&self) -> Option<KeyedCatalogRef> {
        self.related_hover
            .and_then(|t| self.stage.keyed_related(t))
            .or_else(|| self.comparison.focus.clone())
            .or_else(|| self.comparison.pinned.clone())
    }
    fn candidate_card(&self) -> Option<Card> {
        let mut c = self.candidate_key()?.to_card()?;
        c.setting.instrument = self.stage.tuning().instrument.to_string();
        c.setting.tuning = Some(self.stage.tuning().name);
        Some(c)
    }
    pub(crate) fn comparison_dots(&self) -> Vec<woodshed_core::FretDot> {
        let mut dots = self.stage.dots();
        if !matches!(self.stage.lens, Lens::Scales | Lens::Chords) {
            return dots;
        }
        for card in [self.current_card(), self.candidate_card().as_ref()]
            .into_iter()
            .flatten()
        {
            if !self.same_neck(card) {
                continue;
            }
            for d in self.stage.dots_for_card(card) {
                if d.fret >= self.stage.fret_start
                    && d.fret <= self.stage.fret_count
                    && !dots
                        .iter()
                        .any(|n| n.string_index == d.string_index && n.fret == d.fret)
                {
                    dots.push(d)
                }
            }
        }
        dots
    }
    fn same_neck(&self, c: &Card) -> bool {
        c.setting
            .tuning
            .as_ref()
            .is_none_or(|n| n == &self.stage.tuning().name)
            && (c.setting.instrument.is_empty()
                || c.setting.instrument == self.stage.tuning().instrument.to_string())
            && c.setting.capo.unwrap_or(0) == 0
    }
    pub(crate) fn layers(&self) -> [BTreeSet<(usize, u8)>; 2] {
        [self.current_card(), self.candidate_card().as_ref()].map(|card| {
            card.filter(|c| self.same_neck(c))
                .map(|c| {
                    self.stage
                        .dots_for_card(c)
                        .into_iter()
                        .map(|d| (d.string_index, d.fret))
                        .collect()
                })
                .unwrap_or_default()
        })
    }
    fn audition_candidate(&mut self) {
        if let Some(c) = self.candidate_card() {
            match self
                .stage
                .card_sounding_pitches_at_tempo(&c, self.transport.bpm)
            {
                Ok(p) => self.request_observed_preview(
                    p,
                    KeyedCatalogRef::from_card(&c).map(|k| k.wire_key()),
                    self.stage.catalog_id(),
                    None,
                ),
                Err(e) => self.card_timing_notice = Some(e.to_string()),
            }
        }
    }
}

pub(super) fn grid(ui: &UiState, cards: &[&Card]) -> UiChild {
    let rows = cards
        .iter()
        .map(|c| comparisons::cells(c))
        .collect::<Vec<_>>();
    let root = rows.first().and_then(|r| r.first()).map_or(0, |n| n.pc);
    let by_degree = ui.comparison.by_degree;
    let column = |n: &comparisons::Cell| {
        if by_degree {
            n.degree
        } else {
            (n.pc + 12 - root) % 12
        }
    };
    let cols = rows.iter().flatten().map(column).collect::<BTreeSet<_>>();
    let lines = rows
        .iter()
        .zip(cards)
        .map(|(row, card)| {
            let cells = cols
                .iter()
                .map(|&i| {
                    let group = row.iter().filter(|n| column(n) == i).collect::<Vec<_>>();
                    let pc = group.first().map(|n| n.pc);
                    let label = if group.is_empty() {
                        "·".into()
                    } else {
                        group
                            .iter()
                            .map(|n| n.label.as_str())
                            .collect::<Vec<_>>()
                            .join("/")
                    };
                    Box::new(clickable(
                        el("button", text(label)).attr(
                            "class",
                            if pc.is_some() && pc == ui.comparison.highlight {
                                "cmp-note t-hear"
                            } else {
                                "cmp-note"
                            },
                        ),
                        move |ui: &mut UiState, _| {
                            ui.comparison.highlight =
                                pc.filter(|p| Some(*p) != ui.comparison.highlight)
                        },
                    )) as UiChild
                })
                .collect::<Vec<_>>();
            Box::new(
                el(
                    "div",
                    (
                        el("div", text(card.label.clone())).attr("class", "cmp-name"),
                        el("div", cells).attr("class", "cmp-cells"),
                    ),
                )
                .attr("class", "cmp-line"),
            ) as UiChild
        })
        .collect::<Vec<_>>();
    Box::new(el("div", lines).attr("class", "cmp-grid"))
}
pub(super) fn panel(ui: &UiState) -> UiChild {
    let Some(base) = ui.stage.card_from_lens() else {
        return Box::new(el("div", ()));
    };
    let Some(source) = KeyedCatalogRef::from_card(&base) else {
        return Box::new(el("div", ()));
    };
    let cmp = &ui.comparison;
    let mut cache = cmp.cached.borrow_mut();
    if cache.as_ref().is_none_or(|(k, _)| *k != source) {
        *cache = Some((source.clone(), comparisons::matches(&base)))
    }
    let matches = &cache.as_ref().unwrap().1;
    let mut controls = vec![button(
        if cmp.by_degree {
            "Align: degree"
        } else {
            "Align: note"
        },
        |u| u.comparison.by_degree ^= true,
    )];
    if ui.stage.lens == Lens::Scales {
        let width = cmp.width.max(4);
        controls.push(button(format!("Width {width}"), move |u| {
            u.comparison.width = if width >= 8 { 4 } else { width + 1 }
        }));
        controls.push(button("Whole neck", |u| u.stage.choose_position(None)));
        for pos in ui.stage.positions(width) {
            let selected = ui.stage.chosen_position() == Some(&pos);
            controls.push(button(
                format!("{}{}", if selected { "✓ " } else { "" }, pos.pattern),
                move |u| u.stage.choose_position(Some(pos.clone())),
            ))
        }
    }
    let mut groups = Vec::new();
    for (i, title) in ["Same notes", "Inside", "Contains", "One moves", "Moved"]
        .iter()
        .enumerate()
    {
        let count = matches.iter().filter(|m| m.rank.0 == i as u8).count();
        if count > 0 {
            groups.push(button(
                format!(
                    "{}{} {count}",
                    if cmp.group == i as u8 { "✓ " } else { "" },
                    title
                ),
                move |u| {
                    u.comparison.group = i as u8;
                    u.comparison.all = false
                },
            ))
        }
    }
    let mut choices = Vec::new();
    let mut rows = matches
        .iter()
        .filter(|m| m.rank.0 == cmp.group && !cmp.hidden.contains(&(source.clone(), m.key.clone())))
        .peekable();
    for m in rows.by_ref().take(if cmp.all { usize::MAX } else { 5 }) {
        let key = m.key.clone();
        let focus = key.clone();
        let hover = key.clone();
        let name = format!("{} · {}", key.label().unwrap_or_default(), m.reason);
        choices.push(Box::new(cambium::on_hover(
            on_focus(
                clickable(
                    el("button", text(name)).attr("class", "t-btn"),
                    move |u: &mut UiState, _| u.comparison.pinned = Some(key.clone()),
                ),
                move |u: &mut UiState, e: FocusEvent| {
                    u.comparison.focus = (e.phase == FocusPhase::Gained).then(|| focus.clone());
                },
            ),
            move |u: &mut UiState, e: cambium::HoverEvent| match e.phase {
                cambium::HoverPhase::Enter | cambium::HoverPhase::Move => {
                    u.comparison.focus = Some(hover.clone())
                },
                cambium::HoverPhase::Leave => {
                    if u.comparison.focus.as_ref() == Some(&hover) {
                        u.comparison.focus = None
                    }
                },
            },
        )) as UiChild);
    }
    if rows.peek().is_some() || cmp.all {
        choices.push(button(if cmp.all { "Less" } else { "Show all" }, |u| {
            u.comparison.all ^= true
        }))
    }
    let candidate = ui.candidate_card();
    let mut cards = vec![&base];
    if let Some(c) = ui.current_card() {
        cards.push(c)
    }
    if let Some(c) = &candidate {
        cards.push(c);
        choices.push(button("Hear", UiState::audition_candidate));
        choices.push(button("Add candidate", |u| {
            if let Some(card) = u.candidate_card() {
                u.set.push(card)
            }
        }));
        let key = KeyedCatalogRef::from_card(c).unwrap();
        choices.push(button("Hide", move |u| {
            u.comparison.hidden.insert((source.clone(), key.clone()));
            u.comparison.pinned = None
        }));
        choices.push(button("Clear", |u| u.comparison.pinned = None));
    }
    if !cmp.hidden.is_empty() {
        choices.push(button("Restore hidden", |u| u.comparison.hidden.clear()))
    }
    Box::new(
        el(
            "div",
            (row(controls), grid(ui, &cards), row(groups), row(choices)),
        )
        .attr("class", "cmp-panel"),
    )
}
