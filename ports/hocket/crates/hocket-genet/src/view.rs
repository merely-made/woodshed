use crate::state::AppState;
use cambium::{SelectState, clickable, el, lens, select, text};
pub type Child = hocket_views::Child<AppState>;

pub fn root(state: &AppState) -> Child {
    let mut children = vec![crate::appearance_view::chrome(state)];
    if state.appearance.editor_open {
        if state.app.preservation_pending() {
            children.push(hocket_app::preservation_panel(
                state.app.preservation_message(),
                Some(|s: &mut AppState| s.app.choose_project_to_save()),
                |s| s.app.discard_for_preservation(),
                |s| s.app.cancel_preservation(),
                |s| s.app.retry_preservation(),
            ));
        }
        children.push(crate::appearance_view::editor(state));
    } else {
        if state.appearance.open {
            children.push(crate::appearance_view::panel(state));
        }
        children.push(hocket_app::surface_with(
            &state.app,
            |s: &mut AppState| &mut s.app,
            hocket_app::HostControls {
                status: Some(update_status_chip(state)),
                devices: Some(audio_device_controls(state)),
                identity: persona_controls(state),
                session_note: Some(state.identity_status_label()),
                identity_available: state.contact_token().is_some(),
            },
        ));
    }
    Box::new(el("div", children).attr("class", "hocket-desktop"))
}

fn update_status_chip(state: &AppState) -> Child {
    use crate::update::UpdateStatus;
    let status = state.update_status();
    let worth_showing = !matches!(
        status,
        UpdateStatus::Idle
            | UpdateStatus::UpToDate { .. }
            | UpdateStatus::Disabled
            | UpdateStatus::Unsupported(_)
    );
    if !worth_showing {
        return Box::new(el("span", ()));
    }
    let summary = status.summary();
    match state.update_action_label() {
        Some(action) => Box::new(clickable(
            el("div", text(format!("{summary} · {action}")))
                .attr(
                    "class",
                    "hocket-update-status hocket-update-action hocket-mono update-action",
                )
                .attr("role", "button")
                .attr("aria-live", "polite")
                .attr("aria-label", format!("{summary}. Click to {action}.")),
            |state: &mut AppState, _| state.advance_update(),
        )),
        None => Box::new(
            el("span", text(summary))
                .attr("class", "hocket-update-status hocket-mono")
                .attr("aria-live", "polite"),
        ),
    }
}

fn persona_controls(state: &AppState) -> Vec<Child> {
    let mut kids: Vec<Child> = vec![];
    kids.push(Box::new(
        el("div", text(state.identity_home_label()))
            .attr("class", "hocket-handoff-note")
            .attr("role", "status"),
    ));
    if let Some(staged) = state.persona_switch() {
        let short: String = staged.losing_token.chars().take(12).collect();
        kids.push(Box::new(
            el(
                "div",
                (
                    el(
                        "div",
                        text(format!("Speak as persona {}?", staged.profile)),
                    )
                    .attr("class", "hocket-handoff-note"),
                    el(
                        "div",
                        text(format!(
                            "You agree to persona {} with contact token {}. Peers using your current token ({short}...) will no longer reach you; re-share the new token with them.",
                            staged.profile,
                            staged.gaining_token,
                        )),
                    )
                    .attr("class", "hocket-handoff-note"),
                    Box::new(clickable(
                        el("div", text("Switch and re-share"))
                            .attr("class", "hocket-project-command")
                            .attr("role", "button"),
                        |state: &mut AppState, _| state.confirm_persona_switch(),
                    )),
                    Box::new(clickable(
                        el("div", text("Keep this identity"))
                            .attr("class", "hocket-project-command")
                            .attr("role", "button"),
                        |state: &mut AppState, _| state.decline_persona_switch(),
                    )),
                ),
            )
            .attr("class", "hocket-handoff-review")
            .attr("role", "dialog")
            .attr("aria-label", "Confirm persona switch"),
        ));
    } else if state.family_to_join().is_some() {
        kids.push(Box::new(clickable(
            el("div", text("Use my shared persona"))
                .attr("class", "hocket-project-command")
                .attr("role", "button")
                .attr(
                    "aria-label",
                    "Speak as the persona shared with your other Merely apps",
                ),
            |state: &mut AppState, _| state.offer_persona_switch(),
        )));
    }
    if state.needs_reshare() {
        kids.push(Box::new(
            el(
                "div",
                text("Your contact token changed. Copy it and send it to anyone who hands off to you."),
            )
            .attr("class", "hocket-handoff-note")
            .attr("role", "status"),
        ));
    }
    kids
}

fn audio_device_controls(state: &AppState) -> Child {
    let input_labels = state.input_device_options();
    let output_labels = state.output_device_options();
    let input_select = lens(
        move |select_state: &mut SelectState| {
            let options: Vec<&str> = input_labels.iter().map(String::as_str).collect();
            select(select_state, &options)
        },
        |state: &mut AppState| &mut state.audio_input_select,
    );
    let output_select = lens(
        move |select_state: &mut SelectState| {
            let options: Vec<&str> = output_labels.iter().map(String::as_str).collect();
            select(select_state, &options)
        },
        |state: &mut AppState| &mut state.audio_output_select,
    );
    Box::new(
        el(
            "div",
            (
                el(
                    "div",
                    (
                        el("span", text("in")).attr("class", "hocket-device-label hocket-mono"),
                        input_select,
                    ),
                )
                .attr("class", "hocket-device-select"),
                el(
                    "div",
                    (
                        el("span", text("out")).attr("class", "hocket-device-label hocket-mono"),
                        output_select,
                    ),
                )
                .attr("class", "hocket-device-select"),
            ),
        )
        .attr("class", "hocket-audio-devices"),
    )
}
