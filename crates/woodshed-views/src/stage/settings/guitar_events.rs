//! Settings, Looper: which Looper action each host-targeted guitar press
//! drives (GUI plan R7). The table lives in the Looper settings; the host
//! routes presses through it.

use cambium::{clickable, el, text};
use ringdown_model::{ActionId, MappingTarget};
use woodshed_core::settings::LooperTransport;

use super::super::{UiChild, UiState};

/// Rows: every action pointed at Woodshed in the active Ringdown profile,
/// then any table row whose action is not (kept, and marked).
pub(super) fn panel(ui: &UiState) -> UiChild {
    let table = &ui.app_settings.looper.guitar_events;
    let actions = &ui.guitar.snapshot.actions;
    let label = |id: &ActionId| {
        actions
            .iter()
            .find(|action| &action.id == id)
            .map_or_else(|| id.to_string(), |action| action.label.clone())
    };
    let mut rows: Vec<(ActionId, bool)> = actions
        .iter()
        .filter(|action| action.mapping_target == MappingTarget::Host)
        .map(|action| (action.id.clone(), true))
        .collect();
    for row in &table.0 {
        if !rows.iter().any(|(id, _)| id == &row.action) {
            rows.push((row.action.clone(), false));
        }
    }
    let lines: Vec<UiChild> = rows
        .into_iter()
        .map(|(id, host)| row(&id, &label(&id), host, table.transport(&id)))
        .collect();
    let empty = lines.is_empty().then(|| {
        el("div", text("No guitar action points at Woodshed yet.")).attr("class", "settings-line")
    });
    Box::new(
        el(
            "div",
            (
                el("div", text("Guitar presses")).attr("class", "settings-heading"),
                el(
                    "div",
                    text(
                        "In Guitar, Inputs, set an action's Target to Host and its key or \
                         MIDI press drives the Looper action chosen here.",
                    ),
                )
                .attr("class", "settings-line"),
                empty,
                el("div", lines).attr("class", "guitar-events"),
            ),
        )
        .attr("class", "settings-options"),
    )
}

fn row(id: &ActionId, label: &str, host: bool, chosen: Option<LooperTransport>) -> UiChild {
    let mut choices: Vec<UiChild> = vec![choice(id, label, "Nothing", None, chosen.is_none())];
    for transport in LooperTransport::ALL {
        choices.push(choice(
            id,
            label,
            transport.label(),
            Some(transport),
            chosen == Some(transport),
        ));
    }
    let heading = if host {
        label.to_string()
    } else {
        format!("{label} · Target is not Host")
    };
    Box::new(
        el(
            "div",
            (
                el("div", text(heading)).attr("class", "settings-line"),
                el("div", choices).attr("class", "card-control-row"),
            ),
        )
        .attr("class", "guitar-event")
        .attr("data-guitar-action", id.to_string()),
    )
}

fn choice(
    id: &ActionId,
    label: &str,
    name: &str,
    transport: Option<LooperTransport>,
    pressed: bool,
) -> UiChild {
    let id = id.clone();
    Box::new(clickable(
        el("button", text(name))
            .attr("class", "t-btn guitar-event-choice")
            .attr("aria-label", format!("{label}: {name}"))
            .attr("aria-pressed", if pressed { "true" } else { "false" }),
        move |ui: &mut UiState, _| ui.app_settings.looper.guitar_events.set(&id, transport),
    ))
}
