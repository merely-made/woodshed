use super::*;
use midi_runtime::testing::{Bench, MidiEvent};
use ringdown_model::{
    Binding, ControllerBinding, ControllerKind, LearnKind, MessageKind, Outcome, Press, Profile,
    Route,
};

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
fn enabled(number: u8) -> Binding {
    Binding {
        enabled: true,
        number,
        release: Some(0),
        ..Default::default()
    }
}
/// A session on a recording bench with `effect-next` bound to CC 67 and
/// mapped to the `n` key.
fn session() -> (Session, Bench, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let bench = Bench::new();
    let session = Session::open(bench.handle.clone(), dir.path().join("settings.json"));
    session.send(Command::SetBinding {
        action: id("effect-next"),
        binding: enabled(67),
    });
    session.send(Command::SetKeyboard {
        action: id("effect-next"),
        key: Some(key("n")),
    });
    (session, bench, dir)
}

#[test]
fn pads_always_work_and_keys_need_arming() {
    let (session, mut bench, _dir) = session();
    assert!(!session.snapshot().armed);
    // A key while disarmed passes through to the host and sends nothing.
    assert!(!session.key(&key("n"), KeyEdge::Tap));
    session.send(Command::Trigger {
        action: id("effect-next"),
        source: Source::Script,
    });
    assert_eq!(
        session.snapshot().last_report.unwrap().outcome,
        Outcome::Refused
    );
    assert!(bench.drain().is_empty());
    session.send(Command::Trigger {
        action: id("effect-next"),
        source: Source::Pad,
    });
    assert_eq!(bench.drain(), [vec![0xb0, 67, 127], vec![0xb0, 67, 0]]);
    session.send(Command::Arm(true));
    assert!(session.snapshot().armed);
    assert!(session.key(&key("n"), KeyEdge::Tap));
    assert_eq!(bench.drain(), [vec![0xb0, 67, 127], vec![0xb0, 67, 0]]);
    // Autorepeat is consumed and sends nothing.
    for _ in 0..16 {
        assert!(session.key(&key("n"), KeyEdge::Repeat));
    }
    assert!(bench.drain().is_empty());
    // An unmapped key is not the session's.
    assert!(!session.key(&key("q"), KeyEdge::Tap));
}

#[test]
fn any_edit_disarms_and_learning_sends_nothing() {
    let (session, mut bench, _dir) = session();
    session.send(Command::Arm(true));
    session.send(Command::RenameAction {
        action: id("effect-next"),
        label: "Next tone".into(),
    });
    assert!(!session.snapshot().armed);
    session.send(Command::Arm(true));
    session.send(Command::Learn {
        action: id("effect-previous"),
        kind: LearnKind::Key,
    });
    assert!(!session.snapshot().armed);
    // The mapped key of another action is refused while learning, and the
    // learned key is captured without sending anything.
    assert!(session.key(&key("n"), KeyEdge::Tap));
    assert!(session.snapshot().learning.is_some());
    assert!(session.key(&key("p"), KeyEdge::Tap));
    let snapshot = session.snapshot();
    assert!(snapshot.learning.is_none());
    let previous = snapshot
        .actions
        .iter()
        .find(|a| a.id == id("effect-previous"))
        .unwrap();
    assert_eq!(previous.mapping.keyboard, Some(key("p")));
    // Controller and binding learning from a live input send nothing.
    bench.open_input();
    // Opening the input is a lifetime change the next frame observes.
    session.poll();
    session.send(Command::Learn {
        action: id("effect-previous"),
        kind: LearnKind::Binding,
    });
    bench.controller(MidiEvent::NoteOn {
        channel: 2,
        note: 36,
        velocity: 100,
    });
    session.poll();
    let snapshot = session.snapshot();
    let binding = snapshot
        .actions
        .iter()
        .find(|a| a.id == id("effect-previous"))
        .unwrap()
        .binding()
        .unwrap()
        .clone();
    assert_eq!(
        (binding.kind, binding.channel, binding.number, binding.value),
        (MessageKind::NoteOn, 3, 36, 100)
    );
    assert!(!binding.enabled, "learning does not enable a binding");
    session.send(Command::Learn {
        action: id("effect-previous"),
        kind: LearnKind::Controller,
    });
    bench.controller(MidiEvent::ControlChange {
        channel: 0,
        controller: 20,
        value: 127,
    });
    session.poll();
    assert!(session.snapshot().actions.iter().any(|a| {
        a.mapping.controller
            == Some(ControllerBinding {
                channel: 1,
                kind: ControllerKind::ControlChange,
                number: 20,
            })
    }));
    assert!(!session.snapshot().armed);
    assert!(bench.drain().is_empty());
}

