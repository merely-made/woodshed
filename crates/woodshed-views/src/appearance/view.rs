use cambium::preferences::Preference;
use cambium::{PointerClick, button, el, lens, text};
use tabard_workshop::{WorkshopState, embedded_workshop_view, workshop_stylesheet};

use super::default_mode;
use crate::stage::{UiChild, UiState};
use crate::theme::LESS_MOTION_CSS;

pub(super) const APPEARANCE_CSS: &str = "
.appearance-options, .appearance-modes { display: flex; flex-wrap: wrap; gap: 8px; margin: 12px 0; }
.appearance-options button, .appearance-modes button { font-family: var(--tabard-font-interface, sans-serif); font-size: 13px; padding: 9px 12px; border: 1px solid currentColor; border-radius: 6px; cursor: pointer; }
.appearance-options button[aria-pressed=\"false\"], .appearance-modes button[aria-pressed=\"false\"] { background: transparent; }
.appearance-options button:focus-visible, .appearance-modes button:focus-visible, .appearance-edit:focus-visible { outline: 2px solid currentColor; outline-offset: 3px; }
.appearance-notice { margin: 10px 0; font-size: 13px; line-height: 1.5; }
";

const EMBEDDING_CSS: &str = "
.desktop-frame { display: flex; flex-direction: column; height: 100%; min-height: 0; overflow: hidden; }
.desktop-frame > .cambium-title-bar, .desktop-frame > .chrome { flex-shrink: 0; background: #ffffff; color: #253247; border-bottom: 1px solid #d4dae3; }
.woodshed-workshop { display: flex; flex: 1; flex-direction: column; min-height: 0; }
.woodshed-workshop > .tabard-workshop { flex: 1; min-height: 0; }
.woodshed-workshop-controls { display: flex; align-items: center; gap: 12px; padding: 10px 18px; background: #ffffff; border-bottom: 1px solid #dde1e7; }
.woodshed-workshop-controls p { font-size: 12px; color: #53637a; }
.woodshed-workshop > .appearance-notice { padding: 8px 18px; margin: 0; background: #fff4d8; color: #493d25; }
";

pub fn appearance_stylesheet(ui: &UiState) -> String {
    let css = if ui.appearance.workshop_open {
        format!("{}\n{}", workshop_stylesheet(), EMBEDDING_CSS)
    } else {
        format!(
            "{}\n{}",
            ui.appearance
                .resolve(&ui.app_settings.appearance)
                .stylesheet,
            tabard_workshop::fonts::FONT_ROLE_CSS
        )
    };
    format!(
        "{}\n{}\n{}\n{}",
        css,
        crate::stage::arrangement_editor::CSS,
        crate::stage::music_editor::CSS,
        LESS_MOTION_CSS
    )
}

pub fn appearance_page(ui: &UiState) -> UiChild {
    let resolved = ui.appearance.resolve(&ui.app_settings.appearance);
    let options: Vec<UiChild> = ui
        .appearance
        .options()
        .into_iter()
        .map(|option| {
            let active = option.id == resolved.theme.id;
            let id = option.id.clone();
            Box::new(
                button(option.name, move |ui: &mut UiState, _: PointerClick| {
                    ui.appearance_notice = ui
                        .appearance
                        .request_selection(&ui.app_settings.appearance, &id, None)
                        .err();
                })
                .attr("data-appearance-theme", option.id)
                .attr("aria-pressed", active.to_string())
                .attr(
                    "class",
                    if active {
                        "side-item side-active"
                    } else {
                        "side-item"
                    },
                ),
            ) as UiChild
        })
        .collect();
    let choice = ui.appearance.choice(&ui.app_settings.appearance);
    let available = ui.appearance.modes(&resolved.theme.id);
    // The one that was chosen, whatever the system makes of it.
    let chosen = choice
        .theme_mode
        .filter(|mode| available.contains(mode))
        .unwrap_or_else(|| default_mode(&resolved.theme));
    let mut modes: Vec<UiChild> = available
        .into_iter()
        .map(|mode| {
            let active = !choice.scheme_by_system && mode == chosen;
            let key = mode.as_key();
            Box::new(
                button(mode.label(), move |ui: &mut UiState, _: PointerClick| {
                    let choice = ui.appearance.resolve(&ui.app_settings.appearance);
                    ui.appearance_notice = ui
                        .appearance
                        .request_selection(
                            &ui.app_settings.appearance,
                            &choice.theme.id,
                            Some(mode.clone()),
                        )
                        .err();
                })
                .attr("data-appearance-mode", key)
                .attr("aria-pressed", active.to_string())
                .attr(
                    "class",
                    if active {
                        "side-item side-active"
                    } else {
                        "side-item"
                    },
                ),
            ) as UiChild
        })
        .collect();
    modes.push(Box::new(
        button(
            Preference::Scheme.system_label(ui.system_preferences),
            |ui: &mut UiState, _: PointerClick| {
                ui.appearance_notice = None;
                ui.appearance
                    .request_scheme_by_system(&ui.app_settings.appearance);
            },
        )
        .attr("data-appearance-mode", "system")
        .attr("aria-pressed", choice.scheme_by_system.to_string())
        .attr(
            "class",
            if choice.scheme_by_system {
                "side-item side-active"
            } else {
                "side-item"
            },
        ),
    ));
    let mut content: Vec<UiChild> = vec![
        Box::new(el("h2", text("Appearance")).attr("class", "settings-heading")),
        Box::new(el("p", text("Theme")).attr("class", "settings-line")),
        Box::new(
            el("div", options)
                .attr("class", "appearance-options")
                .attr("aria-label", "Theme"),
        ),
        Box::new(
            el(
                "div",
                (
                    el("div", text("Primary · notes")).attr("class", "join-sample join-fret-a"),
                    el("div", text("Secondary · common contacts"))
                        .attr("class", "join-sample join-fret-both"),
                    el("div", text("Tertiary · roots & selections"))
                        .attr("class", "join-sample join-fret-b"),
                ),
            )
            .attr("class", "appearance-options")
            .attr("aria-label", "Practice palette"),
        ),
        Box::new(el("p", text("Presentation mode")).attr("class", "settings-line")),
        Box::new(
            el("div", modes)
                .attr("class", "appearance-modes")
                .attr("aria-label", "Presentation mode"),
        ),
    ];
    if ui.appearance_authoring_available {
        content.push(Box::new(lens(
            |editor: &mut tabard_workshop::fonts::FontRoleEditor| {
                tabard_workshop::fonts::font_role_view(editor)
            },
            |ui: &mut UiState| &mut ui.appearance.font_editor,
        )));
        content.push(Box::new(el("p", text("Font sizes and line spacing from a theme apply to text panels and controls. Positioned fretboard and graph labels keep their existing sizes.")).attr("class", "settings-line")));
    }
    for notice in super::fonts::diagnostics(
        &resolved.theme,
        &choice.fonts,
        &ui.appearance.available_fonts,
    ) {
        content.push(Box::new(
            el("p", text(notice))
                .attr("class", "appearance-notice")
                .attr("role", "status"),
        ));
    }
    for notice in [
        resolved.fallback_reason.as_ref(),
        ui.appearance_notice.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        content.push(Box::new(
            el("p", text(notice.clone()))
                .attr("class", "appearance-notice")
                .attr("role", "status"),
        ));
    }
    if ui.appearance_authoring_available {
        content.push(Box::new(
            button("Edit appearance…", |ui: &mut UiState, _: PointerClick| {
                ui.appearance_notice = ui.appearance.begin_edit(&ui.app_settings.appearance).err();
            })
            .attr("data-action", "edit-appearance")
            .attr("class", "t-btn appearance-edit"),
        ));
        content.push(Box::new(
            el(
                "p",
                text("Edit a user copy in Tabard, save it, then choose Apply to Woodshed."),
            )
            .attr("class", "settings-line"),
        ));
    }
    Box::new(
        el("section", content)
            .attr("class", "board settings-page")
            .attr("aria-label", "Appearance settings"),
    )
}

pub fn workshop_screen(ui: &UiState) -> UiChild {
    let mut content: Vec<UiChild> = vec![Box::new(el("div", (
        button("Back to Woodshed", |ui: &mut UiState, _: PointerClick| {
            ui.appearance_notice = None;
            ui.appearance_close_app = false;
            if ui.appearance.workshop.request_close() {
                ui.appearance.workshop.cancel_close();
                ui.appearance.workshop_open = false;
            }
        }).attr("data-action", "back-to-woodshed"),
        button("Apply to Woodshed", |ui: &mut UiState, _: PointerClick| {
            ui.appearance_notice = ui.appearance
                .request_workshop_selection(&ui.app_settings.appearance).err();
        }).attr("data-action", "apply-to-woodshed").attr("class", "primary-button"),
        el("p", text("Previewing and editing here leaves your Woodshed appearance selected until you apply.")),
    )).attr("class", "woodshed-workshop-controls"))];
    if let Some(notice) = &ui.appearance_notice {
        content.push(Box::new(
            el("p", text(notice.clone()))
                .attr("class", "appearance-notice")
                .attr("role", "status"),
        ));
    }
    content.push(Box::new(lens(
        |state: &mut WorkshopState| embedded_workshop_view(state),
        |ui: &mut UiState| &mut ui.appearance.workshop,
    )));
    Box::new(
        el("div", content)
            .attr("class", "woodshed-workshop")
            .attr("data-surface", "woodshed.appearance-workshop.v1"),
    )
}
