use super::*;
use crate::history::EngagementKind;
use crate::settings::AppSettings;
use crate::storage::{PersistedSession, decode_session};

fn session() -> PersistedSession {
    let mut session = PersistedSession {
        root_idx: 4,
        workspace_json: Some("this window".into()),
        ..Default::default()
    };
    let mut set = session.set.clone();
    session
        .working_sets
        .create(&mut set, "Second", Default::default());
    session.set = set;
    session.retained_sets.save_snapshot(&session.set, "Kept");
    for (at, subject) in [(1, "scale:major"), (2, "chord:minor"), (3, "scale:major")] {
        session.practice_history.record(
            Some(at),
            subject,
            EngagementKind::Rehearsed,
            None,
            Some(9),
        );
    }
    session
}

fn value(session: &PersistedSession) -> Value {
    serde_json::to_value(session).unwrap()
}

fn decode(checkpoint: &str) -> PersistedSession {
    let saved = serde_json::from_str(checkpoint).unwrap();
    partition::local_session(saved).unwrap()
}

#[test]
fn session_and_settings_round_trip_through_records() {
    let session = session();
    let checkpoint = session.clone().into_local_checkpoint().unwrap();
    let first = save(&Records::default(), Slot::Session, &checkpoint).unwrap();
    let settings = AppSettings::default().into_local_checkpoint().unwrap();
    let both = save(&first.records, Slot::Settings, &settings).unwrap();
    let again = save(&both.records, Slot::Session, &checkpoint).unwrap();
    assert_eq!(again.records, both.records);

    let opened = load(&both.records, Slot::Session, Some(first.device))
        .unwrap()
        .unwrap();
    assert_eq!(value(&decode(&opened)), value(&session));
    let opened = load(&both.records, Slot::Settings, Some(both.device))
        .unwrap()
        .unwrap();
    let (left, right): (Value, Value) = (
        serde_json::from_str(&opened).unwrap(),
        serde_json::from_str(&settings).unwrap(),
    );
    assert_eq!(left, right);
}

#[test]
fn another_device_opens_the_practice_with_its_own_view() {
    let session = session();
    let checkpoint = session.clone().into_local_checkpoint().unwrap();
    let saved = save(&Records::default(), Slot::Session, &checkpoint).unwrap();
    let opened = decode(&load(&saved.records, Slot::Session, None).unwrap().unwrap());
    assert_eq!(opened.practice_history.len(), 3);
    assert_eq!(
        opened.working_sets.active_id,
        session.working_sets.active_id
    );
    assert_eq!(opened.workspace_json, None);
    assert_eq!(opened.root_idx, PersistedSession::default().root_idx);
    let records = serde_json::to_string(&saved.records.0).unwrap();
    assert!(!records.contains("this window") && !records.contains("root_idx"));
}

#[test]
fn settings_can_be_saved_before_a_session() {
    let settings = AppSettings::default().into_local_checkpoint().unwrap();
    let saved = save(&Records::default(), Slot::Settings, &settings).unwrap();
    assert_eq!(load(&saved.records, Slot::Session, None).unwrap(), None);
    assert!(
        load(&saved.records, Slot::Settings, None)
            .unwrap()
            .is_some()
    );
}

#[test]
fn a_standalone_checkpoint_is_not_split() {
    let flat = serde_json::to_string(&session()).unwrap();
    decode_session(&flat).unwrap();
    assert!(save(&Records::default(), Slot::Session, &flat).is_err());
}