#[test]
fn momentary_key_down_and_up_send_two_admissions() {
    let (session, mut bench, _dir) = session();
    session.send(Command::SetPress {
        action: id("effect-next"),
        press: Press::Momentary,
    });
    session.send(Command::Arm(true));
    assert!(session.key(&key("n"), KeyEdge::Down));
    assert_eq!(bench.drain(), [vec![0xb0, 67, 127]]);
    assert!(session.key(&key("n"), KeyEdge::Repeat));
    assert!(bench.drain().is_empty());
    assert!(session.key(&key("n"), KeyEdge::Up));
    assert_eq!(bench.drain(), [vec![0xb0, 67, 0]]);
    // A second key-up has nothing held.
    assert!(session.key(&key("n"), KeyEdge::Up));
    assert!(bench.drain().is_empty());
}

#[test]
fn a_held_key_releases_on_key_up_whatever_happened_since() {
    let (session, mut bench, _dir) = session();
    session.send(Command::SetPress {
        action: id("effect-next"),
        press: Press::Momentary,
    });
    let press = |session: &Session, bench: &mut Bench| {
        session.send(Command::Arm(true));
        assert!(session.key(&key("n"), KeyEdge::Down));
        assert_eq!(bench.drain(), [vec![0xb0, 67, 127]]);
    };
    let up = |session: &Session, bench: &mut Bench| {
        assert!(session.key(&key("n"), KeyEdge::Up));
        assert_eq!(bench.drain(), [vec![0xb0, 67, 0]]);
    };
    // An edit disarms between Down and Up.
    press(&session, &mut bench);
    session.send(Command::RenameAction {
        action: id("effect-previous"),
        label: "Back".into(),
    });
    assert!(!session.snapshot().armed);
    up(&session, &mut bench);
    // A host gate suspends inputs.
    press(&session, &mut bench);
    session.suspend_inputs(true);
    up(&session, &mut bench);
    session.suspend_inputs(false);
    // Learning starts.
    press(&session, &mut bench);
    session.send(Command::Learn {
        action: id("effect-previous"),
        kind: LearnKind::Key,
    });
    up(&session, &mut bench);
    session.send(Command::CancelLearn);
    // The action is removed.
    press(&session, &mut bench);
    session.send(Command::RemoveAction(id("effect-next")));
    up(&session, &mut bench);
    assert!(
        !session.key(&key("n"), KeyEdge::Up),
        "nothing held any more"
    );
    assert!(bench.drain().is_empty());
}

#[test]
fn a_key_up_before_the_press_completes_still_releases() {
    let (session, mut bench, _dir) = session();
    session.send(Command::SetPress {
        action: id("effect-next"),
        press: Press::Momentary,
    });
    session.send(Command::Arm(true));
    // Down and Up inside one frame: the press still holds the one slot.
    assert!(session.key(&key("n"), KeyEdge::Down));
    assert!(session.key(&key("n"), KeyEdge::Up));
    assert_eq!(
        session.snapshot().last_report.unwrap().outcome,
        Outcome::Queued
    );
    assert_eq!(bench.drain(), [vec![0xb0, 67, 127], vec![0xb0, 67, 0]]);
    assert!(bench.drain().is_empty());
}

