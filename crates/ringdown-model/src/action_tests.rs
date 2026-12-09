use super::*;
use crate::{ControllerBinding, ControllerKind};

fn id(text: &str) -> ActionId {
    ActionId::new(text).unwrap()
}

#[test]
fn seed_has_eleven_unique_valid_disabled_pedal_ids() {
    let seed = Profile::seed();
    assert_eq!(seed.actions.len(), 11);
    let ids: Vec<&str> = seed.actions.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "loop-record",
            "loop-record-met",
            "loop-play-stop",
            "looper-set-volume",
            "effect-next",
            "effect-previous",
            "effect-switch",
            "effect-control",
            "effect-set-volume",
            "effect-on-off",
            "loop-record-met-bars",
        ]
    );
    let unique: std::collections::BTreeSet<_> = ids.iter().collect();
    assert_eq!(unique.len(), 11);
    for action in &seed.actions {
        assert_eq!(ActionId::new(action.id.as_str()).as_ref(), Ok(&action.id));
        assert_eq!(action.route(), Route::Pedal);
        assert!(!action.binding().unwrap().enabled);
        let risky = matches!(action.id.as_str(), "loop-record" | "loop-record-met");
        assert_eq!(
            action.risk == Risk::CanEraseOrRecord,
            risky,
            "{}",
            action.id
        );
    }
    assert_eq!(seed.validate(), Ok(()));
    assert_eq!(
        seed.action(&id("effect-next")).unwrap().label,
        "Effect Next"
    );
}

#[test]
fn action_id_shape_and_wire_form() {
    for good in ["a", "effect-next", "0", &"x".repeat(48)] {
        assert!(ActionId::new(good).is_ok(), "{good}");
    }
    for bad in [
        "",
        "Effect",
        "effect_next",
        "effect next",
        "é",
        &"x".repeat(49),
    ] {
        assert!(ActionId::new(bad).unwrap_err().contains("must be"), "{bad}");
    }
    assert_eq!(
        serde_json::to_string(&id("effect-next")).unwrap(),
        "\"effect-next\""
    );
    let error = serde_json::from_str::<ActionId>("\"Bad Id\"").unwrap_err();
    assert!(error.to_string().contains("Bad Id"));
}

#[test]
fn app_link_actions_are_nine_slots_and_the_metronome() {
    let actions = Profile::app_link_actions();
    assert_eq!(actions.len(), 11);
    assert_eq!(actions[0].id.as_str(), "tone-slot-1");
    assert_eq!(actions[0].kind, ActionKind::ToneSlot { slot: 0 });
    assert_eq!(actions[8].kind, ActionKind::ToneSlot { slot: 8 });
    assert_eq!(actions[9].kind, ActionKind::MetronomeStart);
    assert_eq!(actions[10].id.as_str(), "metronome-stop");
    let mut profile = Profile::seed();
    profile.actions.extend(actions);
    assert_eq!(profile.validate(), Ok(()));
    assert!(
        profile
            .actions
            .iter()
            .skip(11)
            .all(|a| a.route() == Route::App)
    );
}

