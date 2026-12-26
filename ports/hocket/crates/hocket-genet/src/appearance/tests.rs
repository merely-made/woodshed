use super::*;
use tabard::theme::registry::THEME_ID_DEFAULT;
use tabard::{Theme, library::ThemeLibraryStore};

fn loaded(dir: &tempfile::TempDir) -> AppearanceState {
    AppearanceState::load(
        dir.path().join("choice.json"),
        dir.path().join("themes.json"),
        vec![],
    )
}

#[test]
fn builtin_resolution_carries_the_chosen_measures_into_the_palette() {
    let dir = tempfile::tempdir().unwrap();
    let mut choice = ThemeChoice::new(PRODUCT_DEFAULT, Some(Mode::Light));
    choice.measures.density = Some(tabard::Density::Compact);
    std::fs::write(
        dir.path().join("choice.json"),
        serde_json::to_vec(&choice).unwrap(),
    )
    .unwrap();
    let mut state = loaded(&dir);
    let resolved = state.applied().unwrap();
    assert_eq!(resolved.resolved.measures, choice.measures);
    assert_eq!(resolved.measures.density, tabard::Density::Compact);
    state.select(THEME_ID_DEFAULT, Some(Mode::Light)).unwrap();
    let resolved = state.applied().unwrap();
    assert_eq!(resolved.measures.density, tabard::Density::Compact);
    let tabard::ThemePresentation::Derived(palette) = &resolved.presentation else {
        panic!("a light palette is derived");
    };
    assert!(palette.css_custom_properties().contains("--tabard-control-2: 24px;"));
}

#[test]
fn missing_preferences_keep_warm_default_without_writing_files() {
    let dir = tempfile::tempdir().unwrap();
    let state = loaded(&dir);
    assert_eq!(state.active_id(), PRODUCT_DEFAULT);
    assert!(state.stylesheet().contains("--ground: #17130e"));
    assert!(state.authoring_available);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn save_is_separate_from_apply_and_same_id_changes_hold_the_applied_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = loaded(&dir);
    state.begin_edit().unwrap();
    let id = state.workshop.draft_theme().id.clone();
    assert_ne!(id, PRODUCT_DEFAULT);
    assert!(state.apply_workshop().is_err());
    state.workshop.save();
    assert_eq!(state.active_id(), PRODUCT_DEFAULT);
    state.apply_workshop().unwrap();
    state.commit_requested();
    assert_eq!(state.active_id(), id);
    state.editor_open = false;
    let before = state.stylesheet();
    state.begin_edit().unwrap();
    assert_eq!(state.workshop.draft_theme().id, id);
    *state.workshop.text_field_mut("mode-sheet").unwrap() =
        cambium::TextInput::new(".hocket-app { background:#123456; }");
    state.workshop.apply_stylesheet();
    state.workshop.save();
    state.editor_open = false;
    assert_eq!(state.stylesheet(), before);
    state.begin_edit().unwrap();
    assert_eq!(state.workshop.draft_theme().id, id);
    assert!(!state.workshop.has_changes());
    state.apply_workshop().unwrap();
    state.commit_requested();
    state.editor_open = false;
    assert!(state.stylesheet().ends_with(".hocket-app { background:#123456; }"));
    assert_eq!(loaded(&dir).stylesheet(), state.stylesheet());
}

#[test]
fn all_canonical_modes_use_shared_roles_without_erasing_recording_semantics() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = loaded(&dir);
    for mode in MODES {
        state.select(THEME_ID_DEFAULT, Some(mode.clone())).unwrap();
        assert_eq!(
            state.applied().unwrap().resolved.theme_mode.as_ref(),
            Some(&mode)
        );
        let css = state.stylesheet();
        assert!(css.contains("--tabard-color-bg:"));
        assert!(css.contains("--record: #e2493a"));
        assert!(css.contains("--voice-teal: #56b3a8"));
    }
    state.select(PRODUCT_DEFAULT, None).unwrap();
    assert_eq!(loaded(&dir).active_id(), PRODUCT_DEFAULT);
}

