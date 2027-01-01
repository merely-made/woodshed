use crate::{HocketApp, Services};
use cambium::{clickable, el, map_state, text};
use hocket_model::PlaybackMode;
use hocket_recorder::RecorderAction;
use hocket_views::RecorderLayout;

pub(super) type Child = hocket_views::Child<HocketApp>;

/// Embed the complete app, routing actions through this mount's state lens.
pub fn surface<S: 'static>(
    app: &HocketApp,
    select: impl for<'a> Fn(&'a mut S) -> &'a mut HocketApp + 'static,
) -> hocket_views::Child<S> {
    surface_with(app, select, HostControls::default())
}

/// Optional controls that operate on the host's own state.
pub struct HostControls<S: 'static> {
    pub status: Option<hocket_views::Child<S>>,
    pub devices: Option<hocket_views::Child<S>>,
    pub identity: Vec<hocket_views::Child<S>>,
    pub session_note: Option<String>,
    pub identity_available: bool,
}

impl<S> Default for HostControls<S> {
    fn default() -> Self {
        Self {
            status: None,
            devices: None,
            identity: vec![],
            session_note: None,
            identity_available: true,
        }
    }
}

pub fn surface_with<S: 'static>(
    state: &HocketApp,
    select: impl for<'a> Fn(&'a mut S) -> &'a mut HocketApp + 'static,
    controls: HostControls<S>,
) -> hocket_views::Child<S> {
    let select = std::rc::Rc::new(select);
    let lift = |view: Child| -> hocket_views::Child<S> {
        let select = select.clone();
        Box::new(map_state(view, move |s: &mut S| select(s)))
    };
    let mut children = panels(state).into_iter().map(lift).collect::<Vec<_>>();
    let mut header = top(state).into_iter().map(lift).collect::<Vec<_>>();
    if let Some(status) = controls.status {
        header.push(status);
    }
    header.extend(commands(state).into_iter().map(lift));
    children.push(Box::new(el("div", header).attr("class", "hocket-top")));
    if let Some(model) = state.shared.places.as_ref().filter(|m| m.visible()) {
        children.push(lift(mere_places::view(
            model,
            |s: &mut HocketApp, action| {
                s.shared.place_request = Some(crate::PlaceRequest::Act(action));
            },
        )));
    }

    let mut body = vec![];
    if state.services.handoff {
        let mut rail: Vec<_> = peers(state, controls.session_note)
            .into_iter()
            .map(lift)
            .collect();
        rail.extend(controls.identity);
        rail.extend(
            handoff(state, controls.identity_available)
                .into_iter()
                .map(lift),
        );
        body.push(Box::new(el("div", rail).attr("class", "hocket-rail")) as hocket_views::Child<S>);
    }
    body.push(lift(hocket_views::table(
        &state.recorder,
        state.mount,
        RecorderLayout::Full,
        recorder_action,
    )));
    children.push(Box::new(el("div", body).attr("class", "hocket-body")));
    if state.services.packs {
        children.push(lift(audio_pack_views::panel_with_classes(
            state.recorder.audio_pack.as_ref(),
            &state.pack_notice,
            state.is_project_io_active(),
            true,
            state.pack_bar,
            HocketApp::pack_action,
            PACK_CLASSES,
        )));
    }
    children.push(hocket_views::transport(
        &state.recorder,
        state.mount,
        RecorderLayout::Full,
        move |s: &mut S, action| recorder_action(select(s), action),
        controls.devices,
    ));
    Box::new(
        el("div", children)
            .attr(
                "class",
                format!("hocket-app hocket-mount-{}", state.mount.id()),
            )
            .attr("data-hocket-mount", state.mount.id().to_string()),
    )
}

