use crate::{AppState, Child, Logic, Runtime, hooks};
use cambium_genet_winit_host::{CloseRequest, Harness, Init};
use std::{cell::RefCell, rc::Rc, sync::Arc};
use taproot::Selector;

type Host = Harness<AppState, Logic, Child>;

pub(super) fn mounted(dir: &tempfile::TempDir) -> Host {
    mounted_with_runtime(dir, Rc::new(RefCell::new(Runtime::new(None))))
}

pub(super) fn mounted_with_runtime(dir: &tempfile::TempDir, runtime: Rc<RefCell<Runtime>>) -> Host {
    let wake: armillary::Wake = Arc::new(|| {});
    let (project, _) = armillary::spawn::<
        crate::project_io::ProjectRequest,
        crate::project_io::ProjectReply,
        _,
    >(wake.clone(), |_, _| {});
    let (updates, _) = armillary::spawn::<
        crate::update::worker::UpdateCommand,
        crate::update::UpdateStatus,
        _,
    >(wake, |_, _| {});
    let mut state = AppState::new(
        project,
        crate::stems_io::spawn_stems_worker(Arc::new(|| {})).0,
        updates,
        Default::default(),
        Err("pending identity in CPU appearance receipt".into()),
        true,
    );
    state.appearance = crate::appearance::AppearanceState::load(
        dir.path().join("choice.json"),
        dir.path().join("themes.json"),
        vec![],
    );
    let sheet = state.appearance.take_stylesheet_change().unwrap();
    let mut host = Harness::with_hooks(
        Init {
            state,
            logic: crate::view::root as Logic,
            sheet,
            fonts: vec![],
            images: vec![],
        },
        hooks(&runtime),
    );
    host.layout_at(1180.0, 700.0);
    host
}

fn click(host: &mut Host, action: &str) {
    assert!(
        host.click_on(&Selector::role("button").with_attr("data-action", action)),
        "{action}"
    );
}

#[test]
fn mounted_recorder_shows_the_original_project_destination_and_library_action() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = mounted(&dir);
    host.update(|s| {
        s.app.project_places(
            &Default::default(),
            Some("Practice · Library: Rehearsal".into()),
            true,
        )
    });
    host.layout_at(1500.0, 850.0);
    host.with_dom(|dom| {
        assert_eq!(
            taproot::matching_classes(
                dom,
                &Selector::class("hocket-chip").containing("Saves in Practice")
            )
            .len(),
            1
        );
    });
    if let Some(dir) = std::env::var_os("MUSIC_PLACES_CAPTURES") {
        let capture = host.capture_portable().unwrap();
        std::fs::write(
            std::path::Path::new(&dir).join("hocket.postcard"),
            postcard::to_allocvec(&capture).unwrap(),
        )
        .unwrap();
    }
    assert!(host.click_on(&Selector::class("hocket-project-command").containing("Meres")));
    host.update(|s| {
        assert!(matches!(
            s.app.place_request(),
            Some(hocket_app::PlaceRequest::Show)
        ))
    });
}

#[test]
fn shared_workshop_text_dispatch_preserves_recorder_and_applies_only_on_request() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = mounted(&dir);
    let session = serde_json::to_value(&host.state().app.recorder.session).unwrap();
    let history_head = host.state().app.recorder.history.head;
    click(&mut host, "toggle-appearance");
    click(&mut host, "edit-appearance");
    assert!(host.state().appearance.editor_open);
    let name = host.state().appearance.workshop.draft_theme().name.clone();
    assert!(host.click_on(&Selector::role("textbox").with_attr("data-field", "name")));
    host.key_injected(" concert");
    assert_ne!(host.state().appearance.workshop.draft_theme().name, name);
    click(&mut host, "save");
    assert_eq!(
        host.state().appearance.active_id(),
        crate::appearance::PRODUCT_DEFAULT
    );
    click(&mut host, "apply-to-hocket");
    assert_ne!(
        host.state().appearance.active_id(),
        crate::appearance::PRODUCT_DEFAULT
    );
    click(&mut host, "back-to-hocket");
    assert!(!host.state().appearance.editor_open);
    assert_eq!(
        serde_json::to_value(&host.state().app.recorder.session).unwrap(),
        session
    );
    assert_eq!(host.state().app.recorder.history.head, history_head);
}

