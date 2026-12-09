use super::{Candidate, CatalogPick};
use crate::{format_role, history::catalog_id_for_card, storage::PersistedSession};
use woodshedding::{
    identity::WorkingSetId,
    pitch::{Pitch, PitchClass, Spelling},
    progression::{ProgressionError, apply_roles_in_key},
    rehearsal::{Card, CardId, Hold, Material, Recipe, Set, Setting, Timing, Touch},
    scale,
    suggestion::{Proposal, Suggestion},
    tuning::Tuning,
};

#[derive(Clone, Debug)]
pub struct Admitted {
    cards: Vec<Card>,
    label: String,
    pub(super) suggestion: Suggestion,
    pub(super) owner: WorkingSetId,
    set_hash: blake3::Hash,
    pub(super) picked: Option<CatalogPick>,
}

impl Admitted {
    /// The worker checked this exact owner and Set. Other session fields are
    /// checked afresh by accept before committing.
    pub fn check_set(&self, owner: WorkingSetId, set: &Set) -> Result<(), Refusal> {
        if self.owner != owner || self.set_hash != set_hash(set)? {
            return Err(Refusal::Snapshot(
                "The working Set changed. Ask for a new suggestion.".into(),
            ));
        }
        Ok(())
    }

    pub fn cards(&self) -> &[Card] {
        &self.cards
    }
    pub fn label(&self) -> &str {
        &self.label
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    Bounds(String),
    UnknownChoice(u8),
    UnknownScale(String),
    Progression(ProgressionError),
    Snapshot(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Bounds(reason) | Self::Snapshot(reason) => f.write_str(reason),
            Self::UnknownChoice(i) => write!(f, "Menu choice {i} is unavailable."),
            Self::UnknownScale(name) => write!(f, "Unknown seven-degree scale {name:?}."),
            Self::Progression(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for Refusal {}

fn set_hash(set: &Set) -> Result<blake3::Hash, Refusal> {
    let mut hash = blake3::Hasher::new();
    serde_json::to_writer(&mut hash, set).map_err(|e| Refusal::Snapshot(e.to_string()))?;
    Ok(hash.finalize())
}

pub(super) fn validate_trial(session: &PersistedSession, trial: &Set) -> Result<(), Refusal> {
    let candidate = music_domain::WoodshedCandidate {
        active: trial,
        ..session.music_candidate()
    };
    music_domain::validate_checkpoint(&candidate).map_err(Refusal::Snapshot)
}

/// Spell the key the way its scale reads with the fewest accidentals, so a
/// progression in A♭ major names B♭m7 rather than A#m7. Ties keep sharps.
fn key_root(key: PitchClass, formula: &scale::ScaleFormula) -> Pitch {
    let accidentals = |root: Pitch| {
        formula.apply_to(root).map_or(i32::MAX, |pitches| {
            pitches
                .iter()
                .map(|p| p.accidental.semitone_offset().abs())
                .sum()
        })
    };
    let midi = 60 + i32::from(key.value());
    let sharps = Pitch::from_midi(midi, Spelling::Sharps);
    let flats = Pitch::from_midi(midi, Spelling::Flats);
    if accidentals(flats) < accidentals(sharps) {
        flats
    } else {
        sharps
    }
}

pub fn admit(
    suggestion: &Suggestion,
    menu: &[Candidate],
    session: &PersistedSession,
    tuning: &Tuning,
) -> Result<Admitted, Refusal> {
    suggestion.check_bounds().map_err(Refusal::Bounds)?;
    let (cards, label, picked) = match &suggestion.proposal {
        Proposal::Pick { choice } => {
            let entry = menu
                .get(usize::from(*choice))
                .ok_or(Refusal::UnknownChoice(*choice))?;
            let material = catalog_id_for_card(&entry.card)
                .filter(|id| woodshed_graph::material_name(id).is_some())
                .ok_or_else(|| {
                    Refusal::Bounds("Menu Card names unknown catalog material.".into())
                })?;
            let source = match &entry.card.from {
                Some(Recipe::Progression { name, .. }) => woodshed_graph::progression_id(name),
                _ => material,
            };
            if source != entry.catalog_id || woodshed_graph::material_name(&source).is_none() {
                return Err(Refusal::Bounds(
                    "Menu entry does not match its catalog source.".into(),
                ));
            }
            let card = Card {
                id: CardId::UNASSIGNED,
                ..entry.card.clone()
            };
            let label = card.label.clone();
            let key = match &card.from {
                Some(Recipe::Progression { key, .. }) => Some(*key),
                _ => crate::harmony::KeyedCatalogRef::from_card(&card)
                    .map(|reference| reference.root),
            };
            (vec![card], label, Some(CatalogPick { id: source, key }))
        },
        Proposal::Progression {
            key,
            scale,
            roles,
            hold_bars,
        } => {
            let formula = scale::catalog()
                .iter()
                .find(|s| s.name == scale && s.degree_count() == 7)
                .ok_or_else(|| Refusal::UnknownScale(scale.clone()))?;
            let root = key_root(*key, formula);
            let chords = apply_roles_in_key(roles, root, formula).map_err(Refusal::Progression)?;
            let cards: Vec<Card> = chords
                .into_iter()
                .map(|chord| Card {
                    id: CardId::UNASSIGNED,
                    label: format!(
                        "{}{}{} ({})",
                        chord.root.name,
                        chord.root.accidental,
                        chord.formula.symbol,
                        format_role(&chord.role)
                    ),
                    material: Material::Chord {
                        name: chord.formula.name.into(),
                        root: PitchClass::new(chord.root.pitch_class()),
                    },
                    setting: Setting {
                        instrument: tuning.instrument.to_string(),
                        tuning: Some(tuning.name.clone()),
                        ..Default::default()
                    },
                    touch: Touch::Block,
                    timing: Timing {
                        hold: Hold::Bars(*hold_bars),
                        ..Default::default()
                    },
                    from: None,
                    guitar_setup: None,
                })
                .collect();
            let roles = roles.iter().map(format_role).collect::<Vec<_>>().join("–");
            (
                cards,
                format!("{roles} in {}{} {scale}", root.name, root.accidental),
                None,
            )
        },
    };
    let mut trial = session.set.clone();
    for card in &cards {
        trial.push(card.clone());
    }
    validate_trial(session, &trial)?;
    Ok(Admitted {
        cards,
        label,
        picked,
        suggestion: suggestion.clone(),
        owner: session.working_sets.active_id,
        set_hash: set_hash(&session.set)?,
    })
}