fn panels(state: &HocketApp) -> Vec<Child> {
    let mut children = vec![];
    if state.preservation_pending() {
        children.push(preservation_panel(
            state.preservation_message(),
            state
                .can_save()
                .then_some(HocketApp::choose_project_to_save),
            HocketApp::discard_for_preservation,
            HocketApp::cancel_preservation,
            HocketApp::retry_preservation,
        ));
    }
    if state.has_loaded_project() && !state.preservation_pending() {
        children.push(Box::new(
            el(
                "div",
                (
                    cambium::button(
                        "Retry loaded project",
                        |state: &mut HocketApp, _: cambium::PointerClick| {
                            state.retry_loaded_project()
                        },
                    )
                    .attr("data-action", "retry-loaded-project"),
                    cambium::button(
                        "Dismiss loaded project",
                        |state: &mut HocketApp, _: cambium::PointerClick| {
                            state.discard_loaded_project()
                        },
                    )
                    .attr("data-action", "dismiss-loaded-project"),
                ),
            )
            .attr("class", "hocket-project-preservation"),
        ));
    }
    if !state.preservation_pending() {
        children.extend(crate::shared_view::arrival(state));
    }
    if state.shared.panel {
        children.push(crate::shared_view::panel(state));
    }

    children
}

fn command(label: &'static str, accessible: &'static str, action: fn(&mut HocketApp)) -> Child {
    Box::new(clickable(
        el("div", text(label))
            .attr("class", "hocket-project-command")
            .attr("role", "button")
            .attr("aria-label", accessible),
        move |app: &mut HocketApp, _| action(app),
    ))
}

const PACK_CLASSES: audio_pack_views::PanelClasses = audio_pack_views::PanelClasses {
    panel: "hocket-pack-panel",
    button: "hocket-pack-button",
    row: "hocket-pack-row",
};

pub fn preservation_panel<S: 'static>(
    message: String,
    save: Option<fn(&mut S)>,
    discard: fn(&mut S),
    cancel: fn(&mut S),
    retry: fn(&mut S),
) -> hocket_views::Child<S> {
    let mut actions: Vec<hocket_views::Child<S>> =
        vec![Box::new(el("p", text(message)).attr("role", "status"))];
    let mut choice = |label, key, act: fn(&mut S)| {
        actions.push(Box::new(
            cambium::button(label, move |s: &mut S, _: cambium::PointerClick| act(s))
                .attr("data-action", key),
        ));
    };
    if let Some(save) = save {
        choice("Save", "preservation-save", save);
    }
    choice(
        "Discard changes and continue",
        "preservation-discard",
        discard,
    );
    choice("Cancel", "preservation-cancel", cancel);
    choice("Retry", "preservation-retry", retry);
    Box::new(
        el("div", actions)
            .attr("class", "hocket-project-preservation")
            .attr("aria-label", "Preserve current project"),
    )
}

fn top(state: &HocketApp) -> Vec<Child> {
    let mut status = el("span", text(state.project_status_label()))
        .attr("class", "hocket-project-status hocket-mono")
        .attr("aria-live", "polite");
    if let crate::ProjectStatus::FilesOnly(reason) = &state.project_status {
        status = status.attr("title", format!("Library unavailable. {reason}"));
    }
    vec![
        Box::new(
            el(
                "span",
                (
                    el("span", text("hocket")),
                    el("span", text(".")).attr("class", "hocket-brand-dot"),
                ),
            )
            .attr("class", "hocket-brand"),
        ),
        Box::new(
            el("span", text(state.project_label()))
                .attr("class", "hocket-session-name hocket-mono"),
        ),
        Box::new(status),
    ]
}