#[test]
fn cancelled_native_close_then_embedded_discard_does_not_exit_hocket() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = mounted(&dir);
    click(&mut host, "toggle-appearance");
    click(&mut host, "edit-appearance");
    host.request_close(CloseRequest::Native);
    host.relayout();
    assert!(!host.close_requested());
    assert!(host.state().appearance.close_app);
    click(&mut host, "cancel-close");
    assert!(!host.state().appearance.close_app);
    click(&mut host, "back-to-hocket");
    click(&mut host, "discard-close");
    assert!(!host.close_requested());
    assert!(!host.state().appearance.editor_open);
}

#[test]
fn shared_fields_keep_usable_height_and_titlebar_controls_stay_inside_the_viewport() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = mounted(&dir);
    for (width, height) in [(420.0, 1000.0), (1180.0, 700.0)] {
        host.layout_at(width, height);
        let toggle = host.with_dom(|dom| {
            taproot::matching_with_projection(
                dom,
                &Selector::role("button").with_attr("data-action", "toggle-appearance"),
                &host.a11y_projection(),
            )[0]
        });
        let (x, y, w, h) = host.painted_rect(toggle).unwrap();
        assert!(x >= 0.0 && y >= 0.0 && w > 0.0 && h >= 24.0 && x + w <= width + 0.1);
    }
    host.layout_at(1180.0, 700.0);
    click(&mut host, "toggle-appearance");
    click(&mut host, "edit-appearance");
    let bar = host
        .with_dom(|dom| taproot::matching_classes(dom, &Selector::class("cambium-title-bar"))[0]);
    let before = host
        .visible_rect(bar)
        .expect("visible application title bar");
    host.move_to(300.0, 250.0);
    host.wheel(0.0, 4000.0);
    assert_eq!(host.visible_rect(bar), Some(before));
    host.wheel(0.0, -4000.0);
    for (width, height) in [(420.0, 1000.0), (1180.0, 700.0)] {
        host.layout_at(width, height);
        for field in ["name", "seed-hex"] {
            let node = host.with_dom(|dom| {
                taproot::matching_with_projection(
                    dom,
                    &Selector::role("textbox").with_attr("data-field", field),
                    &host.a11y_projection(),
                )[0]
            });
            let (_, _, w, h) = host.painted_rect(node).unwrap();
            assert!(w >= 40.0 && h >= 33.9, "{field} {width}px: {w}x{h}");
        }
    }
}

#[test]
fn save_confirmation_on_native_close_saves_definition_without_applying_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = mounted(&dir);
    click(&mut host, "toggle-appearance");
    click(&mut host, "edit-appearance");
    host.request_close(CloseRequest::Native);
    host.relayout();
    click(&mut host, "save-close");
    assert!(host.close_requested());
    assert!(dir.path().join("themes.json").exists());
    assert!(!dir.path().join("choice.json").exists());
}

#[test]
fn saved_same_identity_reopens_for_apply_without_changing_installed_appearance() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = mounted(&dir);
    click(&mut host, "toggle-appearance");
    click(&mut host, "edit-appearance");
    click(&mut host, "save");
    click(&mut host, "apply-to-hocket");
    click(&mut host, "back-to-hocket");
    let id = host.state().appearance.active_id().to_string();
    let installed = host.state().appearance.stylesheet();
    click(&mut host, "edit-appearance");
    host.update(|state| {
        *state
            .appearance
            .workshop
            .text_field_mut("mode-sheet")
            .unwrap() = cambium::TextInput::new(".hocket-app { background:#123456; }");
        state.appearance.workshop.apply_stylesheet();
    });
    click(&mut host, "save");
    click(&mut host, "back-to-hocket");
    assert_eq!(host.state().appearance.stylesheet(), installed);
    click(&mut host, "edit-appearance");
    assert_eq!(host.state().appearance.workshop.draft_theme().id, id);
    assert!(!host.state().appearance.workshop.has_changes());
    click(&mut host, "apply-to-hocket");
    click(&mut host, "back-to-hocket");
    assert_eq!(host.state().appearance.active_id(), id);
    assert!(
        host.state()
            .appearance
            .stylesheet()
            .ends_with(".hocket-app { background:#123456; }")
    );
    assert!(!host.close_requested());
}

