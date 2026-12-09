//! Connection: per-route state and requests, pairing, link policy, the
//! evidence table, MIDI diagnostics and the script channel.
use crate::{Child, Ctx, ViewState, line, live};
use cambium::el;
use ringdown_model::{Command, Evidence, LinkPolicy, MidiPorts, Pairing, PortRequest, Snapshot};

fn routes<S: 'static, F>(snapshot: &Snapshot, ctx: &Ctx<S, F>) -> Vec<Child<S>>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    snapshot
        .routes
        .iter()
        .map(|state| {
            let name = crate::strip::route_name(state.route);
            let detail = if state.detail.is_empty() {
                String::new()
            } else {
                format!(" · {}", state.detail)
            };
            Box::new(
                el(
                    "div",
                    (
                        line(
                            format!("{name}: {}{detail}", crate::strip::phase_name(state.phase)),
                            "rd-row-label",
                        ),
                        ctx.send(
                            "Connect",
                            &format!("{name} connect"),
                            true,
                            Command::Connect(state.route),
                        ),
                        ctx.send(
                            "Release",
                            &format!("{name} release"),
                            true,
                            Command::ReleaseRoute(state.route),
                        ),
                        ctx.send(
                            "Reopen",
                            &format!("{name} reopen"),
                            true,
                            Command::Reopen(state.route),
                        ),
                    ),
                )
                .attr("class", "rd-row")
                .attr("aria-live", "polite"),
            ) as Child<S>
        })
        .collect()
}

fn choice<S: 'static, F>(ctx: &Ctx<S, F>, label: &str, on: bool, command: Command) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let dispatch = ctx.dispatch.clone();
    Box::new(cambium::clickable(
        crate::button(
            label,
            label,
            if on { "rd-btn rd-on" } else { "rd-btn" },
            true,
        )
        .attr("aria-pressed", on.to_string()),
        move |s: &mut S, _| dispatch(s, command.clone()),
    ))
}

/// Port pickers, for a host with no other place for them. Choosing an output
/// opens it, which sends nothing; a BLE output opens the radio only here.
fn ports<S: 'static, F>(ports: &MidiPorts, ctx: &Ctx<S, F>) -> Vec<Child<S>>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let row = |heading: &str, names: &[String], current: &Option<String>, output: bool| {
        let pick = |port: Option<String>| {
            Command::MidiPort(if output {
                PortRequest::Output(port)
            } else {
                PortRequest::Input(port)
            })
        };
        let mut buttons: Vec<Child<S>> = vec![
            line(heading.to_string(), "rd-row-label"),
            choice(
                ctx,
                &format!("No {}", heading.to_lowercase()),
                current.is_none(),
                pick(None),
            ),
        ];
        if names.is_empty() {
            buttons.push(line("None found".into(), "rd-line rd-dim"));
        }
        for name in names {
            buttons.push(choice(
                ctx,
                name,
                current.as_deref() == Some(name.as_str()),
                pick(Some(name.clone())),
            ));
        }
        Box::new(
            el("div", buttons)
                .attr("class", "rd-row")
                .attr("role", "group")
                .attr("aria-label", heading.to_string()),
        ) as Child<S>
    };
    vec![
        line("MIDI ports".into(), "rd-heading"),
        row("MIDI output", &ports.outputs, &ports.output, true),
        row("MIDI input", &ports.inputs, &ports.input, false),
        Box::new(
            el(
                "div",
                ctx.send(
                    "Refresh ports",
                    "Refresh MIDI ports",
                    true,
                    Command::MidiPort(PortRequest::Refresh),
                ),
            )
            .attr("class", "rd-row"),
        ),
    ]
}

fn evidence<S: 'static, F>(snapshot: &Snapshot, ctx: &Ctx<S, F>) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let rows: Vec<Child<S>> = snapshot
        .actions
        .iter()
        .zip(&snapshot.evidence)
        .map(|(action, (_, evidence))| {
            let label = &action.label;
            let state = match evidence {
                Evidence::Untested => "Untested".to_string(),
                Evidence::Confirmed { on } => format!("Confirmed on {on}"),
                Evidence::NotWorking { on } => format!("Not working on {on}"),
            };
            let mark = |evidence: Evidence| Command::MarkEvidence {
                action: action.id.clone(),
                evidence,
            };
            let on = || snapshot.firmware.0.clone();
            Box::new(
                el(
                    "div",
                    (
                        line(
                            format!(
                                "{label} · {} · {state}",
                                crate::strip::route_name(action.route())
                            ),
                            "rd-row-label",
                        ),
                        ctx.send(
                            "Mark confirmed",
                            &format!("{label} mark confirmed"),
                            true,
                            mark(Evidence::Confirmed { on: on() }),
                        ),
                        ctx.send(
                            "Mark not working",
                            &format!("{label} mark not working"),
                            true,
                            mark(Evidence::NotWorking { on: on() }),
                        ),
                        ctx.send(
                            "Clear",
                            &format!("{label} clear evidence"),
                            *evidence != Evidence::Untested,
                            mark(Evidence::Untested),
                        ),
                    ),
                )
                .attr("class", "rd-row"),
            ) as Child<S>
        })
        .collect();
    Box::new(el("div", rows).attr("class", "rd-evidence"))
}

