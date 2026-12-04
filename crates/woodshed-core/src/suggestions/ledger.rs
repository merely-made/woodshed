use super::{Admitted, Origin, PracticeContext, Refusal, Sourced, admission::validate_trial};
use crate::{
    history::{EngagementKind, ObservationProvenance, catalog_id_for_card},
    storage::PersistedSession,
};
use serde::{Deserialize, Serialize};
use woodshedding::{
    identity::{CardId, SuggestionId},
    pitch::PitchClass,
    rehearsal::Recipe,
    suggestion::Suggestion,
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SuggestionLedger {
    pub accepted: Vec<SuggestionRecord>,
}

impl SuggestionLedger {
    pub fn is_empty(&self) -> bool {
        self.accepted.is_empty()
    }
}

/// Hash and byte count only. Private replay documents stay outside the session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayRef {
    pub blake3: String,
    pub bytes: usize,
}

impl ReplayRef {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self {
            blake3: blake3::hash(bytes).to_hex().to_string(),
            bytes: bytes.len(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CatalogPick {
    pub id: String,
    /// The original progression key can differ from the root of its staged chord.
    pub key: Option<PitchClass>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SuggestionRecord {
    pub id: SuggestionId,
    pub suggestion: Suggestion,
    pub origin: RecordedOrigin,
    /// Resolves a menu index after the transient ranked menu has gone away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picked: Option<CatalogPick>,
    pub evidence: Vec<String>,
    pub card_ids: Vec<CardId>,
    pub accepted_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replay: Option<ReplayRef>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum RecordedOrigin {
    Rules {
        version: String,
    },
    Model {
        model_id: String,
        provider: String,
        session_id: String,
        template_hash: String,
        schema_blake3: String,
        context_blake3: String,
        tokens: u64,
    },
}

impl From<&Origin> for RecordedOrigin {
    fn from(origin: &Origin) -> Self {
        match origin {
            Origin::Rules { version } => Self::Rules {
                version: (*version).into(),
            },
            Origin::Model {
                model_id,
                provider,
                session_id,
                template_hash,
                schema_blake3,
                context_blake3,
                tokens,
                ..
            } => Self::Model {
                model_id: model_id.clone(),
                provider: provider.clone(),
                session_id: session_id.clone(),
                template_hash: template_hash.clone(),
                schema_blake3: schema_blake3.clone(),
                context_blake3: context_blake3.clone(),
                tokens: *tokens,
            },
        }
    }
}

/// Recheck the reviewed Set and the current checkpoint. Assemble all fallible
/// observations before replacing the Set or appending any history or record.
pub fn accept(
    session: &mut PersistedSession,
    admitted: &Admitted,
    sourced: &Sourced,
    context: &PracticeContext,
    now_ms: Option<u64>,
) -> Result<SuggestionId, Refusal> {
    admitted.check_set(session.working_sets.active_id, &session.set)?;
    if sourced.suggestion != admitted.suggestion {
        return Err(Refusal::Bounds("The proposal changed after review.".into()));
    }
    let id = SuggestionId::fresh();
    let mut trial = session.set.clone();
    let mut observations = Vec::with_capacity(admitted.cards().len());
    for card in admitted.cards() {
        trial.push(woodshedding::rehearsal::Card {
            from: Some(Recipe::Suggestion {
                id,
                source: sourced.origin.label().into(),
            }),
            ..card.clone()
        });
        let staged = trial.cards.last().expect("push stages one occurrence");
        let subject = catalog_id_for_card(staged)
            .ok_or_else(|| Refusal::Bounds("No catalog identity for the staged Card.".into()))?;
        let provenance = ObservationProvenance::capture_in_set(staged, admitted.owner)
            .map_err(|e| Refusal::Snapshot(e.to_string()))?;
        observations.push((subject, provenance));
    }
    validate_trial(session, &trial)?;
    let mut evidence = context.evidence();
    let material = match &admitted.suggestion.proposal {
        woodshedding::suggestion::Proposal::Pick { .. } => {
            admitted.picked.as_ref().map(|pick| pick.id.clone())
        },
        woodshedding::suggestion::Proposal::Progression { scale, .. } => {
            Some(woodshed_graph::scale_id(scale))
        },
    };
    if let Some(id) = material.filter(|id| !evidence.contains(id)) {
        evidence.push(id);
    }
    let record = SuggestionRecord {
        id,
        suggestion: sourced.suggestion.clone(),
        origin: (&sourced.origin).into(),
        evidence,
        picked: admitted.picked.clone(),
        card_ids: observations.iter().map(|(_, p)| p.occurrence_id).collect(),
        accepted_at_ms: now_ms,
        replay: sourced.origin.replay().map(ReplayRef::from_bytes),
    };
    session.set = trial;
    for (subject, provenance) in observations {
        session.practice_history.record_observation(
            now_ms,
            subject,
            EngagementKind::Staged,
            None,
            None,
            Some(provenance),
        );
    }
    session.suggestions.accepted.push(record);
    Ok(id)
}
