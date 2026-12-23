use super::*;

#[test]
fn the_command_vocabulary_parses_every_documented_label() {
    assert_eq!(
        parse_named("play"),
        Some(Named::Command(CompactCommand::Play))
    );
    assert_eq!(parse_named("skip-back"), Some(Named::SkipBack));
    assert_eq!(parse_named("skip-forward"), Some(Named::SkipForward));
    assert_eq!(
        parse_named("tab:settings"),
        Some(Named::Command(CompactCommand::SelectTab(
            SurfaceTab::Settings
        )))
    );
    assert_eq!(
        parse_named("scene:orrery"),
        Some(Named::Command(CompactCommand::SelectScene(Scene::Orrery)))
    );
    assert_eq!(
        parse_named("layout:rail"),
        Some(Named::Command(CompactCommand::SetLayout(Layout::Rail)))
    );
    assert_eq!(
        parse_named("seed:brand"),
        Some(Named::Seed(ThemeSeed::BrandShell))
    );
    assert_eq!(
        parse_named("mode:hc-light"),
        Some(Named::Mode(ThemeMode::HcLight))
    );
    assert_eq!(
        parse_named("seek:1240"),
        Some(Named::Command(CompactCommand::Seek(1_240)))
    );
    assert_eq!(
        parse_named("select:local-one"),
        Some(Named::Command(CompactCommand::SelectItem(ItemId(
            "local-one".into()
        ))))
    );
    assert_eq!(
        parse_named("feed:http://127.0.0.1:8765/feed.xml"),
        Some(Named::Command(CompactCommand::SelectPlace(
            LibraryPlace::Feed("http://127.0.0.1:8765/feed.xml".into())
        )))
    );
    assert_eq!(
        parse_named("place:overview"),
        Some(Named::Command(CompactCommand::SelectPlace(
            LibraryPlace::Overview
        )))
    );
    assert_eq!(
        parse_named("place:local"),
        Some(Named::Command(CompactCommand::SelectPlace(
            LibraryPlace::LocalAudio
        )))
    );
}

#[test]
fn an_unknown_label_is_a_miss_the_loop_can_fail_on() {
    assert_eq!(parse_named("fly"), None);
    assert_eq!(parse_named("tab:nowhere"), None);
    assert_eq!(parse_named("seek:soon"), None);
    assert_eq!(parse_named("select:"), None);
    assert_eq!(parse_named("feed:"), None);
    assert_eq!(parse_named("subscribe: "), None);
}

#[test]
fn subscribing_uses_the_shipping_command_and_preserves_the_url() {
    let url = "https://example.test/rss?format=xml&show=a:b";
    let mut state = RedshankSurfaceState::default();
    apply(
        &mut state,
        parse_named(&format!("subscribe: {url} ")).unwrap(),
    );
    assert_eq!(
        state.drain_commands().collect::<Vec<_>>(),
        [CompactCommand::Subscribe(url.to_owned())]
    );
    assert!(
        state.feeds.is_empty(),
        "the worker owns subscription import"
    );
}

#[test]
fn applying_a_label_emits_a_real_command() {
    let mut state = RedshankSurfaceState::default();
    apply(&mut state, parse_named("play").unwrap());
    apply(&mut state, parse_named("skip-back").unwrap());
    let commands: Vec<_> = state.drain_commands().collect();
    assert_eq!(
        commands,
        vec![CompactCommand::Play, CompactCommand::SkipBackward(15_000),]
    );
}

#[test]
fn a_seed_change_moves_the_scope_class_and_persists() {
    let mut state = RedshankSurfaceState::default();
    assert_eq!(state.scope_class(), "t-redshank");
    apply(&mut state, parse_named("seed:brand").unwrap());
    assert_eq!(state.scope_class(), "t-dark");
    apply(&mut state, parse_named("mode:light").unwrap());
    assert_eq!(state.scope_class(), "t-light");
    let commands: Vec<_> = state.drain_commands().collect();
    assert_eq!(commands.len(), 2, "each carries the settings to persist");
    assert!(matches!(
        commands[1],
        CompactCommand::UpdateSettings(ref s)
            if s.seed == ThemeSeed::BrandShell && s.mode == ThemeMode::Light
    ));
}

#[test]
fn observed_reports_one_event_per_transition() {
    let before = Observed::default();
    let mut state = RedshankSurfaceState::default();
    state.active_tab = SurfaceTab::Notes;
    state.layout = Layout::Rail;
    let now = Observed::read(&state);
    let events = before.diff(&now);
    assert!(events.contains(&"tab Notes".to_string()), "{events:?}");
    assert!(events.contains(&"layout rail".to_string()), "{events:?}");
    assert!(now.diff(&now).is_empty());
}

#[test]
fn position_events_are_bucketed_to_seconds() {
    let a = Observed {
        position_ms: 1_100,
        ..Observed::default()
    };
    let b = Observed {
        position_ms: 1_400,
        ..a.clone()
    };
    let c = Observed {
        position_ms: 2_050,
        ..a.clone()
    };
    assert!(a.diff(&b).is_empty(), "same second, no event");
    assert_eq!(a.diff(&c), vec!["position 2".to_string()]);
}

#[test]
fn the_key_verb_knows_the_documented_shortcuts() {
    assert!(matches!(
        parse_key("space"),
        Some(Key::Named(NamedKey::Space))
    ));
    assert!(matches!(parse_key("n"), Some(Key::Character(_))));
    assert!(parse_key("hyperspace").is_none());
}

#[test]
fn quiescence_waits_for_host_work_and_readback_but_not_playing() {
    let mut state = RedshankSurfaceState::default();
    state.compact.transport = TransportState::Playing;
    assert!(!product_busy(&state, false, false));
    assert!(product_busy(&state, true, false));
    assert!(product_busy(&state, false, true));
    state.compact.transport = TransportState::Buffering;
    assert!(product_busy(&state, false, false));
    state.compact.transport = TransportState::Paused;
    assert!(!product_busy(&state, false, false));
}

#[test]
fn product_observation_retains_each_transition_once() {
    let mut product = Product {
        sheet: redshank_surfaces::sheet(),
        events: Vec::new(),
        observed: Observed::default(),
        host_busy: false,
        diagnostics: crate::diagnostics::Diagnostics::new(
            false,
            "scenario-test".into(),
            apparatus_core::RetentionLimits {
                max_records: 0,
                max_bytes: 0,
                max_age: std::time::Duration::ZERO,
            },
        ),
        diagnostic_cursor: None,
        capture: None,
    };
    let mut state = RedshankSurfaceState::default();
    product.note_events(&state);
    product.events.clear();
    state.active_tab = SurfaceTab::Notes;
    product.note_events(&state);
    product.note_events(&state);
    assert_eq!(product.events, vec!["tab Notes"]);
}
