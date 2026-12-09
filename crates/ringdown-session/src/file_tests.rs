//! The shared settings file: two hosts saving, unique temp names, a file
//! from a newer Ringdown, and app actions seeded once.
use super::*;
use crate::testing::ScriptedAppLink;
use midi_runtime::testing::Bench;
use ringdown_model::{Profile, WrittenFile};

fn id(text: &str) -> ActionId {
    ActionId::new(text).unwrap()
}
fn map(session: &Session, action: &str, key: &str) {
    session.send(Command::SetKeyboard {
        action: id(action),
        key: Some(Shortcut {
            key: key.into(),
            shift: false,
            alt: false,
        }),
    });
}
fn on_disk(path: &std::path::Path) -> Settings {
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}
fn key_of(settings: &Settings, action: &str) -> Option<String> {
    settings
        .active()
        .unwrap()
        .action(&id(action))
        .and_then(|a| a.mapping.keyboard.as_ref().map(|k| k.key.clone()))
}

#[test]
fn two_hosts_saving_one_file_keep_each_others_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let bench = Bench::new();
    let app = Session::open(bench.handle.clone(), path.clone());
    let woodshed = Session::open(bench.handle.clone(), path.clone());
    map(&app, "effect-next", "n");
    map(&woodshed, "effect-previous", "p");
    let file = on_disk(&path);
    assert_eq!(key_of(&file, "effect-next").as_deref(), Some("n"));
    assert_eq!(key_of(&file, "effect-previous").as_deref(), Some("p"));
    // The second saver adopts the first one's edit.
    let shown = woodshed.snapshot();
    let next = shown.actions.iter().find(|a| a.id == id("effect-next"));
    assert_eq!(next.unwrap().mapping.keyboard.as_ref().unwrap().key, "n");

    // A pattern the app wrote stays unlocked when Woodshed saves later.
    let mut written = on_disk(&path);
    written.written_files.push(WrittenFile {
        name: "02-backbeat.mid".into(),
        sha256: "ab".repeat(32),
    });
    std::fs::write(&path, serde_json::to_vec(&written).unwrap()).unwrap();
    woodshed.send(Command::RenameAction {
        action: id("effect-on-off"),
        label: "Fx".into(),
    });
    let file = on_disk(&path);
    assert_eq!(file.written_files.len(), 1);
    assert_eq!(key_of(&file, "effect-next").as_deref(), Some("n"));
    assert!(woodshed.snapshot().settings_problem.is_none());
}

#[test]
fn temp_names_are_unique_and_beside_the_file() {
    let path = std::path::Path::new("/config/ringdown/settings.json");
    let first = crate::file::temp_path(path);
    let second = crate::file::temp_path(path);
    assert_ne!(first, second);
    assert_eq!(first.parent(), path.parent());
    let name = first.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.contains(&std::process::id().to_string()), "{name}");
    // Simultaneous writers each finish their own write.
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("settings.json");
    std::thread::scope(|scope| {
        for n in 0..8 {
            let target = &target;
            scope.spawn(move || {
                for _ in 0..20 {
                    crate::file::write_atomic(target, &n).unwrap();
                }
            });
        }
    });
    let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
    assert_eq!(left.len(), 1, "no temp file left behind");
}

#[test]
fn a_newer_file_is_read_as_far_as_it_parses_and_never_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut settings = Settings::default();
    let next = settings.profiles[0].action_mut(&id("effect-next")).unwrap();
    next.mapping.keyboard = Some(Shortcut {
        key: "n".into(),
        shift: false,
        alt: false,
    });
    let mut wire = serde_json::to_value(&settings).unwrap();
    wire["version"] = 99.into();
    wire["colour"] = "teal".into();
    wire["profiles"][0]["actions"][0]["tempo_sync"] = true.into();
    let first = wire["profiles"][0]["actions"][0]["id"].clone();
    let bytes = serde_json::to_vec_pretty(&wire).unwrap();
    std::fs::write(&path, &bytes).unwrap();
    let bench = Bench::new();
    let session = Session::open(bench.handle.clone(), path.clone());
    let snapshot = session.snapshot();
    let problem = snapshot.settings_problem.unwrap();
    assert!(problem.contains("version 99"), "{problem}");
    // The mapping the newer build saved is there; the action this build
    // cannot read is left out.
    let next = snapshot.actions.iter().find(|a| a.id == id("effect-next"));
    assert_eq!(next.unwrap().mapping.keyboard.as_ref().unwrap().key, "n");
    assert!(!snapshot.actions.iter().any(|a| a.id.as_str() == first));
    session.send(Command::RenameAction {
        action: id("effect-next"),
        label: "Next".into(),
    });
    assert!(!session.import_legacy("Ana", Profile::seed()));
    assert_eq!(std::fs::read(&path).unwrap(), bytes, "never overwritten");
    // A file that turns newer under a running session stops its saves too.
    let other = dir.path().join("other.json");
    let session = Session::open(bench.handle.clone(), other.clone());
    map(&session, "effect-next", "n");
    std::fs::write(&other, &bytes).unwrap();
    map(&session, "effect-next", "m");
    assert_eq!(std::fs::read(&other).unwrap(), bytes);
    assert!(
        session
            .snapshot()
            .settings_problem
            .unwrap()
            .contains("newer")
    );
}

#[test]
fn removed_app_actions_stay_removed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let bench = Bench::new();
    let session = Session::open(bench.handle.clone(), path.clone());
    map(&session, "effect-next", "n");
    session.set_app_link(Box::new(ScriptedAppLink::default()));
    let has = |s: &Session, action: &str| s.snapshot().actions.iter().any(|a| a.id == id(action));
    assert!(has(&session, "tone-slot-1"));
    session.send(Command::RemoveAction(id("tone-slot-1")));
    assert!(!has(&session, "tone-slot-1"));
    let reopened = Session::open(bench.handle.clone(), path.clone());
    reopened.set_app_link(Box::new(ScriptedAppLink::default()));
    assert!(!has(&reopened, "tone-slot-1"), "not re-added");
    assert!(has(&reopened, "tone-slot-2"));
    // A profile added later carries the app actions like the others.
    reopened.send(Command::AddProfile { name: "Gig".into() });
    assert!(has(&reopened, "tone-slot-1"));
}

#[test]
fn a_version_one_file_with_app_actions_counts_as_seeded() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    let mut settings = Settings::default();
    settings.profiles[0]
        .actions
        .extend(Profile::app_link_actions().into_iter().skip(1));
    let mut wire = serde_json::to_value(&settings).unwrap();
    wire["version"] = 1.into();
    wire.as_object_mut().unwrap().remove("app_actions_seeded");
    std::fs::write(&path, serde_json::to_vec(&wire).unwrap()).unwrap();
    let bench = Bench::new();
    let session = Session::open(bench.handle.clone(), path);
    assert!(session.snapshot().settings_problem.is_none());
    session.set_app_link(Box::new(ScriptedAppLink::default()));
    let snapshot = session.snapshot();
    assert!(!snapshot.actions.iter().any(|a| a.id == id("tone-slot-1")));
}
