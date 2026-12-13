//! Woodshed's session-owned links from Cards to Ringdown setups.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use woodshedding::rehearsal::{Card, CardId};

use crate::saved_arrangements::SessionSet;

type LinkKey = (SessionSet, CardId);

/// A Card's setup id in its portable text form. The target setup belongs to
/// this machine and is not part of the Card or an exported Set.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GuitarLinks(#[serde(with = "pairs")] BTreeMap<LinkKey, String>);

impl GuitarLinks {
    pub fn get(&self, set: SessionSet, card: CardId) -> Option<&str> {
        self.0.get(&(set, card)).map(String::as_str)
    }

    pub fn set(&mut self, set: SessionSet, card: CardId, setup: Option<String>) {
        match setup {
            Some(setup) => {
                self.0.insert((set, card), setup);
            },
            None => {
                self.0.remove(&(set, card));
            },
        }
    }

    /// Give the copy its own link to the same setup.
    pub fn copy(&mut self, from: (SessionSet, CardId), to: (SessionSet, CardId)) {
        self.set(to.0, to.1, self.0.get(&from).cloned());
    }

    /// Copy corresponding occurrences, in Set order.
    pub fn copy_cards(
        &mut self,
        from: SessionSet,
        original: &[Card],
        to: SessionSet,
        copied: &[Card],
    ) {
        for (card, copy) in original.iter().zip(copied) {
            self.copy((from, card.id), (to, copy.id));
        }
    }

    /// Keep entries for Cards still in a loaded Set bank when saving.
    pub fn retained(&self, live: impl Fn(SessionSet, CardId) -> bool) -> Self {
        Self(
            self.0
                .iter()
                .filter(|((set, card), _)| live(*set, *card))
                .map(|(&key, setup)| (key, setup.clone()))
                .collect(),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

mod pairs {
    use super::*;
    use serde::{Deserializer, Serializer};

    // CardId accepts numbers for old counter ids and strings for UUIDs.
    // JSON object keys erase that distinction; tuples preserve both forms.
    pub(super) fn serialize<S: Serializer>(
        links: &BTreeMap<LinkKey, String>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(links)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<LinkKey, String>, D::Error> {
        Vec::<(LinkKey, String)>::deserialize(deserializer).map(|links| links.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{retained_sets::SavedSetId, working_sets::WorkingSetId};

    #[test]
    fn links_are_independent_by_owner_even_when_card_ids_match() {
        let mut links = GuitarLinks::default();
        let card = CardId(7);
        let working = SessionSet::Working(WorkingSetId(7));
        let retained = SessionSet::Retained(SavedSetId(7));

        assert!(links.is_empty());
        links.set(working, card, Some("lead".into()));
        links.copy((working, card), (retained, card));
        assert_eq!(links.get(retained, card), Some("lead"));
        links.set(working, card, Some("clean".into()));
        assert_eq!(links.get(retained, card), Some("lead"));

        let saved = links.retained(|set, id| set == retained && id == card);
        assert_eq!(saved.get(retained, card), Some("lead"));
        assert_eq!(saved.get(working, card), None);
        assert_eq!(links.get(working, card), Some("clean"));

        links.set(working, card, None);
        assert_eq!(links.get(working, card), None);
        assert_eq!(links.get(retained, card), Some("lead"));
        links.set(retained, card, None);
        assert!(links.is_empty());
    }

    #[test]
    fn counter_ids_and_uuids_round_trip_together() {
        let mut links = GuitarLinks::default();
        links.set(
            SessionSet::Working(WorkingSetId(1)),
            CardId(7),
            Some("lead".into()),
        );
        links.set(
            SessionSet::Retained(SavedSetId::fresh()),
            CardId::fresh(),
            Some("rhythm".into()),
        );
        let encoded = serde_json::to_string(&links).unwrap();
        assert_eq!(
            serde_json::from_str::<GuitarLinks>(&encoded).unwrap(),
            links
        );
    }
}
