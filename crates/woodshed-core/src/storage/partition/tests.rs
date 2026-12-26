use super::*;
use crate::storage::{SessionStore, decode_session};
use muniment::Backend;
use serde_json::{Value, json};

fn find_key(value: &Value, key: &str) -> bool {
    match value {
        Value::Array(items) => items.iter().any(|value| find_key(value, key)),
        Value::Object(fields) => {
            fields.contains_key(key) || fields.values().any(|value| find_key(value, key))
        },
        _ => false,
    }
}

#[test]
fn catalog_cursors_and_workspace_do_not_travel_even_inside_saved_explorations() {
    let mut session = PersistedSession {
        workspace_json: Some("local workspace".into()),
        scope_navigation_json: Some("local routes".into()),
        relationship_reading_json: Some("local cached reading".into()),
        overview_presentation_json: Some("local overview".into()),
        root_idx: 4,
        ..Default::default()
    };
    let mut old = CatalogExplorationState {
        root_idx: 3,
        ..Default::default()
    };
    old.stage_settings.set_graph_width = 773;
    let current = CatalogExplorationState {
        root_idx: 7,
        search_query: "alternating bass".into(),
        ..Default::default()
    };
    session
        .catalog_explorations
        .create(&mut old, "Bass", current);
    session.active_exploration = Some(old);
    let expected = serde_json::to_value(&session).unwrap();
    let encoded = session.into_local_checkpoint().unwrap();
    let wire: Value = serde_json::from_str(&encoded).unwrap();
    for key in [
        "workspace_json",
        "scope_navigation_json",
        "relationship_reading_json",
        "overview_presentation_json",
        "root_idx",
        "set_graph_width",
        "board_layout",
    ] {
        assert!(
            !find_key(&wire["authored"], key),
            "{key} leaked into the music record"
        );
        assert!(
            find_key(&wire["device"], key),
            "{key} was not retained locally"
        );
    }
    let stored = decode_session(&encoded).unwrap().session;
    assert_eq!(serde_json::to_value(stored).unwrap(), expected);
    let music: AuthoredSession = serde_json::from_value(wire["authored"].clone()).unwrap();
    let fresh_device = PersistedSession::default().into_parts().1;
    let received = music.with_device(fresh_device).unwrap();
    let active = received.active_exploration.unwrap();
    assert_eq!(active.search_query, "alternating bass");
    assert_eq!(active.root_idx, CatalogExplorationState::default().root_idx);
    assert_eq!(received.workspace_json, None);
    assert_eq!(
        received.catalog_explorations.inactive[0]
            .state
            .stage_settings
            .set_graph_width,
        DEFAULT_SET_GRAPH_WIDTH
    );
}

#[test]
fn a_changed_active_exploration_uses_the_receiving_devices_own_cursor() {
    let mut session = PersistedSession::default();
    let first = session.catalog_explorations.active_id;
    let mut current = CatalogExplorationState {
        chord_idx: 12,
        ..Default::default()
    };
    let second = session.catalog_explorations.create(
        &mut current,
        "Other chords",
        CatalogExplorationState {
            chord_idx: 37,
            ..Default::default()
        },
    );
    session.active_exploration = Some(current.clone());
    let device = session.clone().into_parts().1;
    assert!(session.catalog_explorations.activate(first, &mut current));
    current.chord_idx = 99;
    session.active_exploration = Some(current);
    let received = session.into_parts().0.with_device(device).unwrap();
    assert_eq!(received.active_exploration.unwrap().chord_idx, 12);
    assert_eq!(received.catalog_explorations.inactive[0].id, second);
    assert_eq!(
        received.catalog_explorations.inactive[0].state.chord_idx,
        37
    );
}

#[test]
fn local_settings_and_portable_preferences_recombine_through_the_store() {
    let mut settings = AppSettings::default();
    settings.appearance.theme = "Ember".into();
    settings.tuning.tuning_idx = 3;
    settings.accessibility.less_motion = Some(true);
    settings.page = SettingsPage::AudioMidi;
    settings.stage.set_graph_width = 815;
    let wire: Value =
        serde_json::from_str(&settings.clone().into_local_checkpoint().unwrap()).unwrap();
    for key in ["theme", "tuning_idx", "less_motion"] {
        assert!(find_key(&wire["authored"], key));
        assert!(!find_key(&wire["device"], key));
    }
    for key in ["page", "board_layout", "orientation", "set_graph_width"] {
        assert!(find_key(&wire["device"], key));
        assert!(!find_key(&wire["authored"], key));
    }
    let backing = muniment::MemoryBackend::default();
    let store = SessionStore::new(crate::sealed_backend::SealedBackend::new(
        backing.clone(),
        [7; 32],
    ));
    store.try_save_settings(&wire.to_string()).unwrap();
    assert_eq!(
        decode_settings(&store.load_settings().unwrap()).unwrap(),
        settings
    );
    assert_eq!(decode_settings(&wire.to_string()).unwrap(), settings);
    let slot = super::super::SETTINGS_SLOT;
    let ciphertext = pollster::block_on(backing.get(slot)).unwrap().unwrap();
    assert!(serde_json::from_slice::<Value>(&ciphertext).is_err());
    let saved = pollster::block_on(store.backend().get(slot))
        .unwrap()
        .unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&saved).unwrap(), wire);
    let mut spoof = wire;
    spoof["authored"]["device_port"] = json!("local port");
    assert!(decode_settings(&spoof.to_string()).is_err());
    pollster::block_on(store.backend().put(slot, spoof.to_string().as_bytes())).unwrap();
    assert!(store.load_settings().is_none());
    assert!(store.write_refusal().is_some());
}

#[test]
fn unknown_versions_and_wrong_slot_refuse_instead_of_defaulting() {
    let settings = AppSettings::default().into_local_checkpoint().unwrap();
    assert!(decode_session(&settings).is_err());
    assert!(
        decode_settings(r#"{"woodshed_checkpoint":"settings/2","authored":{},"device":{}}"#)
            .is_err()
    );
    let old = r#"{"tab":"Practice","bpm":104}"#;
    let legacy = decode_session(old).unwrap();
    assert_eq!(legacy.session.section, AppSection::Stage);
    assert_eq!(legacy.legacy_settings.unwrap().metronome.bpm, 104.0);
}
