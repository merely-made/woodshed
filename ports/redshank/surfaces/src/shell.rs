use crate::{
    CompactCommand, CompactPlayerState, FullView, Layout, RedshankSurfaceState, SurfaceTab, dock,
    rail, scene, tabs,
};
use cambium::{button, button_with, el, lens, text};

fn tab_button(active: SurfaceTab, tab: SurfaceTab, class: &str) -> FullView {
    let class = if tab == active {
        format!("{class} rs-segment-on")
    } else {
        class.to_owned()
    };
    Box::new(
        button_with(
            vec![Box::new(text(tab.label())) as FullView],
            move |state: &mut RedshankSurfaceState, _| {
                state.active_tab = tab;
                state.request(CompactCommand::SelectTab(tab));
            },
        )
        .attr("class", class)
        .attr("role", "tab")
        .attr("aria-label", tab.label())
        .attr(
            "aria-selected",
            if tab == active { "true" } else { "false" },
        )
        .attr("aria-controls", tab.panel_id()),
    )
}

fn destinations(active: SurfaceTab, class: &str, button_class: &str, label: &str) -> FullView {
    let tabs: Vec<FullView> = SurfaceTab::ALL
        .into_iter()
        .map(|tab| tab_button(active, tab, button_class))
        .collect();
    Box::new(
        el("nav", tabs)
            .attr("class", class)
            .attr("role", "tablist")
            .attr("aria-label", label),
    )
}

fn header(state: &RedshankSurfaceState) -> FullView {
    let children: Vec<FullView> = vec![
        Box::new(
            el("span", ())
                .attr("class", "rs-mark")
                .attr("aria-label", "Merely"),
        ),
        Box::new(el("span", text("Redshank")).attr("class", "rs-wordmark")),
        destinations(state.active_tab, "rs-segment", "rs-tab", "Destinations"),
    ];
    Box::new(el("header", children).attr("class", "rs-header"))
}

fn panel(state: &RedshankSurfaceState) -> FullView {
    match state.active_tab {
        SurfaceTab::Listen => tabs::listen::panel(state),
        SurfaceTab::Library => tabs::library::panel(state),
        SurfaceTab::Notes => tabs::notes::panel(state),
        SurfaceTab::Overview => scene::panel(state),
        SurfaceTab::Settings => tabs::settings::panel(state),
    }
}

fn work(state: &RedshankSurfaceState) -> FullView {
    Box::new(
        el("div", panel(state))
            .attr("class", "rs-work")
            .attr("role", "tabpanel")
            .attr("id", state.active_tab.panel_id())
            .attr("aria-label", state.active_tab.label()),
    )
}

fn notice(state: &RedshankSurfaceState) -> Vec<FullView> {
    state
        .notice
        .as_ref()
        .map(|notice| {
            Box::new(
                el("div", text(notice.clone()))
                    .attr("class", "rs-notice")
                    .attr("role", "status"),
            ) as FullView
        })
        .into_iter()
        .collect()
}

fn recovery_action(label: &'static str, command: CompactCommand, copying: bool) -> FullView {
    Box::new(
        button(label, move |state: &mut RedshankSurfaceState, _| {
            if !copying
                && state
                    .recovery
                    .as_ref()
                    .is_some_and(|recovery| !recovery.copying)
            {
                state.request(command.clone());
            }
        })
        .attr("class", "rs-btn rs-recovery-action")
        .attr("aria-label", label)
        .attr("aria-disabled", if copying { "true" } else { "false" })
        .attr("tabindex", if copying { "-1" } else { "0" }),
    )
}

fn recovery(state: &RedshankSurfaceState) -> Vec<FullView> {
    let Some(recovery) = &state.recovery else {
        return Vec::new();
    };
    let mut children: Vec<FullView> = vec![
        Box::new(el("p", text(recovery.error.clone())).attr("class", "rs-recovery-error")),
        Box::new(el(
            "p",
            text(if recovery.copying {
                "Saving a separate recovery copy…"
            } else if recovery.dirty && recovery.close_requested {
                "Keep working, save a separate recovery copy, or exit without saving these changes."
            } else if recovery.dirty {
                "Changes are only in memory. Save a recovery copy to keep this session."
            } else {
                "No changes have been made in this recovery session."
            }),
        )),
    ];
    if let Some(notice) = &recovery.copy_notice {
        children.push(Box::new(
            el("p", text(notice.clone()))
                .attr("class", "rs-recovery-result")
                .attr("role", "status"),
        ));
    }
    let mut actions = Vec::new();
    if recovery.dirty {
        actions.push(recovery_action(
            "Save Recovery Copy",
            CompactCommand::SaveRecoveryCopy,
            recovery.copying,
        ));
    }
    if recovery.close_requested {
        actions.push(recovery_action(
            "Keep Working",
            CompactCommand::KeepWorking,
            recovery.copying,
        ));
        actions.push(recovery_action(
            "Exit Without Saving",
            CompactCommand::ExitWithoutSaving,
            recovery.copying,
        ));
    }
    if !actions.is_empty() {
        children.push(Box::new(
            el("div", actions).attr("class", "rs-recovery-actions"),
        ));
    }
    vec![Box::new(
        el("section", children)
            .attr("class", "rs-recovery")
            .attr("role", "region")
            .attr("aria-label", "Listener recovery")
            .attr("aria-busy", if recovery.copying { "true" } else { "false" }),
    )]
}

