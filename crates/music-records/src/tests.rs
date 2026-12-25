use super::*;
use kernel::graph::Graph;
use mere_records::changes::judged_over;
use serde_json::{Value, json};
use std::slice;
use woodshedding::identity::{SavedSetId, WorkingSetId};
use woodshedding::rehearsal::Set;

fn id(id: WorkingSetId) -> Value {
    serde_json::to_value(id).unwrap()
}

fn practice() -> Practice {
    let (active, other) = (WorkingSetId::fresh(), WorkingSetId::fresh());
    let set = serde_json::to_value(Set::default()).unwrap();
    let session = json!({
        "set": set,
        "working_sets": {
            "active_id": id(active),
            "active_name": "Changes",
            "active_position": 1,
            "inactive": [{ "id": id(other), "name": "Warm up", "set": set }],
        },
        "retained_sets": { "entries": [{
            "id": serde_json::to_value(SavedSetId::fresh()).unwrap(),
            "name": "Kept",
            "set": set,
        }] },
        "practice_history": {
            "events": [
                { "at_ms": 1, "subject_id": "a", "kind": "Rehearsed" },
                { "at_ms": 1, "subject_id": "a", "kind": "Rehearsed" },
                { "at_ms": 2, "subject_id": "b", "kind": "Looped" },
            ],
            "passages": [],
        },
        "musical_context": { "entries": [], "next_id": 1 },
    });
    let Value::Object(session) = session else {
        unreachable!()
    };
    let mut settings = serde_json::Map::new();
    settings.insert("tuning".into(), json!({ "name": "Standard" }));
    Practice { session, settings }
}

fn records(practice: &Practice, held: &Records) -> Records {
    split(practice.clone(), held).unwrap()
}

#[test]
fn a_practice_round_trips_through_a_graph() {
    let practice = practice();
    let wanted = records(&practice, &Records::default());
    let mut graph = Graph::new();
    write(&mut graph, &wanted).unwrap();
    validate(&graph).unwrap();
    let held = read(&graph).unwrap();
    assert_eq!(held, wanted);
    assert_eq!(join(&held).unwrap().unwrap(), practice);
    assert_eq!(join(&Records::default()).unwrap(), None);
}

#[test]
fn a_changed_set_replaces_one_record_and_a_removed_one_goes() {
    let mut practice = practice();
    let before = records(&practice, &Records::default());
    let mut graph = Graph::new();
    write(&mut graph, &before).unwrap();
    practice.session["working_sets"]["active_name"] = "New changes".into();
    let renamed = records(&practice, &before);
    let changed: Vec<_> = renamed
        .0
        .iter()
        .filter(|(k, v)| before.0.get(*k) != Some(*v))
        .collect();
    assert_eq!(changed.len(), 1);
    write(&mut graph, &renamed).unwrap();
    practice.session["retained_sets"]["entries"] = json!([]);
    let removed = records(&practice, &renamed);
    assert_eq!(removed.0.len(), renamed.0.len() - 1);
    write(&mut graph, &removed).unwrap();
    assert_eq!(join(&read(&graph).unwrap()).unwrap().unwrap(), practice);
}

#[test]
fn separate_edits_merge_and_edits_to_one_record_conflict() {
    let base = practice();
    let was = records(&base, &Records::default());
    let (mut ours, mut theirs) = (base.clone(), base.clone());
    ours.session["working_sets"]["active_name"] = "Ours".into();
    let event =
        |at: u64, subject: &str| json!({ "at_ms": at, "subject_id": subject, "kind": "Looped" });
    let add = |practice: &mut Practice, event: Value| {
        let events = practice.session["practice_history"]["events"].as_array_mut();
        events.unwrap().push(event);
    };
    add(&mut ours, event(5, "ours"));
    theirs.settings["tuning"] = json!({ "name": "Drop D" });
    add(&mut theirs, event(4, "theirs"));
    let merged = Practising
        .merge(
            slice::from_ref(&was),
            &records(&ours, &was),
            &records(&theirs, &was),
        )
        .unwrap();
    let joined = join(&merged).unwrap().unwrap();
    assert_eq!(joined.session["working_sets"]["active_name"], "Ours");
    assert_eq!(joined.settings["tuning"]["name"], "Drop D");
    let events = joined.session["practice_history"]["events"]
        .as_array()
        .unwrap();
    let subjects: Vec<_> = events
        .iter()
        .map(|e| e["subject_id"].as_str().unwrap())
        .collect();
    assert_eq!(subjects, ["a", "a", "b", "theirs", "ours"]);
    assert_eq!(
        records(&joined, &merged),
        merged,
        "saving again changes nothing"
    );

    theirs.session["working_sets"]["active_name"] = "Theirs".into();
    let conflict = Practising
        .merge(
            slice::from_ref(&was),
            &records(&ours, &was),
            &records(&theirs, &was),
        )
        .unwrap_err();
    assert!(matches!(&conflict, Conflict::Records(keys)
        if keys.len() == 1 && keys.iter().all(|key| key.starts_with("working-set/"))));
}