#[test]
fn duplicate_mappings_refuse_arming() {
    let (session, _bench, _dir) = session();
    // The edit itself is refused, so the list stays valid on disk...
    session.send(Command::SetKeyboard {
        action: id("effect-previous"),
        key: Some(key("n")),
    });
    let snapshot = session.snapshot();
    assert!(
        snapshot
            .input_notice
            .unwrap()
            .contains("Duplicate keyboard")
    );
    assert!(
        snapshot
            .actions
            .iter()
            .filter(|a| a.mapping.keyboard.is_some())
            .count()
            == 1
    );
    // ...and a file edited by hand into a duplicate cannot be armed.
    let dir = tempfile::tempdir().unwrap();
    let mut settings = Settings::default();
    for action in &mut settings.profiles[0].actions {
        action.mapping.keyboard = Some(key("n"));
        *action.binding_mut().unwrap() = enabled(1);
    }
    let path = dir.path().join("settings.json");
    std::fs::write(&path, serde_json::to_vec(&settings).unwrap()).unwrap();
    let bench = Bench::new();
    let session = Session::open(bench.handle.clone(), path.clone());
    let problem = session.snapshot().settings_problem.unwrap();
    assert!(problem.contains("refused"), "{problem}");
    session.send(Command::Arm(true));
    // Defaults in memory have no mapping, so arming is refused too, and the
    // refused file is never overwritten.
    assert!(!session.snapshot().armed);
    session.send(Command::RenameAction {
        action: id("effect-next"),
        label: "Changed".into(),
    });
    assert_eq!(
        std::fs::read(&path).unwrap(),
        serde_json::to_vec(&settings).unwrap()
    );
}

#[test]
fn output_loss_disarms_and_cancels_the_held_press() {
    let (session, mut bench, _dir) = session();
    session.send(Command::SetPress {
        action: id("effect-next"),
        press: Press::Momentary,
    });
    session.send(Command::Arm(true));
    assert!(session.key(&key("n"), KeyEdge::Down));
    assert_eq!(bench.drain(), [vec![0xb0, 67, 127]]);
    bench.replace_output();
    session.poll();
    let snapshot = session.snapshot();
    assert!(!snapshot.armed);
    assert!(
        snapshot
            .input_notice
            .unwrap()
            .contains("Output connection changed")
    );
    // The release never reaches the replacement and the press is not repeated.
    assert!(!session.key(&key("n"), KeyEdge::Up));
    session.send(Command::Release {
        action: id("effect-next"),
    });
    assert!(bench.drain().is_empty());
    assert_eq!(
        snapshot.pads[4].unavailable.as_deref(),
        Some("MIDI output is not ready")
    );
}

#[test]
fn settings_are_written_atomically_and_reload() {
    let (session, _bench, dir) = session();
    let path = dir.path().join("settings.json");
    session.send(Command::AddProfile { name: "Gig".into() });
    session.send(Command::AddAction {
        label: "Wah Toggle".into(),
    });
    session.send(Command::AddSetup {
        name: "Song One".into(),
    });
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["settings.json"], "no temp file left behind");
    let reopened = Session::open(Bench::new().handle.clone(), path);
    let snapshot = reopened.snapshot();
    assert_eq!(snapshot.profile_names, ["Default", "Gig"]);
    assert_eq!(snapshot.active_profile, 1);
    assert_eq!(snapshot.pads.last().unwrap().action, id("wah-toggle"));
    assert_eq!(snapshot.setups[0].id.as_str(), "song-one");
    assert!(snapshot.settings_problem.is_none());
}

#[test]
fn legacy_import_adds_each_persona_once_even_with_a_file() {
    const OLD: &str = r#"{
        "inputs": {"effect_next": {"keyboard": {"key": "n", "shift": false, "alt": true}}},
        "effect_next": {"enabled": true, "channel": 16, "kind": "note-on", "number": 127,
            "value": 64, "release": 0},
        "effect_previous": {"enabled": true, "channel": 1, "kind": "program-change",
            "number": 5, "value": 0, "release": null}
    }"#;
    let old: ringdown_model::legacy::Bindings = serde_json::from_str(OLD).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ringdown").join("settings.json");
    let mut bench = Bench::new();
    let session = Session::open(bench.handle.clone(), path.clone());
    assert!(session.import_legacy("Ana", old.profile()));
    assert!(path.exists());
    // Once per persona: a second call changes nothing and says it is done.
    assert!(session.import_legacy("Ana", Profile::seed()));
    // Another persona's bindings join as their own profile, even though a
    // file exists now; the active profile stays.
    let mut other = Profile::seed();
    other.name = "ignored".into();
    assert!(session.import_legacy("Ben", other));
    let reopened = Session::open(bench.handle.clone(), path.clone());
    let snapshot = reopened.snapshot();
    let names: Vec<&str> = snapshot.profile_names.iter().map(String::as_str).collect();
    assert_eq!(names, ["Default", "Ana", "Ben"]);
    assert_eq!(snapshot.active_profile, 1);
    assert_eq!(snapshot.pads.len(), 11);
    // The pad is the old Trigger button: same gate, same bytes.
    reopened.send(Command::Trigger {
        action: id("effect-next"),
        source: Source::Pad,
    });
    assert_eq!(bench.drain(), [vec![0x9f, 127, 64], vec![0x8f, 127, 0]]);
    reopened.send(Command::Trigger {
        action: id("effect-previous"),
        source: Source::Pad,
    });
    assert_eq!(bench.drain(), [vec![0xc0, 5]]);
}

