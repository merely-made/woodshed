//! Multiple editable Sets. The active contents stay in the existing working
//! Set slot; this bank stores only inactive contents and active identity.
use serde::{Deserialize, Serialize};
use woodshedding::rehearsal::Set;

pub use woodshedding::identity::WorkingSetId;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkingSet {
    pub id: WorkingSetId,
    pub name: String,
    pub set: Set,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default = "WorkingSets::legacy")]
pub struct WorkingSets {
    #[serde(default = "legacy_active_id")]
    pub active_id: WorkingSetId,
    pub active_name: String,
    pub inactive: Vec<WorkingSet>,
    /// Slot occupied by the separately stored active Set in creation order.
    /// Legacy banks used ascending counter IDs for their display order.
    #[serde(default)]
    active_position: Option<usize>,
}
fn legacy_active_id() -> WorkingSetId {
    WorkingSetId(1)
}

impl Default for WorkingSets {
    fn default() -> Self {
        Self {
            active_id: WorkingSetId::fresh(),
            active_position: Some(0),
            ..Self::legacy()
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkingSetSummary {
    pub id: WorkingSetId,
    pub name: String,
    pub card_count: usize,
    pub active: bool,
}
impl WorkingSets {
    /// Owner of a legacy session that predates the working Set bank.
    pub fn legacy() -> Self {
        Self {
            active_id: legacy_active_id(),
            active_name: "Working Set 1".into(),
            inactive: Vec::new(),
            active_position: None,
        }
    }

    fn restore_creation_order(&mut self) {
        if self.active_position.is_none() {
            self.inactive.sort_by_key(|entry| entry.id);
            self.active_position = Some(
                self.inactive
                    .partition_point(|entry| entry.id < self.active_id),
            );
        }
    }

    pub fn create(&mut self, current: &mut Set, name: impl Into<String>, set: Set) -> WorkingSetId {
        self.restore_creation_order();
        let id = WorkingSetId::fresh();
        let name = name.into();
        self.inactive.push(WorkingSet {
            id,
            name: if name.trim().is_empty() {
                format!("Working Set {}", self.inactive.len() + 2)
            } else {
                name
            },
            set,
        });
        assert!(self.activate(id, current));
        id
    }
    /// Navigation swaps owners, preserving every occurrence and transport cursor.
    /// An unknown identity leaves both owners untouched.
    pub fn activate(&mut self, id: WorkingSetId, current: &mut Set) -> bool {
        if id == self.active_id {
            return true;
        }
        if self.active_position.is_none() && !self.inactive.iter().any(|entry| entry.id == id) {
            return false;
        }
        self.restore_creation_order();
        let Some(index) = self.inactive.iter().position(|entry| entry.id == id) else {
            return false;
        };
        let old_position = self.active_position.unwrap_or(0).min(self.inactive.len());
        let target_position = index + usize::from(index >= old_position);
        let target = self.inactive.remove(index);
        let previous = std::mem::replace(current, target.set);
        let previous_slot = old_position - usize::from(target_position < old_position);
        self.inactive.insert(
            previous_slot,
            WorkingSet {
                id: self.active_id,
                name: std::mem::replace(&mut self.active_name, target.name),
                set: previous,
            },
        );
        self.active_id = id;
        self.active_position = Some(target_position);
        true
    }
    pub fn get<'a>(&'a self, id: WorkingSetId, current: &'a Set) -> Option<&'a Set> {
        if id == self.active_id {
            Some(current)
        } else {
            self.inactive
                .iter()
                .find(|entry| entry.id == id)
                .map(|entry| &entry.set)
        }
    }
    pub fn name(&self, id: WorkingSetId) -> Option<&str> {
        if id == self.active_id {
            Some(&self.active_name)
        } else {
            self.inactive
                .iter()
                .find(|set| set.id == id)
                .map(|set| set.name.as_str())
        }
    }

    pub fn get_mut<'a>(
        &'a mut self,
        id: WorkingSetId,
        current: &'a mut Set,
    ) -> Option<&'a mut Set> {
        if id == self.active_id {
            Some(current)
        } else {
            self.inactive
                .iter_mut()
                .find(|entry| entry.id == id)
                .map(|entry| &mut entry.set)
        }
    }
    pub fn summaries(&self, current: &Set) -> Vec<WorkingSetSummary> {
        let active = WorkingSetSummary {
            id: self.active_id,
            name: self.active_name.clone(),
            card_count: current.cards.len(),
            active: true,
        };
        let mut summaries: Vec<_> = self
            .inactive
            .iter()
            .map(|entry| WorkingSetSummary {
                id: entry.id,
                name: entry.name.clone(),
                card_count: entry.set.cards.len(),
                active: false,
            })
            .collect();
        if let Some(position) = self.active_position {
            summaries.insert(position.min(summaries.len()), active);
        } else {
            summaries.push(active);
            summaries.sort_by_key(|entry| entry.id);
        }
        summaries
    }
    /// Duplication is an explicit copy; its Card occurrences receive fresh IDs.
    pub fn duplicate(
        &mut self,
        id: WorkingSetId,
        current: &mut Set,
        name: impl Into<String>,
    ) -> Option<WorkingSetId> {
        let source = self.get(id, current)?.clone();
        let mut copy = source.clone();
        copy.copy_instructions_from(&source).ok()?;
        Some(self.create(current, name, copy))
    }
}