#[test]
fn corrupt_library_and_preferences_remain_intact_and_block_writes() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("themes.json"), "bad library").unwrap();
    std::fs::write(dir.path().join("choice.json"), "bad choice").unwrap();
    let mut state = loaded(&dir);
    assert!(!state.authoring_available);
    assert!(state.begin_edit().is_err());
    assert!(state.select(THEME_ID_DEFAULT, None).is_err());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("themes.json")).unwrap(),
        "bad library"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("choice.json")).unwrap(),
        "bad choice"
    );
    assert_eq!(state.diagnostics().len(), 2);
}

#[test]
fn failed_choice_write_does_not_install_candidate_or_change_the_previous_choice() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = loaded(&dir);
    state.select(THEME_ID_DEFAULT, Some(Mode::Dark)).unwrap();
    let before = state.stylesheet();
    std::fs::remove_file(dir.path().join("choice.json")).unwrap();
    std::fs::create_dir(dir.path().join("choice.json")).unwrap();
    assert!(state.select(THEME_ID_DEFAULT, Some(Mode::Light)).is_err());
    assert_eq!(state.stylesheet(), before);
}

#[test]
fn missing_theme_request_survives_fallback_and_custom_mode_keeps_exact_css() {
    let dir = tempfile::tempdir().unwrap();
    let choice = ThemeChoice::new("user:missing", Some(Mode::Dark));
    std::fs::write(
        dir.path().join("choice.json"),
        serde_json::to_vec(&choice).unwrap(),
    )
    .unwrap();
    let state = loaded(&dir);
    assert!(!state.diagnostics().is_empty());
    assert_eq!(state.store.choice(), &choice);
    let mut theme = Theme::new("user:concert", "Concert", crate::theme::builtin().seeds);
    theme.mode_sheets.insert(
        "custom:concert".into(),
        vec![".hocket-app { color:#abcdef; }".into()],
    );
    ThemeLibraryStore::load(dir.path().join("themes.json"))
        .unwrap()
        .save(&[theme])
        .unwrap();
    let mut state = loaded(&dir);
    state
        .select("user:concert", Some(Mode::Custom("concert".into())))
        .unwrap();
    assert!(state.stylesheet().ends_with(".hocket-app { color:#abcdef; }"));
    assert_eq!(loaded(&dir).stylesheet(), state.stylesheet());
}

#[test]
fn external_library_change_blocks_unsaved_theme_application() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = loaded(&dir);
    state.begin_edit().unwrap();
    std::fs::write(dir.path().join("themes.json"), "external edit").unwrap();
    state.workshop.save();
    assert!(state.apply_workshop().is_err());
    assert_eq!(state.active_id(), PRODUCT_DEFAULT);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("themes.json")).unwrap(),
        "external edit"
    );
}
#[test]
fn library_and_choice_paths_cannot_share_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("appearance.json");
    let mut state = AppearanceState::load(path.clone(), path.clone(), vec![]);
    assert!(!state.authoring_available);
    assert!(state.select(THEME_ID_DEFAULT, None).is_err());
    assert!(!path.exists());
}

