//! Play: the pad grid in profile order, the setup strip and the outcome line.
use crate::{Child, Ctx, ViewState, line, live};
use cambium::{clickable, el};
use ringdown_model::{Command, Outcome, PadView, Risk, Route, Snapshot, Source};

fn outcome_name(outcome: Outcome, route: Route) -> &'static str {
    match outcome {
        Outcome::Queued => "Queued",
        Outcome::Refused => "Refused",
        // The app link's `true` means parsed, not applied.
        Outcome::Accepted if route == Route::App => "Parsed by guitar",
        Outcome::Accepted => "Accepted by OS",
        Outcome::Uncertain => "Uncertain",
    }
}

fn pad<S: 'static, F>(pad: &PadView, ctx: &Ctx<S, F>) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let mut class = String::from("rd-pad");
    if pad.risk == Risk::CanEraseOrRecord {
        class.push_str(" rd-pad-risk");
    }
    let enabled = pad.unavailable.is_none();
    let guitar_loop = pad.action.is_guitar_loop();
    let mut lines: Vec<Child<S>> = Vec::new();
    if guitar_loop {
        // The guitar's own looper. Nothing here says it follows any other.
        lines.push(line("Guitar loop".into(), "rd-pad-group"));
    }
    lines.push(line(pad.label.clone(), "rd-pad-label"));
    lines.push(line(
        crate::strip::route_name(pad.route).into(),
        "rd-pad-route",
    ));
    if !pad.mappings.is_empty() {
        lines.push(line(pad.mappings.join(" · "), "rd-pad-mapping"));
    }
    if let Some(outcome) = pad.last_outcome {
        lines.push(line(
            outcome_name(outcome, pad.route).into(),
            "rd-pad-outcome",
        ));
    }
    if let Some(reason) = &pad.unavailable {
        lines.push(line(reason.clone(), "rd-pad-unavailable"));
    }
    let mut element = el("button", lines)
        .attr("class", class)
        .attr("type", "button")
        .attr(
            "aria-label",
            if guitar_loop {
                format!("Trigger {} (Guitar loop)", pad.label)
            } else {
                format!("Trigger {}", pad.label)
            },
        )
        // Existing scenario scripts find pads by this attribute.
        .attr("data-midi-pedal-trigger", "true")
        .attr("data-ringdown-action", pad.action.to_string());
    if !enabled {
        element = element.attr("disabled", "").attr("aria-disabled", "true");
    }
    let dispatch = ctx.dispatch.clone();
    let action = pad.action.clone();
    Box::new(clickable(element, move |s: &mut S, _| {
        if enabled {
            dispatch(
                s,
                Command::Trigger {
                    action: action.clone(),
                    source: Source::Pad,
                },
            );
        }
    }))
}

pub(crate) fn screen<S: 'static, F>(
    snapshot: &Snapshot,
    view: &ViewState,
    ctx: &Ctx<S, F>,
) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let mut setups: Vec<Child<S>> = if snapshot.setups.is_empty() {
        vec![line("No setups saved".into(), "rd-line rd-dim")]
    } else {
        let current = snapshot
            .current_setup
            .as_ref()
            .and_then(|id| snapshot.setups.iter().find(|setup| &setup.id == id));
        vec![
            ctx.send("Previous", "Previous setup", true, Command::PreviousSetup),
            line(
                current.map_or("No setup loaded".to_string(), |setup| setup.name.clone()),
                "rd-setup-name",
            ),
            ctx.send("Next", "Next setup", true, Command::NextSetup),
        ]
    };
    let open = view.show_setups;
    setups.push(ctx.view(
        if open { "Hide setups" } else { "Setups…" },
        if open { "Hide setups" } else { "Show setups" },
        if open { "rd-btn rd-on" } else { "rd-btn" },
        move |view| view.show_setups = !open,
    ));
    // App-link pads only where a link exists (R6).
    let pads: Vec<Child<S>> = snapshot
        .pads
        .iter()
        .filter(|p| p.route != Route::App || snapshot.app_link_present)
        .map(|p| pad(p, ctx))
        .collect();
    let report = snapshot
        .last_report
        .as_ref()
        .map_or_else(|| "No pedal action sent".into(), |report| report.summary());
    let mut children: Vec<Child<S>> = vec![Box::new(el("div", setups).attr("class", "rd-setups"))];
    if open {
        children.push(crate::setups::panel(snapshot, view, ctx));
    }
    children.push(Box::new(el("div", pads).attr("class", "rd-pads")));
    children.push(live(report));
    if let Some(notice) = &snapshot.notice {
        children.push(live(notice.clone()));
    }
    Box::new(el("div", children).attr("class", "rd-play"))
}