#[test]
fn duplicate_mapping_detection_spans_the_whole_list() {
    let controller = ControllerBinding {
        channel: 3,
        kind: ControllerKind::ControlChange,
        number: 20,
    };
    let key = Shortcut {
        key: "k".into(),
        shift: false,
        alt: false,
    };
    // N actions with distinct mappings: no conflict.
    let mut actions: Vec<ActionDef> = (0..40)
        .map(|n| {
            let mut action = ActionDef::pedal(&format!("a-{n}"), "A");
            action.mapping.controller = Some(ControllerBinding {
                number: n,
                ..controller
            });
            action
        })
        .collect();
    assert_eq!(duplicate_mapping(&actions), None);
    assert_eq!(validate_actions(&actions), Ok(()));
    // First and last share a controller.
    actions[39].mapping.controller = actions[0].mapping.controller;
    assert_eq!(
        duplicate_mapping(&actions),
        Some(MappingConflict {
            first: id("a-0"),
            second: id("a-39"),
            input: "controller",
        })
    );
    let error = validate_actions(&actions).unwrap_err();
    assert_eq!(error.action, Some(id("a-39")));
    assert!(error.to_string().contains("a-0 and a-39"));
    actions[39].mapping.controller = None;
    // Two in the middle share a key; host-targeted mappings count too.
    actions[17].mapping.keyboard = Some(key.clone());
    actions[23].mapping.keyboard = Some(key.clone());
    actions[23].mapping_target = MappingTarget::Host;
    let conflict = duplicate_mapping(&actions).unwrap();
    assert_eq!(
        (conflict.first.as_str(), conflict.input),
        ("a-17", "keyboard")
    );
    assert!(keyboard_action(&actions, &key).is_err());
    actions[17].mapping.keyboard = None;
    assert_eq!(duplicate_mapping(&actions), None);
    // A host-targeted key is not a Ringdown dispatch.
    assert!(keyboard_action(&actions, &key).unwrap().is_none());
}

#[test]
fn validation_names_duplicate_ids_labels_ranges_and_slots() {
    let mut actions = Profile::seed().actions;
    actions[3].id = id("loop-record");
    assert_eq!(
        validate_actions(&actions).unwrap_err().message,
        "Duplicate action id"
    );
    let mut actions = Profile::seed().actions;
    actions[0].label = String::new();
    assert!(
        validate_actions(&actions)
            .unwrap_err()
            .message
            .contains("Label")
    );
    actions[0].label = "x".repeat(41);
    assert!(validate_actions(&actions).is_err());
    actions[0].label = "é".repeat(40);
    assert_eq!(validate_actions(&actions), Ok(()));
    actions[1].binding_mut().unwrap().channel = 0;
    let error = validate_actions(&actions).unwrap_err();
    assert_eq!(error.action, Some(id("loop-record-met")));
    let mut slots = Profile::app_link_actions();
    slots[0].kind = ActionKind::ToneSlot { slot: 9 };
    assert!(
        validate_actions(&slots)
            .unwrap_err()
            .message
            .contains("0–8")
    );
}

#[test]
fn report_summary_keeps_the_label_text() {
    let action = ActionDef::pedal("effect-next", "Effect Next");
    let report = Report::refused(3, &action, "Binding is disabled");
    assert_eq!(
        report.summary(),
        "Effect Next #3: Refused · 0 message(s) accepted by OS · Binding is disabled"
    );
    let wire = serde_json::to_value(&report).unwrap();
    assert_eq!(wire["action"], "effect-next");
    assert_eq!(wire["outcome"], "refused");
}

#[test]
fn a_saved_app_action_may_share_an_input_only_across_hosts() {
    let key = Shortcut {
        key: "1".into(),
        shift: false,
        alt: false,
    };
    let mut actions = Profile::seed().actions;
    actions.extend(Profile::app_link_actions());
    let slot = actions
        .iter()
        .position(|a| a.route() == Route::App)
        .unwrap();
    actions[4].mapping.keyboard = Some(key.clone());
    actions[slot].mapping.keyboard = Some(key.clone());
    // A host without the link cannot see the app action, so the saved list
    // allows the clash; the linked host's whole list still finds it.
    assert_eq!(validate_actions(&actions), Ok(()));
    assert!(duplicate_mapping(&actions).is_some());
    let live = live_actions(&actions, false);
    assert_eq!(live.len(), 11);
    assert_eq!(duplicate_mapping(&live), None);
    let found = keyboard_action(&live, &key).unwrap().unwrap();
    assert_eq!(found.id, actions[4].id);
    assert_eq!(live_actions(&actions, true), actions);
    // Two app actions on one key clash in every host.
    actions[slot + 1].mapping.keyboard = Some(key);
    assert!(validate_actions(&actions).is_err());
}