fn commands(state: &HocketApp) -> Vec<Child> {
    let profile = match state.recorder.session.default_playback_mode {
        PlaybackMode::Sum => "looper-pedal",
        PlaybackMode::SelectOne { .. } => "deeler",
    };
    let chip = format!(
        "{} tracks · {}",
        state.recorder.session.tracks.len(),
        profile
    );
    let mut items: Vec<Child> = vec![
        Box::new(el("div", ()).attr("class", "hocket-top-spacer")),
        Box::new(el("span", text(chip)).attr("class", "hocket-chip hocket-mono")),
    ];
    let Services {
        mix_export,
        clipboard,
        stems,
        ..
    } = state.services;
    if state.shared.places.is_some() {
        items.push(command(
            "Meres",
            "Choose library or inspect the project",
            |s| s.shared.place_request = Some(crate::PlaceRequest::Show),
        ));
        if let Some(label) = &state.shared.saves_in {
            items.push(Box::new(
                el("span", text(format!("Saves in {label}"))).attr("class", "hocket-chip"),
            ));
        }
    }
    if state.services.library && !state.shared.ready && !state.is_project_io_active() {
        items.push(command(
            "Retry library",
            "Reopen project library",
            HocketApp::open_library,
        ));
    }
    if state.can_save() {
        items.push(command("Open", "Open project", |app| {
            if app.shared.ready {
                app.toggle_projects()
            } else {
                app.choose_project_to_open()
            }
        }));
        items.push(Box::new(clickable(
            el("div", text("Save"))
                .attr("class", "hocket-project-command hocket-project-save")
                .attr("role", "button")
                .attr("aria-label", "Save project"),
            |state: &mut HocketApp, _| state.choose_project_to_save(),
        )));
    }
    if mix_export || clipboard {
        items.push(export_length_control(state));
    }
    if mix_export {
        items.push(command(
            "Export mix",
            "Export current loop mix as WAV",
            HocketApp::choose_mix_export,
        ));
    }
    if clipboard {
        items.push(command(
            "Copy audio",
            "Copy the loop mix to the clipboard as audio",
            HocketApp::copy_audio,
        ));
        items.push(command(
            "Paste audio",
            "Paste clipboard audio as a new layer on the armed track",
            HocketApp::paste_audio,
        ));
    }
    if stems {
        items.push(stems_command(state));
    }
    items
}

fn stems_command(state: &HocketApp) -> Child {
    let fraction = state.stems_fraction();
    let label = fraction.map_or_else(
        || "Separate stems".to_owned(),
        |f| format!("Cancel stems ({:.0}%)", f * 100.0),
    );
    let accessible = if fraction.is_some() {
        label.clone()
    } else {
        "Split the armed track's newest layer into stem tracks".into()
    };
    Box::new(clickable(
        el("div", text(label))
            .attr("class", "hocket-project-command")
            .attr("role", "button")
            .attr("aria-label", accessible),
        |state: &mut HocketApp, _| {
            if state.stems_fraction().is_some() {
                state.cancel_stems()
            } else {
                state.separate_stems()
            }
        },
    ))
}

fn export_length_control(state: &HocketApp) -> Child {
    let cycle_class = if state.export_uses_bars() {
        "hocket-export-mode-choice"
    } else {
        "hocket-export-mode-choice hocket-export-mode-choice-on"
    };
    let bars_class = if state.export_uses_bars() {
        "hocket-export-mode-choice hocket-export-mode-choice-on"
    } else {
        "hocket-export-mode-choice"
    };
    let mut children: Vec<Child> = vec![
        Box::new(clickable(
            el("div", text("Cycle"))
                .attr("class", cycle_class)
                .attr("role", "button")
                .attr("aria-label", "Export one shared loop cycle")
                .attr("aria-pressed", (!state.export_uses_bars()).to_string()),
            |state: &mut HocketApp, _| state.export_one_cycle(),
        )),
        Box::new(clickable(
            el("div", text("Bars"))
                .attr("class", bars_class)
                .attr("role", "button")
                .attr("aria-label", "Export a selected number of bars")
                .attr("aria-pressed", state.export_uses_bars().to_string()),
            |state: &mut HocketApp, _| state.export_session_bars(),
        )),
    ];
    if let Some(bars) = state.export_bars() {
        children.extend([
            Box::new(clickable(
                el("div", text("-"))
                    .attr("class", "hocket-export-step")
                    .attr("role", "button")
                    .attr("aria-label", "Export one fewer bar"),
                |state: &mut HocketApp, _| state.adjust_export_bars(-1),
            )) as Child,
            Box::new(
                el("span", text(format!("{bars} bars")))
                    .attr("class", "hocket-export-bars hocket-mono"),
            ),
            Box::new(clickable(
                el("div", text("+"))
                    .attr("class", "hocket-export-step")
                    .attr("role", "button")
                    .attr("aria-label", "Export one more bar"),
                |state: &mut HocketApp, _| state.adjust_export_bars(1),
            )) as Child,
        ]);
    }
    Box::new(el("div", children).attr("class", "hocket-export-length"))
}

