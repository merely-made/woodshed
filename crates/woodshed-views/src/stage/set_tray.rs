use cambium::{
    GraphCanvasEvent, ResizeBounds, clickable, el, graph_canvas, map_state, resize_handle, select,
    text, text_field,
};
use woodshed_core::arrangement::GraphArrangement;
use woodshed_core::settings::{
    MAX_SET_GRAPH_HEIGHT, MAX_SET_GRAPH_WIDTH, MIN_SET_GRAPH_HEIGHT, MIN_SET_GRAPH_WIDTH,
};
use woodshed_core::stage_scene::StageInstanceRef;
use woodshed_core::storage::AppSection;
use woodshedding::rehearsal::{Hold, LoopMode, Recipe, SetGraphEdgeKind, Touch};

use super::{
    UiChild, UiState, context, set_graph_relation_choices, set_graph_snapshot,
    set_graph_swatch_from_snapshot,
};

/// Label for one relation family's visibility toggle. The family is named, so
/// adding the harmonic or evidence layer reads as another entry rather than a
/// second unexplained switch.
fn relation_toggle_label(ui: &UiState, kind: SetGraphEdgeKind) -> String {
    let state = if ui.app_settings.stage.shows_relation(kind) {
        "on"
    } else {
        "off"
    };
    format!("{} edges: {state}", kind.label())
}

fn hold_label(hold: &Hold) -> String {
    match hold {
        Hold::Manual => "manual".into(),
        Hold::Bars(n) => format!("{n} bars"),
        Hold::Seconds(seconds) => format!("{seconds:.0}s"),
        Hold::Reps(reps) => format!("{reps} reps"),
    }
}

fn touch_label(touch: &Touch) -> String {
    match touch {
        Touch::Block => "block".into(),
        Touch::Arpeggiate { direction, .. } => format!("arp {}", direction.label()),
        Touch::Walk => "walk".into(),
    }
}

fn source_label(source: &Option<Recipe>) -> String {
    match source {
        Some(Recipe::Progression { name, .. }) => format!("from {name}"),
        Some(Recipe::Exercise { name }) => format!("from {name}"),
        Some(Recipe::PracticeSet { name }) => format!("from {name}"),
        Some(Recipe::Song { name, bar }) => format!("from {name} · bar {}", bar + 1),
        Some(Recipe::Suggestion { source, .. }) => format!("suggested by {source}"),
        None => "staged directly".into(),
    }
}

pub(super) fn card_editor(ui: &UiState) -> UiChild {
    if ui.set.cards.is_empty() {
        return Box::new(el("div", ()));
    }
    let cursor = ui.set.cursor.min(ui.set.cards.len() - 1);
    let card = &ui.set.cards[cursor];
    let bpm = card
        .timing
        .bpm
        .map(|value| format!("{value:.0} bpm"))
        .unwrap_or_else(|| "transport bpm".into());
    let window = card
        .setting
        .fret_window
        .map(|value| format!("frets {}-{}", value.start, value.start + value.span))
        .unwrap_or_else(|| "whole neck".into());
    Box::new(
        el(
            "div",
            (
                el("div", text("Selected Card")).attr("class", "set-editor-label"),
                ui.selected_timing_interpretation().map(|notice| {
                    el("div", text(notice))
                        .attr("class", "card-timing-interpretation")
                        .attr("role", "status")
                }),
                clickable(
                    el("button", text("Hear selected Card"))
                        .attr("class", "t-btn t-hear card-hear"),
                    |ui: &mut UiState, _| ui.request_card_preview(),
                ),
                // Rename: the buffer is kept in step with this card's label by
                // UiState::sync_card_rename, so typing here renames the card.
                el(
                    "div",
                    map_state(text_field(&ui.card_rename), |ui: &mut UiState| {
                        &mut ui.card_rename
                    }),
                )
                .attr("class", "card-rename"),
                el(
                    "div",
                    (
                        clickable(
                            el("div", text(format!("Touch: {}", touch_label(&card.touch))))
                                .attr("class", "t-btn"),
                            |ui: &mut UiState, _| ui.cycle_card_touch(),
                        ),
                        clickable(
                            el(
                                "div",
                                text(format!("Hold: {}", hold_label(&card.timing.hold))),
                            )
                            .attr("class", "t-btn"),
                            |ui: &mut UiState, _| ui.cycle_card_hold(),
                        ),
                        clickable(
                            el("div", text("-")).attr("class", "t-btn t-narrow"),
                            |ui: &mut UiState, _| ui.nudge_card_bpm(-5.0),
                        ),
                        el("div", text(bpm)).attr("class", "t-readout"),
                        clickable(
                            el("div", text("+")).attr("class", "t-btn t-narrow"),
                            |ui: &mut UiState, _| ui.nudge_card_bpm(5.0),
                        ),
                        clickable(
                            el("div", text("<")).attr("class", "t-btn t-narrow"),
                            |ui: &mut UiState, _| ui.shift_card_window(-1),
                        ),
                        el("div", text(window)).attr("class", "t-readout"),
                        clickable(
                            el("div", text(">")).attr("class", "t-btn t-narrow"),
                            |ui: &mut UiState, _| ui.shift_card_window(1),
                        ),
                        clickable(
                            el("div", text("Free position")).attr("class", "t-btn"),
                            |ui: &mut UiState, _| ui.clear_card_window(),
                        ),
                    ),
                )
                .attr("class", "card-control-row"),
                super::guitar::card_setup(ui, cursor),
                super::shapes::controls(ui),
                el(
                    "div",
                    (
                        super::connected::panel(ui),
                        super::connected_scales::panel(ui),
                        super::scale_patterns::panel(ui),
                        super::chord_approaches::panel(ui),
                    ),
                )
                .attr("class", "card-explanation-section"),
            ),
        )
        .attr("class", "set-editor"),
    )
}