#[test]
fn canonical_mode_changes_preserve_the_visible_record_dot() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = mounted(&dir);
    let dot = |host: &Host| {
        host.with_dom(|dom| {
            taproot::matching_classes(dom, &Selector::class("hocket-recorder-record-core"))[0]
        })
    };
    let baseline = host.computed_value(dot(&host), "background-color").unwrap();
    click(&mut host, "toggle-appearance");
    assert!(
        host.click_on(
            &Selector::role("button").with_attr("data-appearance-theme", "theme:default")
        )
    );
    for mode in ["light", "dark", "hc_light", "hc_dark"] {
        assert!(
            host.click_on(&Selector::role("button").with_attr("data-appearance-mode", mode)),
            "{mode}"
        );
        let node = dot(&host);
        let (_, _, width, height) = host.painted_rect(node).unwrap();
        assert!(
            width >= 35.9 && height >= 35.9,
            "{mode}: record dot {width}x{height}"
        );
        assert_eq!(
            host.computed_value(node, "background-color"),
            Some(baseline.clone()),
            "{mode}"
        );
    }
}

#[test]
fn standalone_uses_one_shared_recorder_status_node() {
    let dir = tempfile::tempdir().unwrap();
    let host = mounted(&dir);
    let status = host.state().app.recorder.audio_status_label().to_string();
    let matches = host.with_dom(|dom| {
        taproot::matching_with_projection(
            dom,
            &Selector::role("status").containing(&status),
            &host.a11y_projection(),
        )
    });
    assert_eq!(matches.len(), 1);
    assert!(host.with_dom(|dom| {
        taproot::matching_with_projection(
            dom,
            &Selector::class("audio-status"),
            &host.a11y_projection(),
        )
        .is_empty()
    }));
}

#[test]
fn separate_stems_is_reachable_from_the_desktop_toolbar() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = mounted(&dir);
    let head = host.state().app.recorder.history.head;
    let command = Selector::role("button").with_attr(
        "aria-label",
        "Split the armed track's newest layer into stem tracks",
    );
    assert!(host.click_on(&command));
    assert!(host.state().app.project_status_label().contains("stem"));
    assert_eq!(host.state().app.recorder.history.head, head);
}

#[test]
fn hocket_looks_as_the_system_wants_until_a_person_decides_for_it() {
    use cambium::preferences::{Contrast, Preferences, Scheme};
    use tabard::theme::registry::Mode;
    let dir = tempfile::tempdir().unwrap();
    let mut host = mounted(&dir);
    let set = |host: &mut Host, system: Preferences| {
        host.set_system_preferences(system);
        host.after_dispatch();
        host.relayout();
    };
    let shown = |host: &Host| {
        let applied = host.state().appearance.applied()?;
        applied.resolved.theme_mode.clone()
    };
    let strong_day = Preferences {
        contrast: Contrast::More,
        scheme: Some(Scheme::Light),
        ..Preferences::default()
    };
    assert_eq!(shown(&host), None);
    set(&mut host, strong_day);
    assert_eq!(
        shown(&host),
        Some(Mode::HcDark),
        "it stays dark until a person leaves that to the system"
    );
    click(&mut host, "toggle-appearance");
    let mode = |mode| Selector::role("button").with_attr("data-appearance-mode", mode);
    assert!(host.click_on(&mode("system")));
    assert_eq!(shown(&host), Some(Mode::HcLight));
    let normal = Selector::role("radio").with_attr("aria-label", "Normal");
    assert!(host.click_on(&normal));
    assert_eq!(shown(&host), Some(Mode::Light));
    assert!(dir.path().join("preferences.json").exists());
    assert!(host.click_on(&mode("dark")));
    set(&mut host, Preferences::default());
    assert_eq!(shown(&host), Some(Mode::Dark));
}

#[test]
fn update_scenario_can_still_target_the_desktop_download_action() {
    let dir = tempfile::tempdir().unwrap();
    let mut host = mounted(&dir);
    host.update(|state| {
        state.apply_update_status(crate::update::UpdateStatus::Available {
            version: "0.3.0".into(),
        })
    });
    host.relayout();
    assert!(host.click_on(&Selector::class("update-action").containing("download")));
}
