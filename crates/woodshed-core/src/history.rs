use hodograph::{EntryPrivacy, Stemma, TransitionKind};
use serde::de::Deserializer;
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};
use woodshedding::rehearsal::{Card, CardId, Material, Touch};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EngagementKind {
    Previewed,
    Staged,
    Rehearsed,
    Completed,
    Looped,
    Recorded,
}

impl EngagementKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Previewed => "Previewed",
            Self::Staged => "Staged",
            Self::Rehearsed => "Rehearsed",
            Self::Completed => "Completed",
            Self::Looped => "Looped",
            Self::Recorded => "Recorded",
        }
    }

    pub fn is_practice(self) -> bool {
        !matches!(self, Self::Previewed | Self::Staged)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservationProvenance {
    pub occurrence_id: CardId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_set_id: Option<crate::working_sets::WorkingSetId>,
    pub card_snapshot: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presented_midi: Option<Vec<i32>>,
}

impl ObservationProvenance {
    pub fn capture_in_set(
        card: &Card,
        owner: crate::working_sets::WorkingSetId,
    ) -> Result<Self, serde_json::Error> {
        let mut provenance = Self::capture(card)?;
        provenance.working_set_id = Some(owner);
        Ok(provenance)
    }

    pub fn capture(card: &Card) -> Result<Self, serde_json::Error> {
        Ok(Self {
            occurrence_id: card.id,
            working_set_id: None,
            card_snapshot: serde_json::to_value(card)?,
            run_id: None,
            presented_midi: None,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Engagement {
    pub kind: EngagementKind,
    #[serde(default)]
    pub from_id: Option<String>,
    #[serde(default)]
    pub practiced_ms: Option<u64>,
    #[serde(default)]
    pub dated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<ObservationProvenance>,
}

type Lineage = Stemma<String, (), String, Engagement>;

const PRACTITIONER: &str = "practitioner";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PracticeEvent {
    pub subject_id: String,
    pub kind: EngagementKind,
    #[serde(default)]
    pub from_id: Option<String>,
    #[serde(default)]
    pub at_ms: Option<u64>,
    #[serde(default)]
    pub practiced_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<ObservationProvenance>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PracticeTransition {
    pub from_id: String,
    pub to_id: String,
    pub traversal_count: u64,
    pub latest_at_ms: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct PracticeHistory {
    pub passages: Vec<PassageObservation>,
    lineage: Lineage,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PassageObservation {
    pub owner: crate::working_sets::WorkingSetId,
    pub pair: woodshedding::passage::Pair,
    pub version: Option<woodshedding::identity::VersionId>,
    pub at_ms: Option<u64>,
    pub pass: usize,
    pub landed: bool,
    pub bpm: f32,
    pub contacts: Vec<(usize, u8)>,
}
impl PracticeHistory {
    pub fn record(
        &mut self,
        at_ms: Option<u64>,
        subject_id: impl Into<String>,
        kind: EngagementKind,
        from_id: Option<String>,
        practiced_ms: Option<u64>,
    ) {
        self.record_observation(at_ms, subject_id, kind, from_id, practiced_ms, None);
    }

    pub fn record_observation(
        &mut self,
        at_ms: Option<u64>,
        subject_id: impl Into<String>,
        kind: EngagementKind,
        from_id: Option<String>,
        practiced_ms: Option<u64>,
        provenance: Option<ObservationProvenance>,
    ) {
        let stamp = at_ms.unwrap_or_default();
        let owner = self.lineage.ensure_owner(PRACTITIONER.to_string(), None);
        let entry = self.lineage.resolve_or_create_entry(
            subject_id.into(),
            (),
            stamp,
            EntryPrivacy::LocalOnly,
        );
        let _ = self.lineage.visit_entry(
            owner,
            entry,
            Engagement {
                kind,
                from_id,
                practiced_ms,
                dated: at_ms.is_some(),
                provenance,
            },
            TransitionKind::Unknown,
            stamp,
        );
    }

    pub fn related_transition_count(&self, from_id: &str, subject_id: &str) -> usize {
        self.visits_of(subject_id)
            .filter(|context| context.kind.is_practice())
            .filter(|context| context.from_id.as_deref() == Some(from_id))
            .count()
    }

    pub fn traversals(&self, from_id: &str, subject_id: &str) -> (u64, Option<u64>) {
        self.transitions()
            .into_iter()
            .find(|edge| edge.from_id == from_id && edge.to_id == subject_id)
            .map(|edge| (edge.traversal_count, edge.latest_at_ms))
            .unwrap_or((0, None))
    }

    pub fn recent(&self, limit: usize) -> Vec<PracticeEvent> {
        let Some(owner) = self.lineage.owner_id_by_identity(&PRACTITIONER.to_string()) else {
            return Vec::new();
        };
        let path = self
            .lineage
            .linear_history_visits_of_owner(owner)
            .unwrap_or_default();
        let mut out = Vec::new();
        for visit_id in path.iter().rev().take(limit) {
            let Some(visit) = self.lineage.visit(*visit_id) else {
                continue;
            };
            let Some(entry) = self.lineage.entry(visit.entry) else {
                continue;
            };
            out.push(PracticeEvent {
                subject_id: entry.key.clone(),
                kind: visit.context.kind,
                from_id: visit.context.from_id.clone(),
                at_ms: visit.context.dated.then_some(visit.created_at_ms),
                practiced_ms: visit.context.practiced_ms,
                provenance: visit.context.provenance.clone(),
            });
        }
        out
    }

    pub fn transitions(&self) -> Vec<PracticeTransition> {
        let events = self.recent(self.len());
        let mut edges = std::collections::BTreeMap::<(String, String), PracticeTransition>::new();
        for pair in events.windows(2) {
            let (to, from) = (&pair[0], &pair[1]);
            if !from.kind.is_practice() || !to.kind.is_practice() {
                continue;
            }
            if let (Some(from_provenance), Some(to_provenance)) = (&from.provenance, &to.provenance)
            {
                if from_provenance.occurrence_id.is_assigned()
                    && from_provenance.occurrence_id == to_provenance.occurrence_id
                    && from_provenance.working_set_id == to_provenance.working_set_id
                {
                    continue;
                }
            }
            let key = (from.subject_id.clone(), to.subject_id.clone());
            let edge = edges.entry(key).or_insert_with(|| PracticeTransition {
                from_id: from.subject_id.clone(),
                to_id: to.subject_id.clone(),
                traversal_count: 0,
                latest_at_ms: None,
            });
            edge.traversal_count += 1;
            if let Some(at) = to.at_ms {
                edge.latest_at_ms = Some(edge.latest_at_ms.map_or(at, |previous| previous.max(at)));
            }
        }
        edges.into_values().collect()
    }

    pub fn total_practiced_ms(&self, subject_id: &str) -> u64 {
        self.visits_of(subject_id)
            .filter(|context| context.kind.is_practice())
            .filter_map(|context| context.practiced_ms)
            .sum()
    }

    pub fn last_seen_ms(&self, subject_id: &str) -> Option<u64> {
        let entry = self.lineage.entry_id_by_key(&subject_id.to_string())?;
        self.lineage
            .visits()
            .filter(|(_, visit)| visit.entry == entry && visit.context.dated)
            .map(|(_, visit)| visit.created_at_ms)
            .max()
    }

    pub fn engagement_count(&self, subject_id: &str) -> u64 {
        self.lineage
            .entry_id_by_key(&subject_id.to_string())
            .and_then(|id| self.lineage.entry(id))
            .map(|entry| entry.visit_count)
            .unwrap_or_default()
    }

    pub fn has_times(&self) -> bool {
        self.lineage.visits().any(|(_, visit)| visit.context.dated)
    }

    pub fn len(&self) -> usize {
        self.lineage.visit_count()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub(crate) fn subject_summaries(&self) -> Vec<SubjectSummary> {
        let mut rows = std::collections::HashMap::new();
        for (_, visit) in self.lineage.visits() {
            let row = rows.entry(visit.entry).or_insert_with(|| SubjectSummary {
                id: self
                    .lineage
                    .entry(visit.entry)
                    .expect("admitted visit entry")
                    .key
                    .clone(),
                ..Default::default()
            });
            row.engagement_count += 1;
            if visit.context.kind.is_practice() {
                row.practiced_ms = row
                    .practiced_ms
                    .saturating_add(visit.context.practiced_ms.unwrap_or(0));
            }
            if visit.context.dated {
                row.last_seen_ms = Some(row.last_seen_ms.unwrap_or(0).max(visit.created_at_ms));
            }
        }
        rows.into_values().collect()
    }

    fn visits_of<'a>(&'a self, subject_id: &str) -> impl Iterator<Item = &'a Engagement> + 'a {
        let entry = self.lineage.entry_id_by_key(&subject_id.to_string());
        self.lineage
            .visits()
            .filter(move |(_, visit)| Some(visit.entry) == entry)
            .map(|(_, visit)| &visit.context)
    }
}

#[derive(Default)]
pub(crate) struct SubjectSummary {
    pub id: String,
    pub engagement_count: u64,
    pub practiced_ms: u64,
    pub last_seen_ms: Option<u64>,
}

type HistorySnapshot = hodograph::StemmaSnapshot<String, (), String, Engagement>;

fn validate_history_snapshot(snapshot: &HistorySnapshot) -> Result<(), String> {
    use std::collections::HashSet;

    let fail = |reason: &str| Err(format!("Invalid practice history: {reason}"));
    let mut keys = HashSet::new();
    if snapshot
        .entries
        .iter()
        .any(|entry| !keys.insert(&entry.key))
    {
        return fail("duplicate entry key");
    }
    let mut identities = HashSet::new();
    if snapshot
        .owners
        .iter()
        .any(|owner| !identities.insert(&owner.identity))
    {
        return fail("duplicate owner identity");
    }
    let visits = snapshot.visits.len();
    let owners = snapshot.owners.len();
    let mut counts = vec![0u64; snapshot.entries.len()];
    for visit in &snapshot.visits {
        if visit.entry >= counts.len()
            || visit.parent.is_some_and(|index| index >= visits)
            || visit.children.iter().any(|&index| index >= visits)
            || visit.bindings.iter().any(|binding| {
                binding.owner >= owners
                    || binding.forward_child.is_some_and(|index| index >= visits)
            })
        {
            return fail("visit reference out of bounds");
        }
        counts[visit.entry] += 1;
    }
    for owner in &snapshot.owners {
        if [owner.origin, owner.current, owner.pending_origin_parent]
            .into_iter()
            .flatten()
            .any(|index| index >= visits)
            || owner.creator.is_some_and(|index| index >= owners)
            || owner.owned_visits.iter().any(|&index| index >= visits)
        {
            return fail("owner reference out of bounds");
        }
    }
    let mut linked_children = HashSet::new();
    let mut bound_visits = HashSet::new();
    for (index, visit) in snapshot.visits.iter().enumerate() {
        let mut children = HashSet::new();
        if visit.children.iter().any(|&child| {
            !children.insert(child)
                || !linked_children.insert(child)
                || snapshot.visits[child].parent != Some(index)
        }) {
            return fail("inconsistent parent/child links");
        }
        let mut bindings = HashSet::new();
        if visit.bindings.iter().any(|binding| {
            bound_visits.insert((binding.owner, index));
            !bindings.insert(binding.owner)
                || binding
                    .forward_child
                    .is_some_and(|child| !children.contains(&child))
        }) {
            return fail("duplicate owner binding or non-child forward reference");
        }
    }
    if snapshot
        .visits
        .iter()
        .enumerate()
        .any(|(index, visit)| visit.parent.is_some() && !linked_children.contains(&index))
    {
        return fail("inconsistent parent/child links");
    }
    fn acyclic(parents: impl Iterator<Item = Option<usize>>) -> bool {
        let parents: Vec<_> = parents.collect();
        let mut colors = vec![0u8; parents.len()];
        for start in 0..parents.len() {
            let mut path = Vec::new();
            let mut cursor = Some(start);
            while let Some(index) = cursor {
                match colors[index] {
                    1 => return false,
                    2 => break,
                    _ => {},
                }
                colors[index] = 1;
                path.push(index);
                cursor = parents[index];
            }
            for index in path {
                colors[index] = 2;
            }
        }
        true
    }
    if !acyclic(snapshot.visits.iter().map(|visit| visit.parent))
        || !acyclic(snapshot.owners.iter().map(|owner| owner.creator))
    {
        return fail("cyclic ancestry");
    }
    for (index, owner) in snapshot.owners.iter().enumerate() {
        let mut owned = HashSet::new();
        if owner
            .owned_visits
            .iter()
            .any(|&visit| !owned.insert(visit) || !bound_visits.contains(&(index, visit)))
            || [owner.origin, owner.current]
                .into_iter()
                .flatten()
                .any(|visit| !owned.contains(&visit))
        {
            return fail("inconsistent owner origin/current/owned visits");
        }
    }
    if snapshot
        .entries
        .iter()
        .zip(counts)
        .any(|(entry, count)| entry.visit_count != count)
    {
        return fail("entry visit count disagrees with retained visits");
    }
    Ok(())
}

pub fn catalog_id_for_card(card: &Card) -> Option<String> {
    Some(match &card.material {
        Material::Scale { name, .. } => woodshed_graph::scale_id(name),
        Material::ScalePattern { name, pattern, .. } => {
            woodshed_graph::scale_pattern_exercise_id(name, *pattern)
        },
        Material::ChordApproach {
            name, direction, ..
        } => woodshed_graph::chord_approach_exercise_id(name, *direction),
        Material::Chord { name, .. } if matches!(card.touch, Touch::Arpeggiate { .. }) => {
            woodshed_graph::arpeggio_id(name)
        },
        Material::Chord { name, .. } => woodshed_graph::chord_id(name),
        Material::Riff { name } => woodshed_graph::exercise_id(name),
        Material::Path { .. } => return None,
    })
}

#[cfg(test)]
mod tests;

mod wire;
