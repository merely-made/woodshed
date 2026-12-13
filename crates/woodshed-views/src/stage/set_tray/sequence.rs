use super::*;
pub(in super::super) fn sequence(ui: &UiState) -> UiChild {
    let mut cards: Vec<UiChild> = ui
        .set
        .cards
        .iter()
        .enumerate()
        .map(|(index, card)| {
            let class = if index == ui.set.cursor {
                "set-card set-card-active"
            } else {
                "set-card"
            };
            let tuning = card.setting.tuning.as_deref().unwrap_or("default tuning");
            Box::new(clickable(
                el(
                    "div",
                    (
                        super::super::diagrams::Shape::card(ui, card).diagram(),
                        el(
                            "div",
                            (
                                el(
                                    "div",
                                    text(format!("{} · {}", index + 1, card.material.tag())),
                                )
                                .attr("class", "set-card-kind"),
                                el("div", text(card.label.clone())).attr("class", "set-card-title"),
                                el(
                                    "div",
                                    text(format!(
                                        "{} · {} · {}",
                                        touch_label(&card.touch),
                                        hold_label(&card.timing.hold),
                                        tuning,
                                    )),
                                )
                                .attr("class", "set-card-meta"),
                                el("div", text(source_label(&card.from)))
                                    .attr("class", "set-card-source"),
                            ),
                        )
                        .attr("class", "set-info"),
                    ),
                )
                .attr("role", "button")
                .attr("aria-label", format!("Card {}: {}", index + 1, card.label))
                .attr("aria-pressed", (index == ui.set.cursor).to_string())
                .attr("class", class),
                move |ui: &mut UiState, _| {
                    ui.set.cursor = index;
                    ui.set_graph_card_expanded = true;
                },
            )) as UiChild
        })
        .collect();

    for i in (1..ui.set.cards.len()).rev() {
        let pair = woodshedding::passage::Pair {
            from: ui.set.cards[i - 1].id,
            to: ui.set.cards[i].id,
        };
        let name = ui
            .set
            .transition(pair)
            .and_then(|t| t.active())
            .map_or("Direct", |v| &v.name);
        let label = format!("{i} → {} · {name}", i + 1);
        let selected = ui.editing_pair() == Some(pair);
        let class = if selected {
            "t-btn join-link join-link-on"
        } else {
            "t-btn join-link"
        };
        cards.insert(
            i,
            Box::new(clickable(
                el("button", text(label))
                    .attr("class", class)
                    .attr("aria-pressed", selected.to_string())
                    .attr(
                        "aria-label",
                        format!(
                            "{} to {}, {name}",
                            ui.set.cards[i - 1].label,
                            ui.set.cards[i].label
                        ),
                    ),
                move |u: &mut UiState, _| u.open_change(pair),
            )),
        );
    }
    if cards.is_empty() {
        Box::new(
            el("div", text("Stage catalog material to build this Set.")).attr("class", "set-empty"),
        )
    } else {
        Box::new(el("div", cards).attr("class", "set-cards"))
    }
}