#[test]
fn legacy_import_joins_a_file_the_app_wrote_and_waits_when_it_cannot_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let bench = Bench::new();
    // The app opened first and wrote its seed with a mapping of its own.
    let app = Session::open(bench.handle.clone(), path.clone());
    app.send(Command::SetKeyboard {
        action: id("effect-previous"),
        key: Some(key("p")),
    });
    let woodshed = Session::open(bench.handle.clone(), path.clone());
    let legacy = ringdown_model::legacy::Bindings {
        effect_next: enabled(9),
        ..Default::default()
    };
    assert!(woodshed.import_legacy("Ana", legacy.profile()));
    let snapshot = woodshed.snapshot();
    assert_eq!(snapshot.profile_names, ["Default", "Ana"]);
    assert_eq!(snapshot.active_profile, 0, "an edited profile stays active");
    // A settings file that cannot be written: the host keeps its copy.
    let blocked = dir.path().join("blocked");
    std::fs::write(&blocked, b"a file, not a directory").unwrap();
    let session = Session::open(bench.handle.clone(), blocked.join("settings.json"));
    assert!(!session.import_legacy("Ana", legacy.profile()));
    assert_eq!(
        session.snapshot().profile_names,
        ["Default"],
        "nothing changed"
    );
    assert!(
        !session.import_legacy("Ana", legacy.profile()),
        "tried again"
    );
}

#[test]
fn pad_click_sends_the_bytes_the_old_trigger_button_sent() {
    // The old button admitted `legacy::Bindings::action_def` through
    // `PedalHandle::trigger`; the import yields the same action definition.
    let legacy = ringdown_model::legacy::Bindings {
        effect_next: Binding {
            enabled: true,
            channel: 3,
            kind: MessageKind::NoteOn,
            number: 60,
            value: 90,
            release: Some(0),
            release_ms: 50,
        },
        ..Default::default()
    };
    let profile = legacy.profile();
    let def = profile.action(&id("effect-next")).unwrap().clone();
    let mut old = Bench::new();
    old.handle.trigger(&def);
    let old_bytes = old.drain();
    let dir = tempfile::tempdir().unwrap();
    let mut bench = Bench::new();
    let session = Session::open(bench.handle.clone(), dir.path().join("s.json"));
    assert!(session.import_legacy("Woodshed", profile));
    session.send(Command::Trigger {
        action: id("effect-next"),
        source: Source::Pad,
    });
    assert_eq!(bench.drain(), old_bytes);
    assert_eq!(old_bytes, [vec![0x92, 60, 90], vec![0x82, 60, 0]]);
}

#[test]
fn routes_without_a_link_say_so_and_pedal_requests_go_to_the_host() {
    let (session, _bench, _dir) = session();
    session.send(Command::Connect(Route::App));
    session.send(Command::Reopen(Route::Pedal));
    let snapshot = session.snapshot();
    assert_eq!(
        snapshot.notice.as_deref(),
        Some("No app link in this build")
    );
    assert!(!snapshot.app_link_present);
    assert_eq!(
        session.take_route_requests(),
        [RouteRequest::Reopen(Route::Pedal)]
    );
    assert!(session.take_route_requests().is_empty());
}

#[test]
fn host_targeted_keys_are_reported_not_sent() {
    let (session, mut bench, _dir) = session();
    session.send(Command::SetKeyboard {
        action: id("loop-play-stop"),
        key: Some(key("l")),
    });
    session.send(Command::SetMappingTarget {
        action: id("loop-play-stop"),
        target: ringdown_model::MappingTarget::Host,
    });
    session.send(Command::Arm(true));
    assert!(session.key(&key("l"), KeyEdge::Tap));
    assert_eq!(session.take_host_events(), [id("loop-play-stop")]);
    assert!(bench.drain().is_empty());
}
