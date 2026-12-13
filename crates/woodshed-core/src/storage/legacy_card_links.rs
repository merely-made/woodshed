//! One-time import of embedded Card setup links (card setup link plan).
//! Both the flat session and the sealed checkpoint call this before decoding Cards.

use serde_json::Value;
use woodshedding::rehearsal::CardId;

use crate::guitar_links::GuitarLinks;
use crate::retained_sets::SavedSetId;
use crate::saved_arrangements::SessionSet;
use crate::working_sets::{WorkingSetId, WorkingSets};

type LegacyLink = (SessionSet, CardId, String);

pub(super) fn import(authored: &mut Value) -> Result<(), serde_json::Error> {
    let Some(authored) = authored.as_object_mut() else {
        return Ok(());
    };
    let mut found = Vec::new();
    let active = authored
        .get("working_sets")
        .and_then(|sets| sets.get("active_id"))
        .cloned()
        .and_then(|id| serde_json::from_value::<WorkingSetId>(id).ok())
        .unwrap_or_else(|| WorkingSets::legacy().active_id);
    if let Some(set) = authored.get_mut("set") {
        take_links(set, Some(SessionSet::Working(active)), &mut found);
    }
    if let Some(sets) = authored
        .get_mut("working_sets")
        .and_then(|sets| sets.get_mut("inactive"))
        .and_then(Value::as_array_mut)
    {
        for entry in sets {
            let owner = entry
                .get("id")
                .cloned()
                .and_then(|id| serde_json::from_value::<WorkingSetId>(id).ok())
                .map(SessionSet::Working);
            if let Some(set) = entry.get_mut("set") {
                take_links(set, owner, &mut found);
            }
        }
    }
    if let Some(sets) = authored
        .get_mut("retained_sets")
        .and_then(|sets| sets.get_mut("entries"))
        .and_then(Value::as_array_mut)
    {
        for entry in sets {
            let owner = entry
                .get("id")
                .cloned()
                .and_then(|id| serde_json::from_value::<SavedSetId>(id).ok())
                .map(SessionSet::Retained);
            if let Some(set) = entry.get_mut("set") {
                take_links(set, owner, &mut found);
            }
        }
    }
    if found.is_empty() {
        return Ok(());
    }

    let mut links: GuitarLinks = authored
        .remove("guitar_links")
        .map(serde_json::from_value)
        .transpose()?
        .unwrap_or_default();
    for (owner, card, setup) in found {
        if links.get(owner, card).is_none() {
            links.set(owner, card, Some(setup));
        }
    }
    authored.insert("guitar_links".into(), serde_json::to_value(links)?);
    Ok(())
}

fn take_links(set: &mut Value, owner: Option<SessionSet>, found: &mut Vec<LegacyLink>) {
    let Some(cards) = set.get_mut("cards").and_then(Value::as_array_mut) else {
        return;
    };
    for card in cards.iter_mut().filter_map(Value::as_object_mut) {
        let (Some(owner), Some(Value::String(setup)), Some(id)) =
            (owner, card.remove("guitar_setup"), card.get("id"))
        else {
            continue;
        };
        let Ok(id) = serde_json::from_value::<CardId>(id.clone()) else {
            continue;
        };
        if id.is_assigned() {
            found.push((owner, id, setup));
        }
    }
}

#[cfg(test)]
mod tests;
