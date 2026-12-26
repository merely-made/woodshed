use super::*;
use crate::appearance::{
    AppearanceState, appearance_page, appearance_stylesheet, commit_selection,
};
use crate::theme::ThemeMode;
use cambium::el;
use cambium::preferences::Scheme;
use cambium_genet_winit_host::{Harness, HostHooks, Init};
use tabard::theme::registry::Mode;
use tabard::{SystemLook, Theme};
use taproot::Selector;
use woodshed_core::settings::AppearanceSettings;

type Host = Harness<UiState, fn(&UiState) -> UiChild, UiChild>;

fn root(ui: &UiState) -> UiChild {
    Box::new(el("div", (appearance_page(ui), preference_controls(ui))))
}

fn mount() -> Host {
    let mut hooks: HostHooks<UiState, fn(&UiState) -> UiChild, UiChild> = HostHooks::inert();
    hooks.after_dispatch = Box::new(|ctx| {
        ctx.runner.update(|ui| {
            commit_selection(ui, |_| Ok(()));
        });
        follow_preferences(ctx);
        *ctx.set_sheet = Some(appearance_stylesheet(ctx.runner.state()));
    });
    let ui = UiState::new();
    let init = Init {
        sheet: appearance_stylesheet(&ui),
        state: ui,
        logic: root as fn(&UiState) -> UiChild,
        fonts: vec![],
        images: vec![],
    };
    let mut host = Harness::with_hooks(init, hooks);
    host.layout_at(1280.0, 3000.0);
    host
}

fn settle(host: &mut Host) {
    for _ in 0..2 {
        host.after_dispatch();
        host.relayout();
    }
}

fn set(host: &mut Host, system: Preferences) {
    host.set_system_preferences(system);
    settle(host);
}

fn pick(host: &mut Host, control: Selector) {
    assert!(host.click_on(&control), "{control:?}");
    settle(host);
}

fn row(name: &str) -> Selector {
    Selector::role("radio").with_attr("aria-label", name)
}

fn mode(key: &str) -> Selector {
    Selector::role("button").with_attr("data-appearance-mode", key)
}

/// The mode that is shown, and that the page has its colours.
fn shown(host: &Host) -> Mode {
    let ui = host.state();
    let now = ui.appearance.resolve(&ui.app_settings.appearance);
    let heading = Selector::class("settings-heading");
    let node = host.with_dom(|dom| taproot::matching_classes(dom, &heading)[0]);
    let color = host.computed_value(node, "color").unwrap();
    let wanted = now.palette.text_header;
    assert_eq!(
        color.replace(' ', "").replace("rgba", "rgb").replace(",1)", ")"),
        format!("rgb({},{},{})", wanted.r, wanted.g, wanted.b)
    );
    now.mode
}

#[test]
fn woodshed_looks_as_the_system_wants_until_a_person_decides_for_it() {
    let mut host = mount();
    let usual = shown(&host);
    let strong = Preferences {
        motion: Motion::Reduced,
        contrast: Contrast::More,
        text_scale: 1.5,
        ..Preferences::default()
    };
    set(&mut host, strong);
    assert_eq!(shown(&host), usual.clone().with_high_contrast());
    assert_eq!(host.preferences(), strong);

    pick(&mut host, row("Normal"));
    pick(&mut host, row("Full"));
    assert_eq!(shown(&host), usual);
    let now = host.preferences();
    assert_eq!((now.motion, now.text_scale), (Motion::Full, 1.5));
    let kept = &host.state().app_settings.accessibility;
    assert_eq!(
        (kept.less_motion, kept.more_contrast, kept.text_size),
        (Some(false), Some(false), None)
    );

    pick(&mut host, row("As in the system (more)"));
    assert_eq!(shown(&host), usual.with_high_contrast());
}

#[test]
fn a_mode_is_a_decision_and_another_theme_is_not() {
    let mut host = mount();
    let night = |scheme| Preferences {
        scheme: Some(scheme),
        ..Preferences::default()
    };
    let usual = shown(&host);
    set(&mut host, night(Scheme::Light));
    assert_eq!(shown(&host), usual, "a theme has its own mode");
    pick(&mut host, mode("system"));
    assert_eq!(shown(&host), Mode::Light);
    let ember = ThemeMode::Ember.theme_id();
    let theme = Selector::role("button").with_attr("data-appearance-theme", ember);
    pick(&mut host, theme);
    assert_eq!(shown(&host), Mode::Light);
    set(&mut host, night(Scheme::Dark));
    assert_eq!(shown(&host), Mode::Dark);
    pick(&mut host, mode("light"));
    assert_eq!(shown(&host), Mode::Light);
    set(&mut host, night(Scheme::Light));
    set(&mut host, night(Scheme::Dark));
    assert_eq!(shown(&host), Mode::Light);
}

#[test]
fn an_applied_theme_follows_the_system_as_it_was_when_it_was_applied() {
    let mut state = AppearanceState::in_memory();
    let theme = Theme::new("theme:applied", "Applied", ThemeMode::Slate.seeds());
    let save = |state: &mut AppearanceState, theme: &Theme| {
        let json = tabard::portable::theme_json(theme).unwrap();
        state.workshop.import_theme_json(&json);
        state.workshop.save();
    };
    save(&mut state, &theme);
    let mut settings = AppearanceSettings::default();
    state.select(&mut settings, &theme.id, None).unwrap();
    settings.theme_choice.as_mut().unwrap().scheme_by_system = true;
    state.resolve(&settings);

    let mut later = theme.clone();
    later.seeds.neutral = tinct::color_from_hex("#5a1414").unwrap();
    save(&mut state, &later);
    for (dark, mode) in [(false, Mode::Light), (true, Mode::Dark)] {
        state.set_look(SystemLook {
            dark: Some(dark),
            ..SystemLook::default()
        });
        let now = state.resolve(&settings);
        assert_eq!(now.mode, mode);
        assert_eq!(now.palette, theme.palette_for_mode(&mode).unwrap().palette);
    }
}
