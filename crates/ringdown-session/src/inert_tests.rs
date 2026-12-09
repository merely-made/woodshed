//! App-link actions in a host without the link (second review, item 7): they
//! stay saved for the host that has the link and are otherwise inert.
use super::*;
use midi_runtime::testing::{Bench, MidiEvent};
use ringdown_model::{Binding, ControllerBinding, ControllerKind, Profile};

fn id(text: &str) -> ActionId {
    ActionId::new(text).unwrap()
}
fn key(text: &str) -> Shortcut {
    Shortcut {
        key: text.into(),
        shift: false,
        alt: false,
    }
}
const CC20: ControllerBinding = ControllerBinding {
    channel: 1,
    kind: ControllerKind::ControlChange,
    number: 20,
};

/// The file a linked build saved: `tone-slot-1` on key 1 and CC 20,
/// `tone-slot-2` on key 2.
fn linked_file(dir: &tempfile::TempDir) -> PathBuf {
    let mut settings = Settings {
        app_actions_seeded: true,
        ..Settings::default()
    };
    let actions = &mut settings.profiles[0].actions;
    actions.extend(Profile::app_link_actions());
    for action in actions.iter_mut() {
        match action.id.as_str() {
            "tone-slot-1" => {
                action.mapping.keyboard = Some(key("1"));
                action.mapping.controller = Some(CC20);
            },
            "tone-slot-2" => action.mapping.keyboard = Some(key("2")),
            _ => {},
        }
    }
    let path = dir.path().join("settings.json");
    std::fs::write(&path, serde_json::to_vec(&settings).unwrap()).unwrap();
    path
}

fn stored(path: &std::path::Path, action: &str) -> ActionDef {
    let settings: Settings = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    settings.profiles[0].action(&id(action)).unwrap().clone()
}

#[test]
fn saved_app_actions_are_inert_without_a_link_and_stay_in_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = linked_file(&dir);
    let before = stored(&path, "tone-slot-1");
    let mut bench = Bench::new();
    let session = Session::open(bench.handle.clone(), path.clone());
    assert_eq!(session.snapshot().settings_problem, None);
    // Mapping a pedal action onto the hidden action's key and controller is
    // not a duplicate here.
    session.send(Command::SetBinding {
        action: id("effect-next"),
        binding: Binding {
            enabled: true,
            number: 67,
            release: Some(0),
            ..Default::default()
        },
    });
    for command in [
        Command::SetKeyboard {
            action: id("effect-next"),
            key: Some(key("1")),
        },
        Command::SetController {
            action: id("effect-next"),
            controller: Some(CC20),
        },
    ] {
        session.send(command);
        let notice = session.snapshot().input_notice.unwrap_or_default();
        assert!(!notice.contains("Duplicate"), "{notice}");
    }
    bench.open_input();
    session.poll();
    session.send(Command::Arm(true));
    assert!(
        session.snapshot().armed,
        "{:?}",
        session.snapshot().input_notice
    );
    // The shared key and controller fire the pedal action.
    assert!(session.key(&key("1"), KeyEdge::Tap));
    assert_eq!(bench.drain(), [vec![0xb0, 67, 127], vec![0xb0, 67, 0]]);
    // A learned controller is released once before its first trigger.
    for value in [0, 127, 0] {
        bench.controller(MidiEvent::ControlChange {
            channel: 0,
            controller: 20,
            value,
        });
    }
    session.poll();
    assert_eq!(bench.drain(), [vec![0xb0, 67, 127], vec![0xb0, 67, 0]]);
    let snapshot = session.snapshot();
    assert!(snapshot.armed);
    // A key only an app action holds is not this host's: it passes through
    // and nothing is refused in its name.
    assert!(!session.key(&key("2"), KeyEdge::Tap));
    let report = session.snapshot().last_report.unwrap();
    assert_eq!(report.action, id("effect-next"));
    assert!(bench.drain().is_empty());
    // The app actions stay saved, untouched, for the linked host...
    assert_eq!(stored(&path, "tone-slot-1"), before);
    assert_eq!(
        stored(&path, "tone-slot-2").mapping.keyboard,
        Some(key("2"))
    );
    assert_eq!(
        stored(&path, "effect-next").mapping.keyboard,
        Some(key("1"))
    );
    // ...which sees both and refuses arming over the shared key.
    drop(session);
    let bench = Bench::new();
    let linked = Session::open(bench.handle.clone(), path.clone());
    linked.set_app_link(Box::new(crate::link_tests::Fake::default()));
    assert_eq!(linked.snapshot().settings_problem, None);
    linked.send(Command::Arm(true));
    let snapshot = linked.snapshot();
    assert!(!snapshot.armed);
    assert!(snapshot.input_notice.unwrap().contains("Duplicate"));
}
