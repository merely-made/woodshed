//! The route strip: a lamp per route, the armed switch and the battery.
use crate::{Child, Ctx, Tab, button};
use cambium::{clickable, el, text};
use ringdown_model::{Command, Phase, Route, Snapshot};

pub(crate) fn route_name(route: Route) -> &'static str {
    match route {
        Route::Pedal => "Pedal",
        Route::App => "App",
        Route::Usb => "USB",
    }
}
pub(crate) fn phase_name(phase: Phase) -> &'static str {
    match phase {
        Phase::Off => "Off",
        Phase::Connecting => "Connecting",
        Phase::Ready => "Ready",
        Phase::Lost => "Lost",
    }
}

pub(crate) fn strip<S: 'static, F>(snapshot: &Snapshot, ctx: &Ctx<S, F>) -> Child<S>
where
    F: Fn(&mut S, Command) + Clone + 'static,
{
    let mut children: Vec<Child<S>> = [Route::Pedal, Route::App, Route::Usb]
        .into_iter()
        .map(|route| {
            let state = snapshot.route(route);
            let lens = ctx.lens;
            let label = format!("{} {}", route_name(route), phase_name(state.phase));
            Box::new(clickable(
                button(
                    &label,
                    &format!("{} route: {}", route_name(route), phase_name(state.phase)),
                    &format!(
                        "rd-lamp rd-lamp-{}",
                        phase_name(state.phase).to_ascii_lowercase()
                    ),
                    true,
                ),
                move |s: &mut S, _| lens(s).tab = Tab::Connection,
            )) as Child<S>
        })
        .collect();
    let dispatch = ctx.dispatch.clone();
    let armed = snapshot.armed;
    children.push(Box::new(clickable(
        button(
            if armed { "Armed" } else { "Disarmed" },
            "Arm keyboard, controller and script inputs",
            if armed { "rd-arm rd-arm-on" } else { "rd-arm" },
            true,
        )
        .attr("role", "switch")
        .attr("aria-checked", armed.to_string()),
        move |s: &mut S, _| dispatch(s, Command::Arm(!armed)),
    )));
    if let Some(battery) = snapshot.battery {
        children.push(Box::new(
            el("span", text(format!("Battery {battery}%"))).attr("class", "rd-battery"),
        ));
    }
    Box::new(
        el("div", children)
            .attr("class", "rd-strip")
            .attr("role", "toolbar")
            .attr("aria-label", "Guitar routes"),
    )
}
