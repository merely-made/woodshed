use super::{Ask, Origin, SourceError, Sourced, SuggestionSource, context::days_since};
use crate::{StageState, history::catalog_id_for_card, storage::PersistedSession};
use std::collections::BTreeSet;
use woodshed_graph::RelationKind;
use woodshedding::{
    rehearsal::{Card, Recipe},
    suggestion::{MAX_MENU, Proposal, Suggestion},
};

#[derive(Clone, Debug)]
pub struct Candidate {
    pub card: Card,
    pub why: RuleReason,
    pub catalog_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleReason {
    Stale { days: u32 },
    RelatedTo { id: String, kind: RelationKind },
    CatalogProgression { name: String },
}

impl RuleReason {
    fn sentence(&self) -> String {
        match self {
            Self::Stale { days } => format!("You last visited this material {days} days ago."),
            Self::RelatedTo { id, kind } => {
                format!("Its catalog relation to {id} is {}.", kind.label())
            },
            Self::CatalogProgression { name } => {
                format!("Try a chord from {name} in the current key.")
            },
        }
    }
}

/// Three groups take turns: history seen at least `stale_after_days` ago
/// (oldest first), graph neighbors of the focus, then catalog progressions.
/// Taking turns keeps a long history from crowding out the other groups.
/// Catalog identity resolves every tie inside a group.
pub fn menu(
    session: &PersistedSession,
    stage: &StageState,
    limit: usize,
    now_ms: Option<u64>,
    stale_after_days: u32,
) -> Vec<Candidate> {
    let set = &session.set;
    let history = &session.practice_history;
    let root = stage.root().pitch_class();
    let mut occupied: BTreeSet<_> = set.cards.iter().filter_map(catalog_id_for_card).collect();
    let mut suggestion_ids = BTreeSet::new();
    for card in &set.cards {
        match &card.from {
            Some(Recipe::Progression { name, key }) if key.value() == root => {
                occupied.insert(woodshed_graph::progression_id(name));
            },
            Some(Recipe::Suggestion { id, .. }) => {
                suggestion_ids.insert(*id);
            },
            _ => {},
        }
    }
    if !suggestion_ids.is_empty() {
        occupied.extend(
            session
                .suggestions
                .accepted
                .iter()
                .filter(|record| suggestion_ids.contains(&record.id))
                .filter_map(|record| record.picked.as_ref())
                .filter(|pick| pick.key.is_some_and(|key| key.value() == root))
                .map(|pick| pick.id.clone()),
        );
    }
    let mut ranked: Vec<(u8, u64, String, RuleReason)> = Vec::new();
    if let Some(now) = now_ms {
        for subject in history.subject_summaries() {
            let Some(then) = subject.last_seen_ms else {
                continue;
            };
            let days = days_since(now, then);
            if days >= stale_after_days {
                ranked.push((0, then, subject.id, RuleReason::Stale { days }));
            }
        }
    }
    let focus = set
        .cards
        .get(set.cursor)
        .map(catalog_id_for_card)
        .unwrap_or_else(|| stage.catalog_id());
    if let Some(focus) = focus {
        for neighbor in woodshed_graph::related_neighbors(&focus, usize::MAX) {
            let kind = neighbor.primary().kind;
            ranked.push((
                1,
                0,
                neighbor.id,
                RuleReason::RelatedTo {
                    id: focus.clone(),
                    kind,
                },
            ));
        }
    }
    for prog in stage.progressions() {
        ranked.push((
            2,
            0,
            woodshed_graph::progression_id(prog.name),
            RuleReason::CatalogProgression {
                name: prog.name.into(),
            },
        ));
    }
    ranked.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
    let mut groups: [std::collections::VecDeque<_>; 3] = Default::default();
    for (group, _, id, why) in ranked {
        groups[usize::from(group)].push_back((id, why));
    }

    // Materialize only the offered entries, with the same staging path as the lens.
    let mut builder = StageState::new();
    builder.set_root(stage.root_idx);
    builder.set_tuning(stage.tuning_idx);
    builder.arpeggio_direction = stage.arpeggio_direction;
    builder.arpeggio_inversion = stage.arpeggio_inversion;
    let mut offer = |id: String, why: RuleReason| {
        if !occupied.insert(id.clone()) || !builder.select_catalog_id(&id) {
            return None;
        }
        let mut card = builder.card_from_lens()?;
        if let Some(Recipe::Progression { name, .. }) = &card.from {
            card.label = format!("{name} · {}", card.label);
        }
        Some(Candidate {
            card,
            why,
            catalog_id: id,
        })
    };
    // Each group's turn yields its next entry that survives the filters.
    let limit = limit.min(MAX_MENU);
    let mut menu = Vec::new();
    while menu.len() < limit && groups.iter().any(|group| !group.is_empty()) {
        for group in &mut groups {
            if menu.len() == limit {
                break;
            }
            while let Some((id, why)) = group.pop_front() {
                if let Some(candidate) = offer(id, why) {
                    menu.push(candidate);
                    break;
                }
            }
        }
    }
    menu
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RulesSource;

impl SuggestionSource for RulesSource {
    fn suggest(&self, ask: &Ask<'_>) -> Result<Sourced, SourceError> {
        if (ask.cancelled)() {
            return Err(SourceError::Cancelled);
        }
        let (index, candidate) = ask
            .menu
            .iter()
            .take(MAX_MENU)
            .enumerate()
            .find(|(_, item)| !ask.context.declined.contains(&item.card.label))
            .ok_or_else(|| SourceError::Unavailable("No more suggestions in this menu.".into()))?;
        Ok(Sourced {
            suggestion: Suggestion {
                proposal: Proposal::Pick {
                    choice: index as u8,
                },
                reason: candidate.why.sentence(),
            },
            origin: Origin::Rules { version: "1" },
        })
    }
}
