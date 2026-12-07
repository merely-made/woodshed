use super::{MAX_MENU, MAX_ROLES, MIN_ROLES, REASON_MAX_BYTES};
use crate::{
    progression::{DegreeAlteration, RoleQuality},
    scale,
};
use serde_json::{Value, json};

fn closed(properties: Value) -> Value {
    let keys: Vec<_> = properties
        .as_object()
        .expect("object properties")
        .keys()
        .collect();
    json!({"type":"object", "additionalProperties":false, "required":keys, "properties":properties})
}

fn integer(min: usize, max: usize) -> Value {
    json!({"type":"integer", "minimum":min, "maximum":max})
}

/// Schema for exactly the operations available in one ask.
///
/// # Panics
/// An ask must offer an operation and at most `MAX_MENU` choices.
pub fn schema(menu_len: usize, compose: bool) -> Value {
    assert!(
        menu_len <= MAX_MENU && (menu_len > 0 || compose),
        "invalid suggestion menu"
    );
    let mut kinds = Vec::new();
    // ESP reads maxLength as UTF-8 bytes and requires a nonempty string, which
    // matches `check_bounds`. minLength states the second rule for other readers.
    let reason = json!({"type":"string","minLength":1,"maxLength":REASON_MAX_BYTES});
    if menu_len > 0 {
        kinds.push(closed(
            json!({"choice":integer(0,menu_len-1),"kind":{"const":"pick"},"reason":reason}),
        ));
    }
    if compose {
        let role = closed(json!({
            "alteration":{"enum":DegreeAlteration::ALL}, "degree":integer(1,7),
            "quality":{"enum":RoleQuality::ALL}
        }));
        let scales: Vec<_> = scale::catalog()
            .iter()
            .filter(|s| s.degree_count() == 7)
            .map(|s| s.name)
            .collect();
        kinds.push(closed(json!({
            "hold_bars":integer(1,8), "key":integer(0,11), "kind":{"const":"progression"},
            "reason":reason, "roles":{"type":"array","minItems":MIN_ROLES,"maxItems":MAX_ROLES,"items":role},
            "scale":{"enum":scales}
        })));
    }
    json!({"anyOf": kinds})
}