#[test]
fn exports_protect_selection_settings_and_private_data_before_replace() {
    let dir = tempfile::tempdir().unwrap();
    let settings = dir.path().join("update-settings.json");
    let private = dir.path().join("custody");
    let identity = private.join("family-persona.json");
    let mut state = AppearanceState::load(
        dir.path().join("choice.json"),
        dir.path().join("themes.json"),
        vec![settings.clone()],
    );
    state
        .workshop
        .set_protected_export_directories(vec![private]);
    state.begin_edit().unwrap();
    for path in [dir.path().join("choice.json"), settings, identity] {
        state.workshop.request_export();
        let artifact = state.workshop.take_export().unwrap();
        state.workshop.complete_export(artifact, Some(path.clone()));
        assert!(state.workshop.status().contains("protected application"));
        assert!(!path.exists());
        state.workshop.replace_export();
        assert!(!path.exists());
    }
    assert!(state.workshop.has_changes());
}
#[test]
fn hocket_warm_modes_keep_the_product_identity_and_restore_each_mode() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = loaded(&dir);
    for mode in MODES {
        state.select(PRODUCT_DEFAULT, Some(mode.clone())).unwrap();
        assert_eq!(state.active_id(), PRODUCT_DEFAULT);
        let restored = loaded(&dir);
        assert_eq!(
            restored.applied().unwrap().resolved.theme_mode.as_ref(),
            Some(&mode)
        );
        assert_eq!(restored.stylesheet(), state.stylesheet());
    }
}
#[cfg(unix)]
#[test]
fn missing_choice_and_library_files_cannot_alias_through_a_parent_symlink() {
    let dir = tempfile::tempdir().unwrap();
    let alias = dir.path().join("alias");
    std::os::unix::fs::symlink(dir.path(), &alias).unwrap();
    let path = dir.path().join("appearance.json");
    let mut state = AppearanceState::load(path.clone(), alias.join("appearance.json"), vec![]);
    assert!(!state.authoring_available);
    assert!(state.select(THEME_ID_DEFAULT, None).is_err());
    assert!(!path.exists());
}

#[test]
fn appearance_stores_cannot_replace_application_files_or_nested_aliases() {
    let dir = tempfile::tempdir().unwrap();
    let protected = dir.path().join("settings.json");
    std::fs::write(&protected, "keep application bytes").unwrap();
    for (selection, library) in [
        (protected.clone(), dir.path().join("themes.json")),
        (dir.path().join("choice.json"), protected.clone()),
    ] {
        let mut state = AppearanceState::load(selection, library, vec![protected.clone()]);
        assert!(!state.authoring_available);
        assert!(state.select(THEME_ID_DEFAULT, None).is_err());
        assert_eq!(
            std::fs::read_to_string(&protected).unwrap(),
            "keep application bytes"
        );
    }
    #[cfg(unix)]
    {
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(dir.path(), &alias).unwrap();
        let real = dir.path().join("absent/nested/choice.json");
        let aliased = alias.join("absent/nested/choice.json");
        assert!(same_destination(&real, &aliased));
        let state = AppearanceState::load(real, aliased, vec![]);
        assert!(!state.authoring_available);
    }
}

#[test]
fn preferences_are_kept_beside_the_choice_and_win_over_the_system() {
    use cambium::preferences::{Contrast, Motion, Preferences};
    let dir = tempfile::tempdir().unwrap();
    let mut state = loaded(&dir);
    let own = state.stylesheet();
    let strong = Preferences {
        contrast: Contrast::More,
        ..Preferences::default()
    };
    state.hear_system(strong);
    let shown = |state: &AppearanceState| state.applied()?.resolved.theme_mode.clone();
    assert_eq!(shown(&state), Some(Mode::HcDark));
    assert_ne!(state.stylesheet(), own);

    state.choose_preferences(PreferenceChoices {
        contrast: Some(Contrast::Normal),
        ..PreferenceChoices::default()
    });
    assert_eq!(state.stylesheet(), own);
    let mut again = loaded(&dir);
    again.hear_system(strong);
    assert_eq!(again.stylesheet(), own);
    again.choose_preferences(PreferenceChoices {
        motion: Some(Motion::Reduced),
        ..PreferenceChoices::default()
    });
    let theme = again.applied().unwrap();
    assert_eq!(theme.measures.motion, tabard::Motion::Reduced);
    assert_eq!(shown(&again), Some(Mode::HcDark));
}

#[test]
fn unreadable_preferences_stay_as_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(PREFERENCE_FILE);
    std::fs::write(&path, "bad preferences").unwrap();
    let mut state = loaded(&dir);
    assert_eq!(state.diagnostics().len(), 1);
    let choices = PreferenceChoices {
        text_scale: Some(1.5),
        ..PreferenceChoices::default()
    };
    state.choose_preferences(choices);
    assert_eq!(state.preferences().choices, choices);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "bad preferences");
}
