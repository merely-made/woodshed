//! Explicit retained snapshots of this session's working Set.
//!
//! These are artifacts, not separate sessions or live aliases. Opening a copy
//! mints new working occurrences while the retained instructions stay unchanged.

use serde::{Deserialize, Serialize};
use woodshedding::rehearsal::Set;

pub use woodshedding::identity::SavedSetId;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedSet {
    pub id: SavedSetId,
    pub name: String,
    pub set: Set,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_working_set_id: Option<crate::working_sets::WorkingSetId>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RetainedSets {
    pub entries: Vec<SavedSet>,
}

impl RetainedSets {
    /// Save an independent instruction snapshot under a fresh artifact identity.
    pub fn save_snapshot(&mut self, set: &Set, name: impl Into<String>) -> SavedSetId {
        let id = SavedSetId::fresh();
        let name = name.into();
        self.entries.push(SavedSet {
            id,
            name: if name.trim().is_empty() {
                format!("Saved Set {}", self.entries.len() + 1)
            } else {
                name
            },
            set: set.clone(),
            source_working_set_id: None,
        });
        id
    }

    pub fn save_snapshot_from(
        &mut self,
        set: &Set,
        name: impl Into<String>,
        owner: crate::working_sets::WorkingSetId,
    ) -> SavedSetId {
        let id = self.save_snapshot(set, name);
        self.entries
            .last_mut()
            .expect("new snapshot")
            .source_working_set_id = Some(owner);
        id
    }

    pub fn get(&self, id: SavedSetId) -> Option<&SavedSet> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// Replace the working contents with fresh occurrences of this snapshot.
    /// Unknown identity leaves the working Set untouched. Transport and views
    /// belong to the caller; this operation cannot start a rehearsal.
    pub fn restore_into(&self, id: SavedSetId, working: &mut Set) -> bool {
        let Some(saved) = self.get(id) else {
            return false;
        };
        working.copy_instructions_from(&saved.set).is_ok()
    }
}