fn difference(state: &RedshankSurfaceState) -> Option<FullView> {
    let reason = state.difference.as_ref()?;
    let choice = |label: &'static str, command: CompactCommand| {
        button(label, move |state: &mut RedshankSurfaceState, _| {
            state.request(command.clone());
        })
        .attr("class", "rs-btn rs-recovery-action")
        .attr("aria-label", label)
    };
    let actions = (
        choice("Keep this device's version", CompactCommand::KeepThisDevice),
        choice("Use the other version", CompactCommand::UseOtherDevice),
    );
    let children = (
        el(
            "p",
            text(format!("Two versions of your library: {reason}.")),
        )
        .attr("class", "rs-recovery-error"),
        el("div", actions).attr("class", "rs-recovery-actions"),
    );
    Some(Box::new(
        el("section", children)
            .attr("class", "rs-recovery rs-difference")
            .attr("role", "region")
            .attr("aria-label", "Versions from two devices"),
    ))
}

fn dock_slot() -> FullView {
    Box::new(
        el(
            "footer",
            Box::new(lens(
                |compact: &mut CompactPlayerState| dock::compact_surface(compact),
                |state: &mut RedshankSurfaceState| &mut state.compact,
            )),
        )
        .attr("class", "rs-dock-slot"),
    )
}

fn rail_slot() -> FullView {
    Box::new(
        el(
            "div",
            Box::new(lens(
                |compact: &mut CompactPlayerState| rail::rail_surface(compact),
                |state: &mut RedshankSurfaceState| &mut state.compact,
            )),
        )
        .attr("class", "rs-rail-slot"),
    )
}

fn places(state: &RedshankSurfaceState) -> Option<FullView> {
    use crate::PlaceRequest;
    let panel = state.places.as_ref()?;
    if panel.visible() {
        Some(mere_places::view(
            panel,
            |s: &mut RedshankSurfaceState, a| s.place_request = Some(PlaceRequest::Act(a)),
        ))
    } else {
        Some(Box::new(
            cambium::button("Meres", |s: &mut RedshankSurfaceState, _| {
                s.place_request = Some(PlaceRequest::Show)
            })
            .attr("aria-label", "View or change listening library"),
        ))
    }
}

pub fn surface(state: &RedshankSurfaceState) -> FullView {
    let layout_class = match state.layout {
        Layout::Dock => "rs-dock-layout",
        Layout::Rail => "rs-rail-layout",
    };
    let mut children: Vec<FullView> = Vec::new();
    match state.layout {
        Layout::Dock => {
            children.push(header(state));
            children.extend(places(state));
            children.extend(recovery(state));
            children.extend(difference(state));
            children.extend(notice(state));
            children.push(work(state));
            children.push(dock_slot());
            children.push(destinations(
                state.active_tab,
                "rs-phone-bar",
                "rs-phone-tab",
                "Destinations",
            ));
        },
        Layout::Rail => {
            children.push(rail_slot());
            let mut column: Vec<FullView> = vec![destinations(
                state.active_tab,
                "rs-rail-tabs",
                "rs-tab",
                "Destinations",
            )];
            column.extend(places(state));
            column.extend(recovery(state));
            column.extend(difference(state));
            column.extend(notice(state));
            column.push(work(state));
            children.push(Box::new(
                el("div", column).attr("class", "rs-column rs-work-column"),
            ));
        },
    }
    Box::new(
        el("main", children)
            .attr(
                "class",
                format!("rs-app {} {layout_class}", state.scope_class()),
            )
            .attr("data-tab", state.active_tab.panel_id()),
    )
}

#[cfg(test)]
mod tests;
