use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use woodshedding::rehearsal::{Card, CardId};

use crate::saved_arrangements::SessionSet;

type LinkKey = (SessionSet, CardId);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupRef {
    pub machine: Uuid,
    pub setup: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupMatches {
    machine: Uuid,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    matched: Vec<(Uuid, String, String)>,
}

impl SetupMatches {
    pub fn fresh() -> Self {
        Self {
            machine: Uuid::new_v4(),
            matched: Vec::new(),
        }
    }

    pub fn or_fresh(self) -> Self {
        match self.machine.is_nil() {
            true => Self::fresh(),
            false => self,
        }
    }

    pub fn reference(&self, setup: &str, name: &str) -> SetupRef {
        SetupRef {
            machine: self.machine,
            setup: setup.into(),
            name: name.into(),
        }
    }

    pub fn is_ours(&self, reference: &SetupRef) -> bool {
        reference.machine == self.machine
    }

    pub fn local<'a>(&'a self, reference: &'a SetupRef) -> Option<&'a str> {
        if self.is_ours(reference) {
            return Some(&reference.setup);
        }
        let mut matched = self.matched.iter();
        matched
            .find(|(machine, setup, _)| (machine, setup) == (&reference.machine, &reference.setup))
            .map(|(.., local)| local.as_str())
    }

    pub fn match_to(&mut self, reference: &SetupRef, local: &str) {
        self.matched.retain(|(machine, setup, _)| {
            (machine, setup) != (&reference.machine, &reference.setup)
        });
        let matched = (reference.machine, reference.setup.clone(), local.into());
        self.matched.push(matched);
        self.matched.sort();
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GuitarLinks(#[serde(with = "pairs")] BTreeMap<LinkKey, SetupRef>);

impl GuitarLinks {
    pub fn get(&self, set: SessionSet, card: CardId) -> Option<&SetupRef> {
        self.0.get(&(set, card))
    }

    pub fn set(&mut self, set: SessionSet, card: CardId, setup: Option<SetupRef>) {
        match setup {
            Some(setup) => {
                self.0.insert((set, card), setup);
            },
            None => {
                self.0.remove(&(set, card));
            },
        }
    }

    pub fn copy(&mut self, from: (SessionSet, CardId), to: (SessionSet, CardId)) {
        self.set(to.0, to.1, self.0.get(&from).cloned());
    }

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

    pub(super) fn serialize<S: Serializer>(
        links: &BTreeMap<LinkKey, SetupRef>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(links)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<LinkKey, SetupRef>, D::Error> {
        Vec::<(LinkKey, SetupRef)>::deserialize(deserializer)
            .map(|links| links.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{retained_sets::SavedSetId, working_sets::WorkingSetId};

    fn setup(id: &str) -> SetupRef {
        SetupMatches::default().reference(id, id)
    }

    #[test]
    fn a_setup_from_another_machine_loads_only_after_an_explicit_match() {
        let (here, there, third) = (
            SetupMatches::fresh(),
            SetupMatches::fresh(),
            SetupMatches::fresh(),
        );
        let (ours, theirs) = (
            here.reference("lead", "Lead"),
            there.reference("lead", "Solo"),
        );
        let mut matches = here.clone();
        assert_eq!(matches.local(&ours), Some("lead"));
        assert_eq!(matches.local(&theirs), None, "the same id is not a match");
        matches.match_to(&theirs, "clean");
        assert_eq!(matches.local(&theirs), Some("clean"));
        assert_eq!(matches.local(&ours), Some("lead"));
        assert_eq!(matches.local(&third.reference("lead", "Lead")), None);
        matches.match_to(&theirs, "bright");
        let text = serde_json::to_string(&matches).unwrap();
        let reopened: SetupMatches = serde_json::from_str(&text).unwrap();
        assert_eq!(reopened.clone().or_fresh(), matches);
        assert_eq!(reopened.local(&theirs), Some("bright"));
    }

    #[test]
    fn links_are_independent_by_owner_even_when_card_ids_match() {
        let mut links = GuitarLinks::default();
        let card = CardId(7);
        let working = SessionSet::Working(WorkingSetId(7));
        let retained = SessionSet::Retained(SavedSetId(7));

        assert!(links.is_empty());
        links.set(working, card, Some(setup("lead")));
        links.copy((working, card), (retained, card));
        assert_eq!(links.get(retained, card), Some(&setup("lead")));
        links.set(working, card, Some(setup("clean")));
        assert_eq!(links.get(retained, card), Some(&setup("lead")));

        let saved = links.retained(|set, id| set == retained && id == card);
        assert_eq!(saved.get(retained, card), Some(&setup("lead")));
        assert_eq!(saved.get(working, card), None);
        assert_eq!(links.get(working, card), Some(&setup("clean")));

        links.set(working, card, None);
        assert_eq!(links.get(working, card), None);
        assert_eq!(links.get(retained, card), Some(&setup("lead")));
        links.set(retained, card, None);
        assert!(links.is_empty());
    }

    #[test]
    fn counter_ids_and_uuids_round_trip_together() {
        let mut links = GuitarLinks::default();
        links.set(
            SessionSet::Working(WorkingSetId(1)),
            CardId(7),
            Some(setup("lead")),
        );
        links.set(
            SessionSet::Retained(SavedSetId::fresh()),
            CardId::fresh(),
            Some(setup("rhythm")),
        );
        let encoded = serde_json::to_string(&links).unwrap();
        assert_eq!(
            serde_json::from_str::<GuitarLinks>(&encoded).unwrap(),
            links
        );
    }
}