fn diagnostics<S: 'static, F>(snapshot: &Snapshot, view: &ViewState, ctx: &Ctx<S, F>) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let status = &snapshot.diagnostics;
    let record = ctx.send(
        if status.recording {
            "Stop MIDI diagnostics"
        } else {
            "Record MIDI diagnostics"
        },
        if status.recording {
            "Stop MIDI diagnostics"
        } else {
            "Record MIDI diagnostics"
        },
        status.available,
        Command::RecordDiagnostics(!status.recording),
    );
    let export_label = if status.export_busy {
        "Exporting diagnostics…"
    } else {
        "Export MIDI diagnostics…"
    };
    let export = ctx.send(
        export_label,
        export_label,
        status.history_available && !status.export_busy,
        Command::ExportDiagnostics,
    );
    let show = ctx.view(
        if view.show_history {
            "Hide latest events"
        } else {
            "Show latest events"
        },
        if view.show_history {
            "Hide latest events"
        } else {
            "Show latest events"
        },
        "rd-btn",
        |view| view.show_history = !view.show_history,
    );
    let latest: Vec<Child<S>> = if view.show_history {
        status
            .recent_events
            .iter()
            .map(|entry| line(entry.clone(), "rd-line rd-mono"))
            .collect()
    } else {
        Vec::new()
    };
    let readout = if status.available {
        format!(
            "Recording: {} · retained: {} / {} · overwritten: {} · truncated: {}",
            if status.recording { "on" } else { "off" },
            status.retained_events,
            status.capacity,
            status.overwritten,
            status.truncated_events
        )
    } else {
        "MIDI diagnostics are unavailable in this host.".into()
    };
    Box::new(el("div", (
        line("MIDI diagnostic history".into(), "rd-heading"),
        line("Recording is session-only and starts off by default. Stop retains the captured history; export saves a snapshot of the history and current MIDI status. Send results do not confirm instrument actions.".into(), "rd-line rd-dim"),
        el("div", (record, export, show)).attr("class", "rd-row"),
        live(readout),
        live(status.notice.clone().unwrap_or_default()),
        el("div", latest),
        line(if view.show_history { "Showing up to 12 latest events. Export includes the full retained history." } else { "" }.into(), "rd-line rd-dim"),
    )).attr("class", "rd-diagnostics"))
}

pub(crate) fn screen<S: 'static, F>(
    snapshot: &Snapshot,
    view: &ViewState,
    ctx: &Ctx<S, F>,
) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let (one_at_a_time, auto) = match snapshot.link_policy {
        LinkPolicy::HoldBoth => (false, false),
        LinkPolicy::OneAtATime {
            auto_switch_by_screen,
        } => (true, auto_switch_by_screen),
    };
    let mut children: Vec<Child<S>> = vec![line("Routes".into(), "rd-heading")];
    children.extend(routes(snapshot, ctx));
    if let Some(status) = &snapshot.guitar_status {
        children.push(live(format!("Guitar: {status}")));
    }
    if let Some(choices) = &snapshot.ports {
        children.extend(ports(choices, ctx));
    }
    children.push(line("Pairing".into(), "rd-heading"));
    children.push(Box::new(
        el(
            "div",
            (
                choice(
                    ctx,
                    "Encrypted",
                    snapshot.pairing == Pairing::Encrypted,
                    Command::SetPairing(Pairing::Encrypted),
                ),
                choice(
                    ctx,
                    "Compatibility (no encryption)",
                    snapshot.pairing == Pairing::Compatibility,
                    Command::SetPairing(Pairing::Compatibility),
                ),
            ),
        )
        .attr("class", "rd-row"),
    ));
    children.push(line("Link policy".into(), "rd-heading"));
    children.push(Box::new(
        el(
            "div",
            (
                choice(
                    ctx,
                    "Hold both links",
                    !one_at_a_time,
                    Command::SetLinkPolicy(LinkPolicy::HoldBoth),
                ),
                choice(
                    ctx,
                    "One link at a time",
                    one_at_a_time,
                    Command::SetLinkPolicy(LinkPolicy::OneAtATime {
                        auto_switch_by_screen: auto,
                    }),
                ),
                choice(
                    ctx,
                    "Switch link by screen",
                    auto,
                    Command::SetLinkPolicy(LinkPolicy::OneAtATime {
                        auto_switch_by_screen: !auto,
                    }),
                ),
            ),
        )
        .attr("class", "rd-row"),
    ));
    if let Some(notice) = &snapshot.link_notice {
        children.push(Box::new(
            el("div", cambium::text(notice.clone()))
                .attr("class", "rd-line rd-warn")
                .attr("aria-live", "polite")
                .attr("data-ringdown-link-notice", "true"),
        ));
    }
    children.push(line("Evidence".into(), "rd-heading"));
    children.push(line(
        format!(
            "What each action did on guitar {}. Nothing here is read from the guitar.",
            snapshot.firmware.0
        ),
        "rd-line rd-dim",
    ));
    children.push(evidence(snapshot, ctx));
    children.push(diagnostics(snapshot, view, ctx));
    children.push(line("Script channel".into(), "rd-heading"));
    children.push(live(if snapshot.script_channel {
        "Script channel: on (stdin/stdout JSON lines; status and trigger)".into()
    } else {
        "Script channel: off (start with --midi-pedal-stdio)".into()
    }));
    if let Some(problem) = &snapshot.settings_problem {
        children.push(Box::new(
            el("div", cambium::text(problem.clone()))
                .attr("class", "rd-line rd-error")
                .attr("role", "alert"),
        ));
    }
    Box::new(el("div", children).attr("class", "rd-connection"))
}
