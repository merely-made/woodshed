//! Carry one Set at a time. Preserve the complete existing destination,
//! including device-independent fields this version need not rewrite.
use super::{Records, SAVED, WORKING, validate};
use music_domain::retained_sets::{SavedSet, SavedSetId};
use music_domain::working_sets::{WorkingSet, WorkingSetId};
use serde_json::json;
use woodshedding::{
    identity::{LineId, VersionId},
    rehearsal::Set,
};

pub struct Entry {
    pub working: Option<WorkingSetId>,
    pub key: String,
    pub name: String,
    pub set: Set,
}

/// Read saved and working Sets without conflating their recorder identities.
///
/// # Errors
/// Rejects malformed practices and entries that cannot be decoded.
pub fn entries(records: &Records) -> Result<Vec<Entry>, String> {
    validate(records)?;
    let mut result = Vec::new();
    for (id, value) in records.of(SAVED) {
        let entry: SavedSet =
            serde_json::from_value(value["entry"].clone()).map_err(|error| error.to_string())?;
        result.push(Entry {
            working: None,
            key: format!("{SAVED}/{id}"),
            name: entry.name,
            set: entry.set,
        });
    }
    for (id, value) in records.of(WORKING) {
        let entry: WorkingSet =
            serde_json::from_value(value["entry"].clone()).map_err(|error| error.to_string())?;
        result.push(Entry {
            working: Some(entry.id),
            key: format!("{WORKING}/{id}"),
            name: entry.name,
            set: entry.set,
        });
    }
    Ok(result)
}

pub fn node(key: &str) -> String {
    let iri = format!("{}{key}", crate::VOCABULARY.prefix);
    mere::model::ResourceNode::for_term(&iri).id().to_string()
}

/// Add a fresh Set of the same kind and return its record key.
///
/// # Errors
/// Rejects invalid mappings or an inconsistent destination practice.
pub fn append(records: &mut Records, entry: Entry) -> Result<String, String> {
    let mut copy = entry.set.clone();
    copy.copy_instructions_from(&entry.set)?;
    // These are named alternatives in a transition, not undo history.
    for transition in &mut copy.transitions {
        let selected = transition.selected;
        for version in &mut transition.versions {
            let id = VersionId::fresh();
            if selected == Some(version.id) {
                transition.selected = Some(id);
            }
            version.id = id;
            for line in &mut version.lines {
                line.id = LineId::fresh();
            }
        }
    }
    let (kind, body) = if entry.working.is_some() {
        (
            WORKING,
            serde_json::to_value(WorkingSet {
                id: WorkingSetId::fresh(),
                name: entry.name,
                set: copy,
            }),
        )
    } else {
        (
            SAVED,
            serde_json::to_value(SavedSet {
                id: SavedSetId::fresh(),
                name: entry.name,
                set: copy,
                source_working_set_id: None,
            }),
        )
    };
    let body = body.map_err(|error| error.to_string())?;
    let id = body["id"]
        .as_str()
        .ok_or("Expected a fresh Set identity.")?;
    let key = format!("{kind}/{id}");
    let mut rank = 0;
    for (_, value) in records.of(kind) {
        let next = value["rank"]
            .as_u64()
            .and_then(|n| n.checked_add(1))
            .ok_or("Cannot append to these Sets.")?;
        rank = rank.max(next);
    }
    records.put(key.clone(), json!({"rank": rank, "entry": body}))?;
    validate(records)?;
    Ok(key)
}
