use super::view::Child;
use super::{HocketApp, Listed, Side};
use cambium::{PointerClick, button, el, map_state, text, text_field};
pub fn arrival(state: &HocketApp) -> Option<Child> {
    let action = |label: &'static str, side, name: &'static str| -> Child {
        Box::new(
            button(label, move |state: &mut HocketApp, _: PointerClick| {
                state.show_other_device(side);
            })
            .attr("data-action", name),
        )
    };
    let (message, actions) = if let Some(reason) = state.other_device_differs() {
        let actions = vec![
            action("Keep this device's", Some(Side::This), "keep-this-device"),
            action(
                "Use the other device's",
                Some(Side::Other),
                "use-other-device",
            ),
        ];
        (format!("This project has two versions: {reason}."), actions)
    } else if state.other_device_changed() {
        let actions = vec![action("Show changes", None, "show-other-device")];
        (
            "This project also changed on another device.".to_owned(),
            actions,
        )
    } else {
        return None;
    };
    let mut children: Vec<Child> = vec![Box::new(el("p", text(message)))];
    children.extend(actions);
    Some(Box::new(
        el("div", children)
            .attr("class", "hocket-project-preservation")
            .attr("role", "status")
            .attr("aria-label", "Changes from another device"),
    ))
}

pub fn panel(state: &HocketApp) -> Child {
    let name = el(
        "div",
        (
            el("span", text("Name")).attr("class", "hocket-projects-label"),
            map_state(text_field(&state.shared.name), |state: &mut HocketApp| {
                &mut state.shared.name
            }),
        ),
    )
    .attr("class", "hocket-projects-name");
    let files = || {
        el(
            "div",
            (
                button(
                    "Open a file\u{2026}",
                    |state: &mut HocketApp, _: PointerClick| {
                        state.choose_project_to_open();
                    },
                )
                .attr("data-action", "open-project-file"),
                button(
                    "Save a file copy\u{2026}",
                    |state: &mut HocketApp, _: PointerClick| state.choose_project_copy(),
                )
                .attr("data-action", "save-project-copy"),
            ),
        )
        .attr("class", "hocket-projects-files")
    };
    let mut children: Vec<Child> = vec![Box::new(name)];
    if state.shared.listed.is_empty() {
        children.push(Box::new(el("p", text("Saved projects appear here."))));
    }
    children.extend(state.shared.listed.iter().map(|held| row(state, held)));
    if state.services.files {
        children.push(Box::new(files()));
    }
    Box::new(
        el("div", children)
            .attr("class", "hocket-projects-panel")
            .attr("role", "region")
            .attr("aria-label", "Your projects"),
    )
}

fn row(state: &HocketApp, held: &Listed) -> Child {
    let id = held.id;
    let name = held.title.name.clone();
    let removing = state.shared.removing == Some(id);
    let remove = if removing {
        "Remove from every device"
    } else {
        "Remove"
    };
    let class = if state.shared.is_open(id) {
        "hocket-projects-row hocket-projects-row-open"
    } else {
        "hocket-projects-row"
    };
    Box::new(
        el(
            "div",
            (
                el("span", text(name.clone())).attr("class", "hocket-projects-title"),
                el("span", text(ago(state.now_ms, held.changed_at_ms)))
                    .attr("class", "hocket-projects-when hocket-mono"),
                button("Open", move |state: &mut HocketApp, _: PointerClick| {
                    state.open_kept_project(id);
                })
                .attr("aria-label", format!("Open {name}")),
                button(remove, move |state: &mut HocketApp, _: PointerClick| {
                    state.remove_kept_project(id);
                })
                .attr("aria-label", format!("{remove}: {name}")),
            ),
        )
        .attr("class", class),
    )
}

fn ago(now: u64, then: u64) -> String {
    let minutes = now.saturating_sub(then) / 60_000;
    match minutes {
        _ if then == 0 => "nothing recorded".into(),
        0 => "just now".into(),
        1..60 => format!("{minutes} min ago"),
        60..1440 => format!("{} h ago", minutes / 60),
        _ => format!("{} d ago", minutes / 1440),
    }
}

#[cfg(test)]
mod tests {
    use super::ago;

    #[test]
    fn times_read_in_the_largest_whole_unit() {
        let now = 10 * 86_400_000;
        assert_eq!(ago(now, 0), "nothing recorded");
        assert_eq!(ago(now, now + 5), "just now");
        assert_eq!(ago(now, now - 59 * 60_000), "59 min ago");
        assert_eq!(ago(now, now - 3 * 3_600_000), "3 h ago");
        assert_eq!(ago(now, now - 2 * 86_400_000), "2 d ago");
    }
}