#[test]
fn a_merge_that_loses_the_active_set_is_a_conflict() {
    let base = practice();
    let was = records(&base, &Records::default());
    let mut without = was.clone();
    let active = &was.0[practice::ACTIVE]["working_set"];
    let other = was
        .of("working-set")
        .map(|(id, _)| id.to_owned())
        .find(|id| Some(id.as_str()) != active.as_str())
        .unwrap();
    without.0.remove(&format!("working-set/{other}"));
    let mut switched = was.clone();
    let chosen = json!({ "working_set": other });
    switched.0.insert(practice::ACTIVE.into(), chosen);
    assert!(matches!(
        Practising.merge(slice::from_ref(&was), &without, &switched),
        Err(Conflict::Together(_))
    ));
}

#[test]
fn unknown_or_altered_records_are_refused() {
    let wanted = records(&practice(), &Records::default());
    let mut unknown = wanted.clone();
    unknown.0.insert("elsewhere/x".into(), json!({}));
    let mut mislabelled = wanted.clone();
    let key = wanted
        .0
        .keys()
        .find(|key| key.starts_with("saved-set/"))
        .unwrap();
    mislabelled.0.get_mut(key).unwrap()["entry"]["id"] = "another".into();
    let mut headless = wanted.clone();
    headless.0.remove(practice::ACTIVE);
    for refused in [unknown, mislabelled, headless] {
        assert!(write(&mut Graph::new(), &refused).is_err());
    }
}

#[test]
fn practices_started_apart_join_until_they_name_one_record_differently() {
    let (left, right) = (practice(), practice());
    let ours = records(&left, &Records::default());
    let theirs = records(&right, &Records::default());
    let Err(Conflict::Records(keys)) = Practising.merge(&[], &ours, &theirs) else {
        panic!("each device chose its own active set");
    };
    assert!(keys.contains(practice::ACTIVE));
    assert!(!keys.iter().any(|key| key.starts_with("working-set/")));

    let chosen = Practising.prefer(&[], &ours, &theirs);
    assert_eq!(chosen.0[practice::ACTIVE], ours.0[practice::ACTIVE]);
    assert_eq!(chosen.of("working-set").count(), 4);
    let other = Practising.prefer(&[], &theirs, &ours);
    assert_eq!(other.0[practice::ACTIVE], theirs.0[practice::ACTIVE]);
    assert_eq!(other.of("working-set").count(), 4);
}

#[test]
fn versions_that_disagree_do_not_settle_an_edit() {
    let base = practice();
    let was = records(&base, &Records::default());
    let named = |name: &str| {
        let mut practice = base.clone();
        practice.session["working_sets"]["active_name"] = name.into();
        records(&practice, &was)
    };
    let (ours, theirs) = (named("Ours"), named("Theirs"));
    assert_eq!(
        Practising.merge(&[was.clone()], &was, &theirs).unwrap(),
        theirs
    );
    let shared = [was.clone(), ours.clone()];
    assert!(matches!(
        Practising.merge(&shared, &ours, &theirs),
        Err(Conflict::Records(_))
    ));
    assert_eq!(Practising.merge(&shared, &theirs, &theirs).unwrap(), theirs);
    assert_eq!(Practising.prefer(&shared, &ours, &theirs), ours);
}

#[test]
fn a_save_is_judged_by_what_it_changes() {
    let (mut one, two) = (practice(), practice());
    let held = records(&one, &Records::default());
    one.session["working_sets"]["active_name"] = "Renamed".into();
    one.session["practice_history"]["events"] = json!([
        { "at_ms": 9, "subject_id": "c", "kind": "Rehearsed" },
    ]);
    let strays = ["passage/1", "suggestion/1", "sketch/1", "recording/1"];
    let strays = strays.map(|key| (key.to_owned(), json!({ "order": 1, "entry": {} })));
    let edited = records(&one, &held);
    let apart = records(&two, &Records::default());
    let pool = [held.clone(), edited, apart, Records(strays.into())];
    let accepted = judged_over(&VOCABULARY, &Practising, &held, &pool, 1_500);
    assert!(accepted > 100 && accepted < 1_400, "{accepted}");
}
