//! Play: the pad grid in profile order, the setup strip and the outcome line.
use crate::{Child, Ctx, line, live};
use cambium::{clickable, el};
use ringdown_model::{Command, Outcome, PadView, Risk, Snapshot, Source};

fn outcome_name(outcome: Outcome) -> &'static str {
    match outcome {
        Outcome::Queued => "Queued",
        Outcome::Refused => "Refused",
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
    let mut lines: Vec<Child<S>> = vec![
        line(pad.label.clone(), "rd-pad-label"),
        line(crate::strip::route_name(pad.route).into(), "rd-pad-route"),
    ];
    if !pad.mappings.is_empty() {
        lines.push(line(pad.mappings.join(" · "), "rd-pad-mapping"));
    }
    if let Some(outcome) = pad.last_outcome {
        lines.push(line(outcome_name(outcome).into(), "rd-pad-outcome"));
    }
    if let Some(reason) = &pad.unavailable {
        lines.push(line(reason.clone(), "rd-pad-unavailable"));
    }
    let mut element = el("button", lines)
        .attr("class", class)
        .attr("type", "button")
        .attr("aria-label", format!("Trigger {}", pad.label))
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

pub(crate) fn screen<S: 'static, F>(snapshot: &Snapshot, ctx: &Ctx<S, F>) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let setups: Vec<Child<S>> = if snapshot.setups.is_empty() {
        vec![line("No setups saved".into(), "rd-line rd-dim")]
    } else {
        let current = snapshot
            .current_setup
            .as_ref()
            .and_then(|id| snapshot.setups.iter().find(|(setup, _)| setup == id))
            .map_or("No setup loaded".to_string(), |(_, name)| name.clone());
        vec![
            ctx.send("Previous", "Previous setup", true, Command::PreviousSetup),
            line(current, "rd-setup-name"),
            ctx.send("Next", "Next setup", true, Command::NextSetup),
        ]
    };
    let pads: Vec<Child<S>> = snapshot.pads.iter().map(|p| pad(p, ctx)).collect();
    let report = snapshot
        .last_report
        .as_ref()
        .map_or_else(|| "No pedal action sent".into(), |report| report.summary());
    let mut children: Vec<Child<S>> = vec![
        Box::new(el("div", setups).attr("class", "rd-setups")),
        Box::new(el("div", pads).attr("class", "rd-pads")),
        live(report),
    ];
    if let Some(notice) = &snapshot.notice {
        children.push(live(notice.clone()));
    }
    Box::new(el("div", children).attr("class", "rd-play"))
}
