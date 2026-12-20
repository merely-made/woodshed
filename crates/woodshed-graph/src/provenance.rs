use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GeneratedClaimOwner {
    Catalog,
    Computed,
    Evidence,
}

impl GeneratedClaimOwner {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Catalog => "catalog",
            Self::Computed => "computed",
            Self::Evidence => "evidence",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GeneratedMethod {
    pub iri: &'static str,
    pub version: u16,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GeneratedEvidenceRef {
    CatalogRelation {
        from: String,
        to: String,
        kind: RelationKind,
    },
    CatalogMaterial { id: String },
    ProgressionAdjacency {
        progression_id: String,
        left_role_ordinal: usize,
        right_role_ordinal: usize,
    },
    PracticeTransitionAggregate {
        from: String,
        to: String,
        basis: PracticeEvidenceBasis,
        count: Option<u64>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PracticeEvidenceBasis {
    WalkedPath,
    StatedFromReason,
    Unspecified,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedClaimProvenance {
    pub original_from: String,
    pub original_to: String,
    pub original_kind: RelationKind,
    pub original_explanation: String,
    pub method: GeneratedMethod,
    pub evidence: Vec<GeneratedEvidenceRef>,
}

pub(super) fn provenance_for(
    source: &str,
    target: &str,
    kind: RelationKind,
    explanation: &str,
    evidence: Option<Vec<GeneratedEvidenceRef>>,
) -> GeneratedClaimProvenance {
    let (method, evidence) = if let Some(evidence) = evidence {
        let method = if kind == RelationKind::UsedTogether {
            CATALOG_ADJACENCY_METHOD
        } else {
            CATALOG_RELATION_METHOD
        };
        (method, evidence)
    } else {
        match kind.authority() {
            RelationAuthority::Catalog => (
                CATALOG_RELATION_METHOD,
                vec![GeneratedEvidenceRef::CatalogRelation {
                    from: source.to_owned(),
                    to: target.to_owned(),
                    kind,
                }],
            ),
            RelationAuthority::Computed => (
                COMPUTED_RELATION_METHOD,
                vec![
                    GeneratedEvidenceRef::CatalogMaterial {
                        id: source.to_owned(),
                    },
                    GeneratedEvidenceRef::CatalogMaterial {
                        id: target.to_owned(),
                    },
                ],
            ),
            RelationAuthority::Evidence => (
                PRACTICE_TRANSITION_METHOD,
                vec![GeneratedEvidenceRef::PracticeTransitionAggregate {
                    from: source.to_owned(),
                    to: target.to_owned(),
                    basis: PracticeEvidenceBasis::Unspecified,
                    count: None,
                }],
            ),
        }
    };
    GeneratedClaimProvenance {
        original_from: source.to_owned(),
        original_to: target.to_owned(),
        original_kind: kind,
        original_explanation: explanation.to_owned(),
        method,
        evidence,
    }
}
