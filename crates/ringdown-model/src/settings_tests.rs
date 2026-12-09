use super::*;
use crate::{ControllerBinding, ControllerKind, Press, Shortcut};

fn full() -> Settings {
    let mut settings = Settings::default();
    let profile = settings.active_mut().unwrap();
    let next = profile
        .action_mut(&ActionId::new("effect-next").unwrap())
        .unwrap();
    next.press = Press::Momentary;
    next.mapping.keyboard = Some(Shortcut {
        key: "n".into(),
        shift: true,
        alt: false,
    });
    next.mapping.controller = Some(ControllerBinding {
        channel: 16,
        kind: ControllerKind::ControlChange,
        number: 127,
    });
    let binding = next.binding_mut().unwrap();
    binding.enabled = true;
    binding.release = Some(0);
    binding.release_ms = 250;
    profile.actions.extend(Profile::app_link_actions());
    settings.profiles.push(Profile {
        name: "Gig".into(),
        actions: Vec::new(),
    });
    settings.active_profile = 1;
    settings.setups.push(Setup {
        id: SetupId::new("blues-in-a").unwrap(),
        name: "Blues in A".into(),
        tone_slot: Some(3),
        bpm: Some(92.5),
        meter: Some((3, 4)),
        pattern: Some("03-Shuffle.mid".into()),
        note: "Capo off".into(),
    });
    settings.capabilities.mark(
        FirmwareKey("guitar-1/fw-2.1".into()),
        ActionId::new("effect-next").unwrap(),
        Evidence::Confirmed {
            on: "2026-12-08".into(),
        },
    );
    settings.link_policy = LinkPolicy::OneAtATime {
        auto_switch_by_screen: true,
    };
    settings.pairing = Pairing::Compatibility;
    settings.live_apply_tone_edits = true;
    settings.usb_volume_override = Some("/tmp/HYVIBE".into());
    settings.guitar_export = GuitarExport {
        intro: Intro::CountIn,
        body_bars: 4,
    };
    settings.written_files.push(WrittenFile {
        name: "07-Shuffle.mid".into(),
        sha256: "ab".repeat(32),
    });
    settings
}

#[test]
fn settings_round_trip_every_field() {
    let settings = full();
    assert_eq!(settings.validate(), Ok(()));
    let text = serde_json::to_string_pretty(&settings).unwrap();
    let reopened: Settings = serde_json::from_str(&text).unwrap();
    assert_eq!(reopened, settings);
    let wire: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(wire["link_policy"]["mode"], "one-at-a-time");
    assert_eq!(wire["profiles"][0]["actions"][4]["kind"]["type"], "pedal");
    assert_eq!(
        wire["profiles"][0]["actions"][4]["kind"]["binding"]["release_ms"],
        250
    );
    assert_eq!(
        wire["capabilities"]["guitar-1/fw-2.1"]["effect-next"]["state"],
        "confirmed"
    );
    // An empty file is the default, which validates.
    let empty: Settings = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, Settings::default());
    assert_eq!(empty.validate(), Ok(()));
}

#[test]
fn unknown_fields_are_refused_with_the_field_name() {
    let wire = serde_json::to_value(full()).unwrap();
    let mut cases = Vec::new();
    let mut top = wire.clone();
    top["colour"] = true.into();
    cases.push((top, "colour"));
    let mut action = wire.clone();
    action["profiles"][0]["actions"][0]["shortcut"] = 1.into();
    cases.push((action, "shortcut"));
    let mut binding = wire.clone();
    binding["profiles"][0]["actions"][0]["kind"]["binding"]["delay"] = 1.into();
    cases.push((binding, "delay"));
    let mut setup = wire.clone();
    setup["setups"][0]["tempo"] = 1.into();
    cases.push((setup, "tempo"));
    let mut export = wire.clone();
    export["guitar_export"]["bars"] = 1.into();
    cases.push((export, "bars"));
    let mut policy = wire;
    policy["link_policy"]["auto"] = true.into();
    cases.push((policy, "auto"));
    for (value, field) in cases {
        let error = serde_json::from_value::<Settings>(value).unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&format!("unknown field `{field}`")),
            "{field}: {error}"
        );
    }
}

#[test]
fn validation_refuses_bad_index_version_setups_and_profiles() {
    let mut settings = full();
    settings.active_profile = 2;
    assert!(
        settings
            .validate()
            .unwrap_err()
            .message
            .contains("Active profile")
    );
    let mut settings = full();
    settings.version = Settings::VERSION + 1;
    assert!(settings.validate().is_err());
    let mut settings = full();
    settings.setups.push(settings.setups[0].clone());
    assert!(
        settings
            .validate()
            .unwrap_err()
            .message
            .contains("duplicate")
    );
    let mut settings = full();
    settings.setups[0].tone_slot = Some(9);
    assert!(settings.validate().is_err());
    let mut settings = full();
    settings.setups[0].bpm = Some(f32::NAN);
    assert!(settings.validate().is_err());
    let mut settings = full();
    settings.profiles[0].actions[0]
        .binding_mut()
        .unwrap()
        .release_ms = 5;
    let error = settings.validate().unwrap_err();
    assert_eq!(error.action.unwrap().as_str(), "loop-record");
    assert!(SetupId::new("Bad Id").unwrap_err().starts_with("Setup id"));
}

#[test]
fn evidence_marks_and_clears_per_firmware() {
    let mut capabilities = Capabilities::default();
    let key = FirmwareKey::unknown();
    let action = ActionId::new("effect-next").unwrap();
    assert_eq!(capabilities.evidence(&key, &action), Evidence::Untested);
    capabilities.mark(
        key.clone(),
        action.clone(),
        Evidence::NotWorking { on: "today".into() },
    );
    assert!(matches!(
        capabilities.evidence(&key, &action),
        Evidence::NotWorking { .. }
    ));
    capabilities.mark(key.clone(), action.clone(), Evidence::Untested);
    assert_eq!(capabilities, Capabilities::default());
}
