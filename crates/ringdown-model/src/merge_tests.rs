use super::*;
use crate::{
    ActionId, Evidence, FirmwareKey, LinkPolicy, Pairing, Setup, SetupId, Shortcut, WrittenFile,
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
fn map(settings: &mut Settings, action: &str, to: &str) {
    settings
        .active_mut()
        .unwrap()
        .action_mut(&id(action))
        .unwrap()
        .mapping
        .keyboard = Some(key(to));
}
fn mapped(settings: &Settings, action: &str) -> Option<String> {
    settings
        .active()
        .unwrap()
        .action(&id(action))
        .unwrap()
        .mapping
        .keyboard
        .as_ref()
        .map(|k| k.key.clone())
}
fn file(name: &str, hash: &str) -> WrittenFile {
    WrittenFile {
        name: name.into(),
        sha256: hash.into(),
    }
}
fn setup(id: &str, name: &str) -> Setup {
    Setup {
        id: SetupId::new(id).unwrap(),
        name: name.into(),
        tone_slot: None,
        bpm: None,
        meter: None,
        pattern: None,
        note: String::new(),
    }
}

#[test]
fn each_host_keeps_its_own_edits_to_different_actions() {
    let base = Settings::default();
    let mut ours = base.clone();
    map(&mut ours, "effect-next", "n");
    let mut fresh = base.clone();
    map(&mut fresh, "effect-previous", "p");
    let merged = Settings::merged(&base, &ours, &fresh);
    assert_eq!(mapped(&merged, "effect-next").as_deref(), Some("n"));
    assert_eq!(mapped(&merged, "effect-previous").as_deref(), Some("p"));
    assert_eq!(merged.validate(), Ok(()));
    // Our change wins over the file's for the same action.
    map(&mut fresh, "effect-next", "m");
    let merged = Settings::merged(&base, &ours, &fresh);
    assert_eq!(mapped(&merged, "effect-next").as_deref(), Some("n"));
}

#[test]
fn removals_additions_and_order() {
    let base = Settings::default();
    let mut ours = base.clone();
    let actions = &mut ours.active_mut().unwrap().actions;
    actions.retain(|a| a.id != id("effect-on-off"));
    actions.swap(0, 1);
    let mut fresh = base.clone();
    fresh
        .active_mut()
        .unwrap()
        .actions
        .extend(Profile::app_link_actions().into_iter().take(1));
    let merged = Settings::merged(&base, &ours, &fresh);
    let ids: Vec<&str> = merged.profiles[0]
        .actions
        .iter()
        .map(|a| a.id.as_str())
        .collect();
    assert!(!ids.contains(&"effect-on-off"), "our removal holds");
    assert_eq!(
        ids[..2],
        [
            ours.profiles[0].actions[0].id.as_str(),
            ours.profiles[0].actions[1].id.as_str()
        ]
    );
    assert_eq!(ids.last(), Some(&"tone-slot-1"), "their addition is kept");
}

#[test]
fn profiles_setups_files_and_evidence_merge_by_key() {
    let mut base = Settings::default();
    base.written_files = vec![file("01-a.mid", "aa"), file("02-b.mid", "bb")];
    base.setups = vec![setup("blues", "Blues")];
    let mut ours = base.clone();
    ours.written_files[1].sha256 = "b2".into();
    ours.written_files.push(file("03-c.mid", "cc"));
    ours.setups[0].name = "Blues in A".into();
    ours.capabilities.mark(
        FirmwareKey::unknown(),
        id("effect-next"),
        Evidence::Confirmed { on: "today".into() },
    );
    ours.pairing = Pairing::Compatibility;
    let mut fresh = base.clone();
    fresh.written_files.push(file("04-d.mid", "dd"));
    fresh.setups.push(setup("funk", "Funk"));
    fresh.capabilities.mark(
        FirmwareKey::unknown(),
        id("effect-previous"),
        Evidence::NotWorking { on: "today".into() },
    );
    fresh.link_policy = LinkPolicy::OneAtATime {
        auto_switch_by_screen: false,
    };
    fresh.profiles.insert(
        0,
        Profile {
            name: "Gig".into(),
            ..Profile::seed()
        },
    );
    fresh.active_profile = 1;
    let merged = Settings::merged(&base, &ours, &fresh);
    let files: Vec<(&str, &str)> = merged
        .written_files
        .iter()
        .map(|f| (f.name.as_str(), f.sha256.as_str()))
        .collect();
    assert_eq!(
        files,
        [
            ("01-a.mid", "aa"),
            ("02-b.mid", "b2"),
            ("04-d.mid", "dd"),
            ("03-c.mid", "cc"),
        ]
    );
    assert_eq!(merged.setups.len(), 2);
    assert_eq!(merged.setups[0].name, "Blues in A");
    let unknown = FirmwareKey::unknown();
    assert!(matches!(
        merged.capabilities.evidence(&unknown, &id("effect-next")),
        Evidence::Confirmed { .. }
    ));
    assert!(matches!(
        merged
            .capabilities
            .evidence(&unknown, &id("effect-previous")),
        Evidence::NotWorking { .. }
    ));
    assert_eq!(merged.pairing, Pairing::Compatibility, "ours changed");
    assert_eq!(merged.link_policy, fresh.link_policy, "theirs changed");
    assert_eq!(merged.profiles.len(), 2);
    assert_eq!(merged.active().unwrap().name, "Default", "by name");
    assert_eq!(merged.validate(), Ok(()));
}
