use super::*;
use crate::guitar_links::SetupRef;

use crate::StageState;
use crate::storage::{PersistedSession, SessionStore, decode_session};
use serde_json::{json, to_value};

const CARD: CardId = CardId(7);

fn session_with_three_owners() -> (PersistedSession, [SessionSet; 3]) {
    let mut session = PersistedSession::default();
    session
        .set
        .push(StageState::new().card_from_lens().unwrap());
    session.set.cards[0].id = CARD;
    let inactive = WorkingSetId(7);
    session.working_sets.active_id = inactive;
    session
        .retained_sets
        .save_snapshot(&session.set, "Retained");
    let retained = SavedSetId(7);
    session.retained_sets.entries[0].id = retained;
    let copy = session.set.clone();
    let active = session
        .working_sets
        .create(&mut session.set, "Active", copy);
    let owners = [
        SessionSet::Working(active),
        SessionSet::Working(inactive),
        SessionSet::Retained(retained),
    ];
    (session, owners)
}

fn add_legacy_values(authored: &mut Value) {
    for (path, preset) in [
        ("/set/cards/0", "active"),
        ("/working_sets/inactive/0/set/cards/0", "inactive"),
        ("/retained_sets/entries/0/set/cards/0", "retained"),
    ] {
        authored.pointer_mut(path).unwrap()["guitar_setup"] = json!(preset);
    }
}

fn named(setup: &str) -> SetupRef {
    SetupMatches::default().reference(setup, setup)
}

fn assert_three_links(session: &PersistedSession, owners: [SessionSet; 3]) {
    for (owner, setup) in owners.into_iter().zip(["active", "inactive", "retained"]) {
        let set = owner.get(session).unwrap();
        assert_eq!(set.cards[0].id, CARD, "never renumber a stored occurrence");
        assert_eq!(session.guitar_links.get(owner, CARD), Some(&named(setup)));
        let set_wire = to_value(set).unwrap().to_string();
        assert!(!set_wire.contains("guitar_setup"));
        assert!(!set_wire.contains("guitar_links"));
    }
}

#[test]
fn flat_legacy_session_imports_links_from_three_banks_without_changing_ids() {
    let (session, owners) = session_with_three_owners();
    let mut value = to_value(&session).unwrap();
    assert!(value.get("guitar_links").is_none());
    add_legacy_values(&mut value);
    let loaded = decode_session(&value.to_string()).unwrap().session;
    assert_three_links(&loaded, owners);
    let saved = to_value(&loaded).unwrap();
    assert!(saved.get("guitar_links").is_some());
    assert!(!saved.to_string().contains("guitar_setup"));
    assert_three_links(&decode_session(&saved.to_string()).unwrap().session, owners);
}

#[test]
fn a_legacy_sealed_checkpoint_imports_before_its_cards_are_decoded_or_unfolded() {
    let (session, owners) = session_with_three_owners();
    let mut checkpoint: Value =
        serde_json::from_str(&session.into_local_checkpoint().unwrap()).unwrap();
    assert!(checkpoint["authored"].get("guitar_links").is_none());
    add_legacy_values(&mut checkpoint["authored"]);
    let encoded = checkpoint.to_string();

    let loaded = decode_session(&encoded).unwrap().session;
    assert_three_links(&loaded, owners);
    let store = SessionStore::new(muniment::MemoryBackend::default());
    store.try_save(&encoded).unwrap();
    let reopened = decode_session(&store.try_load().unwrap().unwrap())
        .unwrap()
        .session;
    assert_three_links(&reopened, owners);

    let saved: Value = serde_json::from_str(&reopened.into_local_checkpoint().unwrap()).unwrap();
    assert!(saved["authored"].get("guitar_links").is_some());
    assert!(saved["device"].get("guitar_links").is_none());
    assert!(!saved.to_string().contains("guitar_setup"));
}

#[test]
fn an_existing_owner_link_wins_and_invalid_or_unassigned_fields_are_removed() {
    let mut links = GuitarLinks::default();
    let owner = SessionSet::Working(WorkingSets::legacy().active_id);
    links.set(owner, CARD, Some(named("new")));
    let mut legacy = json!({
        "set":{"cards":[
            {"id": 7, "guitar_setup": "old"},
            {"id": 8, "guitar_setup": 42},
            {"id": 0, "guitar_setup": "unassigned"},
            {"guitar_setup": "missing card identifier"}
        ]},
        "guitar_links": links,
    });
    import(&mut legacy).unwrap();
    assert!(!legacy.to_string().contains("guitar_setup"));
    let actual: GuitarLinks = serde_json::from_value(legacy["guitar_links"].take()).unwrap();
    assert_eq!(
        actual, links,
        "without an owner in old JSON use its legacy working owner"
    );
}

#[test]
fn checkpoint_save_keeps_only_card_links_in_their_own_loaded_bank() {
    let (mut session, owners) = session_with_three_owners();
    for (owner, setup) in owners.into_iter().zip(["active", "inactive", "retained"]) {
        session.guitar_links.set(owner, CARD, Some(named(setup)));
    }
    let absent_owner = SessionSet::Retained(SavedSetId::fresh());
    let absent_card = CardId::fresh();
    session
        .guitar_links
        .set(absent_owner, CARD, Some(named("unknown owner")));
    session
        .guitar_links
        .set(owners[0], absent_card, Some(named("removed Card")));

    let reopened = decode_session(&session.into_local_checkpoint().unwrap())
        .unwrap()
        .session;
    assert_three_links(&reopened, owners);
    assert_eq!(reopened.guitar_links.get(absent_owner, CARD), None);
    assert_eq!(reopened.guitar_links.get(owners[0], absent_card), None);
}