fn graph_node_card(ui: &UiState) -> UiChild {
    if !ui.set_graph_card_expanded || ui.set.cards.is_empty() {
        return Box::new(el("div", ()));
    }
    Box::new(
        el(
            "div",
            (
                clickable(
                    el("div", text("Collapse card")).attr("class", "t-btn graph-card-collapse"),
                    |ui: &mut UiState, _| ui.set_graph_card_expanded = false,
                ),
                card_editor(ui),
            ),
        )
        .attr("class", "set-graph-selected-card"),
    )
}

pub(super) fn view(ui: &UiState) -> UiChild {
    let loop_label = match ui.set.loop_mode {
        LoopMode::Off => "Loop set: off",
        LoopMode::All => "Loop set: all",
        LoopMode::Card => "Loop set: current Card",
    };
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
                        el("div", text(source_label(&card.from))).attr("class", "set-card-source"),
                    ),
                )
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
        cards.insert(
            i,
            super::passages::button(format!("{i} → {} · {name}", i + 1), move |u| {
                u.open_change(pair)
            }),
        );
    }
    let body: UiChild = if cards.is_empty() {
        Box::new(
            el("div", text("Stage catalog material to build this Set.")).attr("class", "set-empty"),
        )
    } else {
        Box::new(el("div", cards).attr("class", "set-cards"))
    };
    let snapshot = set_graph_snapshot(ui);
    let swatch = set_graph_swatch_from_snapshot(&snapshot, ui, ui.set_tray_expanded);
    let graph_size = (swatch.width, swatch.height);
    let event_snapshot = snapshot.clone();
    let graph = graph_canvas(
        &swatch,
        move |ui: &mut UiState, event: GraphCanvasEvent<StageInstanceRef>| {
            ui.handle_set_graph_event(&event_snapshot, event);
        },
    );
    let relation_choices = set_graph_relation_choices(&snapshot, ui);
    let arrangement_names = GraphArrangement::ALL
        .iter()
        .map(|arrangement| arrangement.label())
        .collect::<Vec<_>>();
    let arrangement_picker = map_state(
        select(&ui.set_arrangement_dd, &arrangement_names),
        |ui: &mut UiState| &mut ui.set_arrangement_dd,
    );
    let reading_label = ui.app_settings.stage.set_graph_reading.label();
    let context_label = if ui.app_settings.stage.context.enabled {
        format!(
            "Context: on · {} shown / {} limit",
            snapshot
                .nodes
                .iter()
                .filter(|node| !node.foreground)
                .count(),
            ui.app_settings.stage.context.node_limit()
        )
    } else {
        "Context: off".to_string()
    };
    let visible_relations = relation_choices
        .iter()
        .filter(|relation| relation.visible)
        .count();
    let relation_rows: Vec<UiChild> = relation_choices
        .iter()
        .cloned()
        .map(|choice| {
            let identity = choice.identity.clone();
            let wire_key = super::stage_relation_identity_wire_key(&identity);
            let toggle_snapshot = snapshot.clone();
            let toggle_class = if choice.visible {
                "set-relation-toggle set-relation-toggle-on"
            } else {
                "set-relation-toggle"
            };
            Box::new(
                el(
                    "div",
                    (
                        clickable(
                            el("div", text(if choice.visible { "Shown" } else { "Hidden" }))
                                .attr("class", toggle_class)
                                .attr("aria-pressed", choice.visible.to_string()),
                            move |ui: &mut UiState, _| {
                                ui.toggle_set_graph_relation(&toggle_snapshot, identity.clone());
                            },
                        ),
                        el(
                            "div",
                            (
                                el("div", text(choice.pair)).attr("class", "set-relation-pair"),
                                el(
                                    "div",
                                    text(format!(
                                        "{} · {} · {}%",
                                        choice.relation, choice.authority, choice.weight
                                    )),
                                )
                                .attr("class", "set-relation-kind"),
                                el("div", text(choice.explanation))
                                    .attr("class", "set-relation-explanation"),
                            ),
                        )
                        .attr("class", "set-relation-copy"),
                    ),
                )
                .attr("class", "set-relation-row")
                .attr("data-relation-key", wire_key),
            ) as UiChild
        })
        .collect();
    let hide_snapshot = snapshot.clone();
    let relation_inventory: UiChild = Box::new(
        el(
            "div",
            (
                el(
                    "div",
                    (
                        el(
                            "div",
                            text(format!(
                                "Relations · {visible_relations} of {} shown",
                                relation_choices.len()
                            )),
                        )
                        .attr("class", "set-relation-heading"),
                        clickable(
                            el("div", text("Show all")).attr("class", "t-btn"),
                            |ui: &mut UiState, _| ui.show_all_set_graph_relations(),
                        ),
                        clickable(
                            el("div", text("Hide all")).attr("class", "t-btn"),
                            move |ui: &mut UiState, _| {
                                ui.hide_all_set_graph_relations(&hide_snapshot);
                            },
                        ),
                    ),
                )
                .attr("class", "set-relation-toolbar"),
                el("div", relation_rows).attr("class", "set-relation-list"),
            ),
        )
        .attr("class", "set-relation-inventory"),
    );
    let relation_detail: UiChild = ui
        .set_graph_relation
        .and_then(|reference| snapshot.relation_detail(reference))
        .map(|relation| {
            Box::new(
                el(
                    "div",
                    text(format!(
                        "Selected · {} · {} · {}% · {}",
                        relation.label, relation.authority, relation.weight, relation.explanation
                    )),
                )
                .attr("class", "set-graph-relation"),
            ) as UiChild
        })
        .unwrap_or_else(|| {
            let message = ui.set_graph_relation.and_then(|reference| {
                let relation = snapshot.scene_relation_detail(reference)?;
                let from = snapshot
                    .nodes
                    .iter()
                    .find(|node| node.id == relation.from)?;
                let to = snapshot.nodes.iter().find(|node| node.id == relation.to)?;
                Some(format!(
                    "{} · {} · {}",
                    from.label, relation.label, to.label
                ))
            });
            Box::new(
                el("div", text(message.unwrap_or_default())).attr("class", "set-graph-relation"),
            ) as UiChild
        });
    let relation_detail = if ui.set_graph_opened_link.is_some() {
        Box::new(
            el(
                "div",
                (relation_detail, super::related::opened_claims_link(ui)),
            )
            .attr("class", "set-generated-claim-inspection"),
        ) as UiChild
    } else {
        relation_detail
    };
    let content: UiChild = if ui.set_tray_expanded {
        let graph_card = graph_node_card(ui);
        let resize = resize_handle(
            graph_size,
            ResizeBounds::new(
                MIN_SET_GRAPH_WIDTH,
                MIN_SET_GRAPH_HEIGHT,
                MAX_SET_GRAPH_WIDTH,
                MAX_SET_GRAPH_HEIGHT,
            ),
            "Resize Set graph. Use arrow keys, Home, or End.",
            |ui: &mut UiState, event| {
                let (width, height) = event.size();
                ui.app_settings.stage.resize_set_graph(width, height);
            },
        );
        let graph_stack = el("div", (graph, context::labels(ui, &swatch)))
            .attr("class", "set-graph-canvas-stack")
            .attr(
                "style",
                format!("width:{}px;height:{}px;", graph_size.0, graph_size.1),
            );
        let resize_grip = el("div", resize).attr("class", "set-graph-resize-grip");
        let canvas_row =
            el("div", (graph_stack, resize_grip)).attr("class", "set-graph-canvas-row");
        Box::new(el(
            "div",
            (
                el(
                    "div",
                    (
                        el(
                            "div",
                            (
                                el("div", text("Set graph")).attr("class", "set-graph-heading"),
                                clickable(
                                    el("div", text(format!("Arrangement: {reading_label}")))
                                        .attr("class", "t-btn set-graph-reading")
                                        .attr("data-action", "stage-graph-reading"),
                                    |ui: &mut UiState, _| {
                                        let reading =
                                            ui.app_settings.stage.set_graph_reading.next();
                                        ui.set_graph_reading(reading);
                                    },
                                ),
                                clickable(
                                    el("div", text(context_label.clone()))
                                        .attr("class", "t-btn set-graph-reading")
                                        .attr("data-action", "stage-context-toggle"),
                                    |ui: &mut UiState, _| {
                                        ui.app_settings.stage.context.enabled =
                                            !ui.app_settings.stage.context.enabled;
                                    },
                                ),
                                (ui.app_settings.stage.set_graph_reading
                                    == woodshed_core::settings::StageGraphReading::Set)
                                    .then(|| {
                                        el("div", text("Layout"))
                                            .attr("class", "set-graph-layout-label")
                                    }),
                                (ui.app_settings.stage.set_graph_reading
                                    == woodshed_core::settings::StageGraphReading::Set)
                                    .then(|| arrangement_picker),
                            ),
                        )
                        .attr("class", "set-graph-toolbar"),
                        el("div", (canvas_row, graph_card, context::panel(ui)))
                            .attr("class", "set-graph-inspection"),
                        relation_detail,
                        relation_inventory,
                        el(
                            "div",
                            clickable(
                                el(
                                    "div",
                                    text(relation_toggle_label(ui, SetGraphEdgeKind::Next)),
                                )
                                .attr("class", "t-btn"),
                                |ui: &mut UiState, _| {
                                    ui.app_settings
                                        .stage
                                        .toggle_relation(SetGraphEdgeKind::Next);
                                    ui.set_graph_relation = None;
                                },
                            ),
                        )
                        .attr("class", "set-graph-controls"),
                    ),
                )
                .attr("class", "set-graph")
                .attr("style", "width:100%;"),
                body,
            ),
        ))
    } else {
        Box::new(el("div", graph).attr("class", "set-graph set-graph-compact"))
    };

    Box::new(
        el(
            "section",
            (
                el(
                    "div",
                    (
                        el("div", text(format!("Set · {} cards", ui.set.cards.len())))
                            .attr("class", "set-heading"),
                        super::suggestions::ask_button(ui),
                        clickable(
                            el(
                                "div",
                                text(if ui.set_tray_expanded {
                                    "Collapse"
                                } else {
                                    "Expand"
                                }),
                            )
                            .attr("class", "t-btn"),
                            |ui: &mut UiState, _| {
                                ui.set_tray_expanded = !ui.set_tray_expanded;
                            },
                        ),
                        clickable(
                            el("button", text(loop_label))
                                .attr("class", "t-btn set-loop-mode")
                                .attr("aria-label", format!("Set loop mode: {loop_label}")),
                            |ui: &mut UiState, _| ui.cycle_set_loop_mode(),
                        ),
                        clickable(
                            el("div", text("←")).attr("class", "t-btn t-narrow"),
                            |ui: &mut UiState, _| {
                                let cursor = ui.set.cursor;
                                ui.set.move_card(cursor, -1);
                            },
                        ),
                        clickable(
                            el("div", text("→")).attr("class", "t-btn t-narrow"),
                            |ui: &mut UiState, _| {
                                let cursor = ui.set.cursor;
                                ui.set.move_card(cursor, 1);
                            },
                        ),
                        clickable(
                            el("div", text("Duplicate")).attr("class", "t-btn"),
                            |ui: &mut UiState, _| ui.duplicate_selected_card(),
                        ),
                        clickable(
                            el("div", text("Remove")).attr("class", "t-btn"),
                            |ui: &mut UiState, _| {
                                let cursor = ui.set.cursor;
                                ui.set.remove(cursor);
                            },
                        ),
                        clickable(
                            el("div", text("Clear")).attr("class", "t-btn"),
                            |ui: &mut UiState, _| ui.clear_working_set(),
                        ),
                        clickable(
                            el("div", text("Rehearse")).attr("class", "t-btn t-hear"),
                            |ui: &mut UiState, _| {
                                if !ui.set.cards.is_empty() {
                                    ui.select_app_section(AppSection::Rehearsal);
                                }
                            },
                        ),
                    ),
                )
                .attr("class", "set-toolbar"),
                super::suggestions::row(ui),
                super::passages::panel(ui),
                content,
            ),
        )
        .attr("class", "set-tray"),
    )
}
