use super::*;
use serde_json::{Value, json};

fn progression() -> Value {
    let role = json!({"degree":2,"quality":"Minor","alteration":"Natural"});
    json!({"kind":"progression","hold_bars":2,"key":0,"reason":"Practice changes.",
        "roles":[role,role],"scale":"Major"})
}

#[test]
fn closed_documents_round_trip() {
    for mut doc in [
        json!({"kind":"pick","choice":0,"reason":"Revisit this chord."}),
        progression(),
    ] {
        doc.sort_all_objects();
        let decoded: Suggestion = serde_json::from_value(doc.clone()).unwrap();
        assert_eq!(
            serde_json::to_string(&decoded).unwrap(),
            serde_json::to_string(&doc).unwrap()
        );
        assert_eq!(serde_json::to_value(decoded).unwrap(), doc);
        let mut extra = doc;
        extra["extra"] = json!(true);
        assert!(serde_json::from_value::<Suggestion>(extra).is_err());
    }
}

#[test]
fn out_of_bounds_documents_are_refused() {
    let role = progression()["roles"][0].clone();
    for (pointer, invalid) in [
        ("/roles/0/degree", json!(0)),
        ("/roles/0/degree", json!(8)),
        ("/roles", json!(vec![role; 9])),
        ("/key", json!(12)),
        ("/key", json!(255)),
        ("/hold_bars", json!(0)),
        ("/hold_bars", json!(9)),
        ("/reason", json!("é".repeat(81))),
    ] {
        let mut doc = progression();
        *doc.pointer_mut(pointer).unwrap() = invalid;
        assert!(
            serde_json::from_value::<Suggestion>(doc).is_err(),
            "{pointer}"
        );
    }
}

#[cfg(feature = "suggestion-schema")]
#[test]
fn schema_variants_match_the_wire() {
    use crate::progression::{DegreeAlteration, RoleQuality};
    let both = schema(MAX_MENU, true);
    let variants = &both["anyOf"];
    assert_eq!(variants[0]["properties"]["choice"]["maximum"], MAX_MENU - 1);
    let roles = &variants[1]["properties"]["roles"]["items"]["properties"];
    assert_eq!(roles["quality"]["enum"], json!(RoleQuality::ALL));
    assert_eq!(roles["alteration"]["enum"], json!(DegreeAlteration::ALL));
    assert_eq!(schema(0, true)["anyOf"].as_array().unwrap().len(), 1);
    assert_eq!(schema(1, false)["anyOf"].as_array().unwrap().len(), 1);
}

#[cfg(feature = "suggestion-schema")]
#[test]
#[should_panic(expected = "invalid suggestion menu")]
fn empty_ask_is_a_caller_error() {
    schema(0, false);
}
