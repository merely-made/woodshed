use super::*;

/// The flat log woodshed persisted before adopting the lineage. Read-only: it
/// exists so a saved session migrates, and it is never written again.
#[derive(Deserialize)]
struct FlatLog {
    events: Vec<PracticeEvent>,
}

impl Serialize for PracticeHistory {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut snapshot = self.lineage.to_snapshot();
        // Membership and owner bindings are unordered in the lineage. The other
        // arrays carry positional references or record the order actually played.
        for owner in &mut snapshot.owners {
            owner.owned_visits.sort_unstable();
        }
        for visit in &mut snapshot.visits {
            visit.bindings.sort_unstable_by_key(|binding| binding.owner);
        }
        if self.passages.is_empty() {
            return snapshot.serialize(serializer);
        }
        let mut value = serde_json::to_value(snapshot).map_err(serde::ser::Error::custom)?;
        value["passages"] =
            serde_json::to_value(&self.passages).map_err(serde::ser::Error::custom)?;
        value.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PracticeHistory {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let mut value = serde_json::Value::deserialize(deserializer)?;
        let object = value
            .as_object()
            .ok_or_else(|| D::Error::custom("Expected practice history object"))?;
        // A recognized current key commits to current decoding, even if an
        // `events` field is also present. Corruption must reach host quarantine.
        if ["entries", "visits", "owners"]
            .iter()
            .any(|key| object.contains_key(*key))
        {
            let passages: Vec<PassageObservation> = value
                .as_object_mut()
                .and_then(|m| m.remove("passages"))
                .map(serde_json::from_value)
                .transpose()
                .map_err(D::Error::custom)?
                .unwrap_or_default();
            if passages.iter().any(|x| {
                !x.pair.from.is_assigned()
                    || !x.pair.to.is_assigned()
                    || x.pair.from == x.pair.to
                    || !x.owner.is_assigned()
                    || !x.bpm.is_finite()
                    || x.bpm <= 0.
            }) {
                return Err(D::Error::custom("Invalid passage history"));
            }
            let snapshot: HistorySnapshot =
                serde_json::from_value(value).map_err(D::Error::custom)?;
            validate_history_snapshot(&snapshot).map_err(D::Error::custom)?;
            Ok(Self {
                lineage: Lineage::from_snapshot(snapshot),
                passages,
            })
        } else {
            let flat: FlatLog = serde_json::from_value(value).map_err(D::Error::custom)?;
            // Replay in recorded order. Each engagement keeps its kind,
            // time, and measured span exactly; the edges are rebuilt from
            // the order actually walked, which is what the flat log's
            // `from_id` recorded in every flow that produced one.
            let mut history = Self::default();
            for event in flat.events {
                history.record_observation(
                    event.at_ms,
                    event.subject_id,
                    event.kind,
                    event.from_id,
                    event.practiced_ms,
                    event.provenance,
                );
            }
            Ok(history)
        }
    }
}
