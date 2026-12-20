use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;

use periplus::{Author, Container, GraphLog, LogId, Relation, RelationClass};
use woodshedding::{chord, exercise, progression, scale};

pub const FAMILY: &str = "woodshed";
pub const CONTAINS: u16 = 0;
pub const FITS_IN_SCALE: u16 = 1;
pub const REALIZES: u16 = 2;
pub const RELATED: u16 = 3;
pub const RELATED_PREDICATE_IRI: &str = "urn:woodshed:relation:related";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CatalogKind {
    Scale,
    Chord,
    Arpeggio,
    Progression,
    Exercise,
}

impl CatalogKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Scale => "Scale",
            Self::Chord => "Chord",
            Self::Arpeggio => "Arpeggio",
            Self::Progression => "Progression",
            Self::Exercise => "Exercise",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogMaterial {
    pub id: String,
    pub name: String,
    pub kind: CatalogKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RelationAuthority {
    Catalog,
    Computed,
    Evidence,
}

const CATALOG_RELATION_METHOD: GeneratedMethod = GeneratedMethod {
    iri: "urn:woodshed:method:catalog-progression-membership",
    version: 1,
};
const CATALOG_ADJACENCY_METHOD: GeneratedMethod = GeneratedMethod {
    iri: "urn:woodshed:method:catalog-progression-adjacency",
    version: 1,
};
const COMPUTED_RELATION_METHOD: GeneratedMethod = GeneratedMethod {
    iri: "urn:woodshed:method:computed-formula-relations",
    version: 1,
};
const PRACTICE_TRANSITION_METHOD: GeneratedMethod = GeneratedMethod {
    iri: "urn:woodshed:method:practice-relation-aggregate",
    version: 1,
};
const PRACTICE_PATH_METHOD: GeneratedMethod = GeneratedMethod {
    iri: "urn:woodshed:method:practice-path-transition-aggregate",
    version: 1,
};
const PRACTICE_REASON_METHOD: GeneratedMethod = GeneratedMethod {
    iri: "urn:woodshed:method:practice-stated-source-aggregate",
    version: 1,
};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GeneratedClaimId {
    pub owner: GeneratedClaimOwner,
    pub key: String,
}

impl GeneratedClaimId {
    pub fn qualified_key(&self) -> String {
        format!("{}:{}", self.owner.as_str(), self.key)
    }

    fn new(owner: GeneratedClaimOwner, components: &[&str]) -> Self {
        let key = components
            .iter()
            .map(|component| format!("{}:{component}", component.len()))
            .collect::<String>();
        Self { owner, key }
    }

    fn for_relation(source: &str, target: &str, kind: RelationKind) -> Self {
        let owner = match kind.authority() {
            RelationAuthority::Catalog => GeneratedClaimOwner::Catalog,
            RelationAuthority::Computed => GeneratedClaimOwner::Computed,
            RelationAuthority::Evidence => GeneratedClaimOwner::Evidence,
        };
        Self::new(owner, &[kind.stable_key(), source, target])
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RelationKind {
    ContainsMaterial,
    AppearsIn,
    FitsInScale,
    ScaleAdmits,
    Realizes,
    RealizedBy,
    ExtendedBy,
    Extends,
    Alters,
    SharesTones,
    VoiceLeadsTo,
    ModeOf,
    ScaleNeighbor,
    UsedTogether,
    PracticedBefore,
    PracticedAfter,
}

impl RelationKind {
    fn stable_key(self) -> &'static str {
        match self {
            Self::ContainsMaterial => "contains-material",
            Self::AppearsIn => "appears-in",
            Self::FitsInScale => "fits-in-scale",
            Self::ScaleAdmits => "scale-admits",
            Self::Realizes => "realizes",
            Self::RealizedBy => "realized-by",
            Self::ExtendedBy => "extended-by",
            Self::Extends => "extends",
            Self::Alters => "alters",
            Self::SharesTones => "shares-tones",
            Self::VoiceLeadsTo => "voice-leads-to",
            Self::ModeOf => "mode-of",
            Self::ScaleNeighbor => "scale-neighbor",
            Self::UsedTogether => "used-together",
            Self::PracticedBefore => "practiced-before",
            Self::PracticedAfter => "practiced-after",
        }
    }

    pub fn predicate_iri(self) -> String {
        format!("urn:woodshed:relation:{}", self.stable_key())
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ContainsMaterial => "contains",
            Self::AppearsIn => "appears in",
            Self::FitsInScale => "fits in scale",
            Self::ScaleAdmits => "admits",
            Self::Realizes => "realizes",
            Self::RealizedBy => "realized by",
            Self::ExtendedBy => "extended by",
            Self::Extends => "extends",
            Self::Alters => "alters",
            Self::SharesTones => "shares tones",
            Self::VoiceLeadsTo => "voice-leads to",
            Self::ModeOf => "mode of",
            Self::ScaleNeighbor => "one tone apart",
            Self::UsedTogether => "used together",
            Self::PracticedBefore => "practiced before",
            Self::PracticedAfter => "practiced after",
        }
    }

    pub fn authority(self) -> RelationAuthority {
        match self {
            Self::ContainsMaterial | Self::AppearsIn | Self::UsedTogether => {
                RelationAuthority::Catalog
            },
            Self::PracticedBefore | Self::PracticedAfter => RelationAuthority::Evidence,
            _ => RelationAuthority::Computed,
        }
    }

    pub fn inverse(self) -> Self {
        match self {
            Self::ContainsMaterial => Self::AppearsIn,
            Self::AppearsIn => Self::ContainsMaterial,
            Self::FitsInScale => Self::ScaleAdmits,
            Self::ScaleAdmits => Self::FitsInScale,
            Self::Realizes => Self::RealizedBy,
            Self::RealizedBy => Self::Realizes,
            Self::ExtendedBy => Self::Extends,
            Self::Extends => Self::ExtendedBy,
            Self::PracticedBefore => Self::PracticedAfter,
            Self::PracticedAfter => Self::PracticedBefore,
            symmetric => symmetric,
        }
    }

    pub fn is_symmetric(self) -> bool {
        self.inverse() == self
    }

    pub const DETERMINISTIC: [Self; 14] = [
        Self::ContainsMaterial,
        Self::AppearsIn,
        Self::FitsInScale,
        Self::ScaleAdmits,
        Self::Realizes,
        Self::RealizedBy,
        Self::ExtendedBy,
        Self::Extends,
        Self::Alters,
        Self::SharesTones,
        Self::VoiceLeadsTo,
        Self::ModeOf,
        Self::ScaleNeighbor,
        Self::UsedTogether,
    ];
}

#[derive(Clone, Debug, PartialEq)]
pub struct MaterialRelation {
    pub claim_id: GeneratedClaimId,
    pub source: String,
    pub target: String,
    pub kind: RelationKind,
    pub weight: u16,
    pub distance: Option<f32>,
    pub shared_tones: Option<usize>,
    pub explanation: String,
    pub authority: RelationAuthority,
    pub provenance: GeneratedClaimProvenance,
}

impl MaterialRelation {
    fn new(
        source: impl Into<String>,
        target: impl Into<String>,
        kind: RelationKind,
        weight: u16,
        explanation: impl Into<String>,
    ) -> Self {
        let source = source.into();
        let target = target.into();
        let explanation = explanation.into();
        Self {
            claim_id: GeneratedClaimId::for_relation(&source, &target, kind),
            provenance: provenance_for(&source, &target, kind, &explanation, None),
            source,
            target,
            kind,
            weight,
            distance: None,
            shared_tones: None,
            explanation,
            authority: kind.authority(),
        }
    }

    fn with_claim_components(
        source: impl Into<String>,
        target: impl Into<String>,
        kind: RelationKind,
        weight: u16,
        explanation: impl Into<String>,
        reason_components: &[&str],
        evidence: Vec<GeneratedEvidenceRef>,
    ) -> Self {
        let source = source.into();
        let target = target.into();
        let mut components: Vec<&str> = vec![kind.stable_key(), source.as_str(), target.as_str()];
        components.extend_from_slice(reason_components);
        let explanation = explanation.into();
        Self {
            claim_id: GeneratedClaimId::new(GeneratedClaimOwner::Catalog, &components),
            provenance: provenance_for(&source, &target, kind, &explanation, Some(evidence)),
            source,
            target,
            kind,
            weight,
            distance: None,
            shared_tones: None,
            explanation,
            authority: kind.authority(),
        }
    }

    pub fn evidence(
        source: impl Into<String>,
        target: impl Into<String>,
        kind: RelationKind,
        weight: u16,
        explanation: impl Into<String>,
    ) -> Self {
        debug_assert_eq!(
            kind.authority(),
            RelationAuthority::Evidence,
            "an observed relation must use an evidence kind"
        );
        let mut relation = Self {
            authority: RelationAuthority::Evidence,
            ..Self::new(source, target, kind, weight, explanation)
        };
        relation.claim_id.owner = GeneratedClaimOwner::Evidence;
        relation
    }

    pub fn evidence_with_count(
        source: impl Into<String>,
        target: impl Into<String>,
        kind: RelationKind,
        weight: u16,
        explanation: impl Into<String>,
        basis: PracticeEvidenceBasis,
        count: u64,
    ) -> Self {
        let mut relation = Self::evidence(source, target, kind, weight, explanation);
        relation.provenance.method = match basis {
            PracticeEvidenceBasis::WalkedPath => PRACTICE_PATH_METHOD,
            PracticeEvidenceBasis::StatedFromReason => PRACTICE_REASON_METHOD,
            PracticeEvidenceBasis::Unspecified => PRACTICE_TRANSITION_METHOD,
        };
        relation.provenance.evidence = vec![GeneratedEvidenceRef::PracticeTransitionAggregate {
            from: relation.provenance.original_from.clone(),
            to: relation.provenance.original_to.clone(),
            basis,
            count: Some(count),
        }];
        relation
    }

    fn with_distance(mut self, distance: f32) -> Self {
        self.distance = Some(distance);
        self
    }

    fn with_shared_tones(mut self, shared: usize) -> Self {
        self.shared_tones = Some(shared);
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RelatedNeighbor {
    pub id: String,
    pub name: String,
    pub kind: CatalogKind,
    pub relations: Vec<MaterialRelation>,
    pub score: u16,
}

impl RelatedNeighbor {
    pub fn primary(&self) -> &MaterialRelation {
        &self.relations[0]
    }

    pub fn reason(&self) -> &str {
        &self.primary().explanation
    }

    pub fn kinds(&self) -> Vec<RelationKind> {
        self.relations.iter().map(|r| r.kind).collect()
    }

    pub fn explanations(&self) -> Vec<&str> {
        self.relations
            .iter()
            .map(|r| r.explanation.as_str())
            .collect()
    }
}

fn kind_of(node: &Container) -> Option<CatalogKind> {
    if node.tags.iter().any(|tag| tag == "scale") {
        Some(CatalogKind::Scale)
    } else if node.tags.iter().any(|tag| tag == "chord") {
        Some(CatalogKind::Chord)
    } else if node.tags.iter().any(|tag| tag == "arpeggio") {
        Some(CatalogKind::Arpeggio)
    } else if node.tags.iter().any(|tag| tag == "progression") {
        Some(CatalogKind::Progression)
    } else if node.tags.iter().any(|tag| tag == "exercise") {
        Some(CatalogKind::Exercise)
    } else {
        None
    }
}

pub fn material_name(id: &str) -> Option<String> {
    node_names().get(id).cloned()
}

pub fn catalog_materials() -> Vec<CatalogMaterial> {
    static MATERIALS: OnceLock<Vec<CatalogMaterial>> = OnceLock::new();
    MATERIALS
        .get_or_init(|| {
            let log = build_catalog_graph("woodshed:catalog:materials");
            let mut materials = log
                .graph()
                .nodes()
                .filter_map(|(_, node)| {
                    Some(CatalogMaterial {
                        id: node.id.clone(),
                        name: if node.title.is_empty() {
                            node.id.clone()
                        } else {
                            node.title.clone()
                        },
                        kind: kind_of(node)?,
                    })
                })
                .collect::<Vec<_>>();
            materials.sort_by(|a, b| a.id.cmp(&b.id));
            materials
        })
        .clone()
}

fn relation_index() -> &'static HashMap<String, Vec<RelatedNeighbor>> {
    static INDEX: OnceLock<HashMap<String, Vec<RelatedNeighbor>>> = OnceLock::new();
    INDEX.get_or_init(build_relation_index)
}

fn node_names() -> &'static HashMap<String, String> {
    static NAMES: OnceLock<HashMap<String, String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let log = build_catalog_graph("woodshed:catalog:names");
        log.graph()
            .nodes()
            .map(|(_, node)| {
                (
                    node.id.clone(),
                    if node.title.is_empty() {
                        node.id.clone()
                    } else {
                        node.title.clone()
                    },
                )
            })
            .collect()
    })
}

#[cfg(test)]
mod tests;

mod relations;

use relations::build_relation_index;

mod provenance;

use provenance::provenance_for;
pub use provenance::{
    GeneratedClaimOwner, GeneratedClaimProvenance, GeneratedEvidenceRef, GeneratedMethod,
    PracticeEvidenceBasis,
};

mod catalog;

use catalog::pitch_classes;
pub use catalog::{
    arpeggio_id, build_catalog_graph, chord_approach_exercise_id, chord_approach_id, chord_id,
    exercise_id, progression_id, scale_id, scale_pattern_exercise_id, scale_pattern_id,
};

mod queries;

pub use queries::{related_neighbors, relations_between};