fn peer(name: &str, initials: &str, voice: &str, sub: &str, turn: bool) -> Child {
    let cls = if turn {
        "hocket-peer hocket-peer-turn"
    } else {
        "hocket-peer"
    };
    let av = el("div", text(initials.to_string()))
        .attr("class", "hocket-av")
        .attr("style", format!("background-color: {voice}"));
    let who = el(
        "div",
        (
            el("span", text(name.to_string())).attr("class", "hocket-who-name"),
            el("span", text(sub.to_string())).attr("class", "hocket-who-sub"),
        ),
    )
    .attr("class", "hocket-who");
    let mut kids: Vec<Child> = vec![Box::new(av), Box::new(who)];
    if turn {
        kids.push(Box::new(
            el("span", text("\u{25cf}"))
                .attr("class", "hocket-mic")
                .attr("style", format!("color: {voice}")),
        ));
    }
    Box::new(el("div", kids).attr("class", cls))
}

fn peers(state: &HocketApp, session: Option<String>) -> Vec<Child> {
    let you_sub = if state.recorder.is_recording() {
        "your turn \u{00b7} recording"
    } else {
        "your turn"
    };
    let amber = "var(--voice-amber, #e0a64b)";
    let session_note = if state.recorder.missing_media.is_empty() {
        session.unwrap_or_else(|| "local session".to_string())
    } else {
        format!(
            "{} media blob(s) unavailable",
            state.recorder.missing_media.len()
        )
    };
    vec![
        Box::new(el("div", text("the circle")).attr("class", "hocket-eyebrow")),
        peer("You", "YU", amber, you_sub, true),
        Box::new(el("div", text(session_note)).attr("class", "hocket-handoff-note")),
    ]
}

fn handoff(state: &HocketApp, identity_available: bool) -> Vec<Child> {
    let mut kids = vec![];
    if identity_available {
        kids.push(command(
            "Copy token",
            "Copy your contact token to the clipboard",
            HocketApp::copy_contact_token,
        ));
    }
    kids.push(Box::new(clickable(
        el("div", text("Paste recipient"))
            .attr("class", "hocket-project-command")
            .attr("role", "button")
            .attr(
                "aria-label",
                "Set the hand-off recipient from a token on the clipboard",
            ),
        |state: &mut HocketApp, _| state.paste_recipient(),
    )));
    if let Some(fingerprint) = state.recipient_fingerprint() {
        kids.push(Box::new(
            el("div", text(format!("handing to {fingerprint}")))
                .attr("class", "hocket-handoff-note"),
        ));
        if identity_available && state.can_hand_off() {
            kids.push(Box::new(clickable(
                el("div", text("Hand off"))
                    .attr("class", "hocket-project-command hocket-project-save")
                    .attr("role", "button")
                    .attr("aria-label", "Write a signed hand-off for the recipient"),
                |state: &mut HocketApp, _| state.hand_off(),
            )));
        }
    }
    kids.push(Box::new(clickable(
        el("div", text("Receive"))
            .attr("class", "hocket-project-command")
            .attr("role", "button")
            .attr("aria-label", "Open a hand-off file addressed to you"),
        |state: &mut HocketApp, _| state.choose_handoff_to_open(),
    )));
    if state.has_incoming() {
        let sender = state.incoming_sender_fingerprint().unwrap_or_default();
        let summary = state.incoming_summary().unwrap_or_default();
        kids.push(Box::new(
            el(
                "div",
                (
                    el("div", text(format!("from {sender}"))).attr("class", "hocket-eyebrow"),
                    el("div", text(summary)).attr("class", "hocket-handoff-note"),
                    el(
                        "div",
                        (
                            clickable(
                                el("div", text("Accept"))
                                    .attr("class", "hocket-project-command hocket-project-save")
                                    .attr("role", "button")
                                    .attr("aria-label", "Accept the staged hand-off"),
                                |state: &mut HocketApp, _| state.accept_incoming(),
                            ),
                            clickable(
                                el("div", text("Discard"))
                                    .attr("class", "hocket-project-command")
                                    .attr("role", "button")
                                    .attr("aria-label", "Discard the staged hand-off"),
                                |state: &mut HocketApp, _| state.discard_incoming(),
                            ),
                        ),
                    )
                    .attr("class", "hocket-handoff-card-actions"),
                ),
            )
            .attr("class", "hocket-handoff-card"),
        ));
    }
    kids
}

fn recorder_action(state: &mut HocketApp, action: RecorderAction) {
    state.recorder.request(action);
}
