//! The Stage projection: one Set, as a `sceno` scene.
//!
//! Woodshed owns the musical facts and their typed relations; `sceno` owns
//! placement, footprints, representation, and routing. This module is the
//! adapter between the two, the analog of mere's `cartography` graph adapter,
//! and it is the only place in woodshed that knows the scene contract exists.
//!
//! Three properties are deliberate.
//!
//! **A staged card is an instance, not a source.** The material is interned
//! once; staging the same chord twice yields one [`SourceRef`] and two
//! [`ProjectedItem`]s. That is the contract's source-versus-instance
//! separation used as intended, and it is why a Set that drills one voicing
//! four times does not carry four copies of it.
//!
//! **Independent reasons retain independent source records.** A chord pair
//! that shares tones and voice-leads emits two [`RoutedRelation`] contributions,
//! each with its original kind and weight. Their canonical link key lets a
//! renderer draw one resting stroke while the opened reader keeps both reasons.
//!
//! **Relations here are formula-level, and therefore key-agnostic.**
//! `woodshed-graph` relates catalog formulas (`Major 7` extends `Major`
//! whatever the tonic). Staged cards carry roots, so the Stage layer is where
//! keyed relations (diatonic in, dominant of, resolves to) would eventually be
//! derived. The Set reading preserves those formula relations. The optional
//! musical context adds separate keyed shared-tone and chord-in-scale facts.

use std::collections::{BTreeMap, BTreeSet};

use sceno::{
    Footprint, InstanceId, ProjectedItem, Rect, Representation, RoutedRelation, Scene, Size2,
    SourceRef, Transform2, Vec2,
};
use scenotime::{RelationId, Revision, SceneEpoch, SceneSnapshot};
use woodshed_graph::{
    GeneratedClaimId, GeneratedClaimProvenance, MaterialRelation, RelationKind, relations_between,
};
use woodshedding::rehearsal::{Card, CardId, Material, Set};

use crate::arrangement::{GraphArrangement, arrange_graph};
use crate::harmony::KeyedCatalogRef;
use crate::settings::StageGraphReading;
use crate::stage_context::{
    StageContextOptions, StageNodeId, StageNodeKind, circle_of_fifths_context,
};

/// The adapter name every Stage source ref carries, so a viewer with no
/// woodshed access still knows which product minted the id.
pub const ADAPTER: &str = "woodshed.stage";

/// The relation kind for Set order. Namespaced because the scene's `kind` is
/// an open string shared with every other adapter.
pub const SEQUENCE_KIND: &str = "woodshed:sequence";

/// The emphasis channel practice recency rides on. `"heat"` is the name
/// mere's cartography already uses for freshness, and a host that shades by
/// heat needs no woodshed-specific code.
pub const RECENCY_CHANNEL: &str = "heat";

/// How the Stage projection is realized. Defaults render a legible lane
/// without a solver; a caller that runs one can overwrite the transforms.
#[derive(Clone, Debug)]
pub struct StageSceneOptions {
    /// Footprint stamped on each card item. The contract deleted `measure`,
    /// so the host's measured extent belongs here.
    pub card_size: Size2,
    /// The owning working Set qualifies otherwise equal local Card identities.
    pub owner_scope: Option<crate::working_sets::WorkingSetId>,
    /// Gap between card centres along the lane.
    pub spacing: f32,
    /// Per-occurrence practice recency in `0..=1`, emitted on
    /// [`RECENCY_CHANNEL`]. Supplied by the caller because this crate owns no
    /// history; the evidence layer is the consumer's.
    pub recency: BTreeMap<CardId, f32>,
    /// Which catalog relation families to draw. `None` draws every one.
    /// Filtering is a view operation: it drops projected relations and never
    /// touches Set truth.
    pub relation_kinds: Option<Vec<RelationKind>>,
    /// Whether Set order is drawn as relations.
    pub sequence: bool,
    /// Product-selected arrangement. It changes placement only; occurrence and
    /// relation identity are assigned after the arrangement is resolved.
    pub arrangement: GraphArrangement,
    /// Optional quiet keyed catalog context. It is derived from the Set and
    /// focus only; it cannot change authored cards or their sequence.
    pub context: Option<StageContextOptions>,
    /// Captured keyed subject used as the stable radial anchor for Pitch motion.
    pub pitch_motion_anchor: Option<KeyedCatalogRef>,
}

impl Default for StageSceneOptions {
    fn default() -> Self {
        Self {
            owner_scope: None,
            card_size: Size2::new(160.0, 96.0),
            spacing: 220.0,
            recency: BTreeMap::new(),
            relation_kinds: None,
            sequence: true,
            arrangement: GraphArrangement::Snake,
            context: None,
            pitch_motion_anchor: None,
        }
    }
}

/// One Set projected into the scene contract, with the occurrence identities
/// the scene itself cannot carry.
///
/// `sceno` addresses items by position ([`InstanceId`] is an index), so the
/// mapping back to [`CardId`] rides here rather than inside the scene. That
/// keeps the scene product-free while leaving a woodshed host able to answer
/// "which card did I just click".
#[derive(Clone, Debug)]
pub struct StageGraphSnapshot {
    pub snapshot: SceneSnapshot,
    /// Staged occurrence identities in Set order. Kept for existing consumers;
    /// context items are addressed through [`Self::node_of`].
    pub cards: Vec<CardId>,
    /// Product meaning per dense scene instance, including quiet context.
    pub nodes: Vec<StageSceneNode>,
    /// Relation source metadata aligned with the scene's dense relation table.
    /// Sceno owns routes; this adapter retains the exact source member that
    /// produced each route.
    pub relation_sources: Vec<StageRelationSource>,
}

/// Product meaning recovered from a generic scene item.
#[derive(Clone, Debug)]
pub struct StageSceneNode {
    pub id: StageNodeId,
    pub label: String,
    pub kind: StageNodeKind,
    pub material: Option<Material>,
    pub keyed: Option<KeyedCatalogRef>,
    pub foreground: bool,
}

/// Generic relation disclosure for a scene containing catalog context. The
/// established [`StageRelationDetail`] remains the occurrence-only Set API.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageSceneRelationDetail {
    pub reference: StageRelationRef,
    pub from: StageNodeId,
    pub to: StageNodeId,
    pub kind: String,
    pub label: String,
}

/// Exact source of one projected relation. Occurrence IDs locate a claim in
/// this Set display; they do not replace the generated claim's own identity.
#[derive(Clone, Debug, PartialEq)]
pub enum StageRelationSource {
    /// Authored Set order, independent from all catalog claims.
    SetSequence { from: CardId, to: CardId },
    /// One exact generated catalog/computed/evidence claim between two Set
    /// occurrences. `relation` retains its source-owned identity and original
    /// assertion direction even if the display route is inverse.
    Generated {
        from_occurrence: CardId,
        to_occurrence: CardId,
        relation: MaterialRelation,
    },
    /// A computed musical-context relation, keyed by its exact displayed nodes.
    Context {
        kind: String,
        from: StageNodeId,
        to: StageNodeId,
    },
}

/// Presentation identity for one displayed relation member. Visibility may
/// hide this exact member without changing the Set or generated source claim.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StageRelationIdentity {
    SetSequence {
        from: CardId,
        to: CardId,
    },
    Generated {
        claim_id: GeneratedClaimId,
        from_occurrence: CardId,
        to_occurrence: CardId,
    },
    Context {
        kind: String,
        from: StageNodeId,
        to: StageNodeId,
    },
}

impl StageRelationSource {
    pub fn identity(&self) -> StageRelationIdentity {
        match self {
            Self::SetSequence { from, to } => StageRelationIdentity::SetSequence {
                from: *from,
                to: *to,
            },
            Self::Generated {
                from_occurrence,
                to_occurrence,
                relation,
            } => StageRelationIdentity::Generated {
                claim_id: relation.claim_id.clone(),
                from_occurrence: *from_occurrence,
                to_occurrence: *to_occurrence,
            },
            Self::Context { kind, from, to } => StageRelationIdentity::Context {
                kind: kind.clone(),
                from: from.clone(),
                to: to.clone(),
            },
        }
    }

    pub fn generated_claim(&self) -> Option<(&GeneratedClaimId, &GeneratedClaimProvenance)> {
        match self {
            Self::Generated { relation, .. } => Some((&relation.claim_id, &relation.provenance)),
            Self::SetSequence { .. } | Self::Context { .. } => None,
        }
    }
}

/// Epoch-qualified item identity used by Cambium callbacks. A stale event from
/// a previous dense projection cannot name a new occupant of the same slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StageInstanceRef {
    pub epoch: SceneEpoch,
    pub instance: InstanceId,
}

/// Epoch-qualified relation identity. Cambium currently carries relation ids as
/// strings, so [`Self::key`] is the lossless adapter at that boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StageRelationRef {
    pub epoch: SceneEpoch,
    pub relation: RelationId,
}

/// Human-facing disclosure for one routed Stage relation. The route remains
/// in Scenograph; this record restores the Woodshed meaning the product UI is
/// responsible for explaining.
#[derive(Clone, Debug, PartialEq)]
pub struct StageRelationDetail {
    pub reference: StageRelationRef,
    pub identity: StageRelationIdentity,
    pub source: StageRelationSource,
    pub label: String,
    pub explanation: String,
    pub authority: &'static str,
    pub weight: u16,
}

impl StageRelationRef {
    pub fn key(self) -> String {
        format!("{}:{}", self.epoch.0, self.relation.0)
    }

    pub fn from_key(key: &str) -> Option<Self> {
        let (epoch, relation) = key.split_once(':')?;
        Some(Self {
            epoch: SceneEpoch(epoch.parse().ok()?),
            relation: RelationId(relation.parse().ok()?),
        })
    }
}

impl StageGraphSnapshot {
    pub fn epoch(&self) -> SceneEpoch {
        self.snapshot.epoch
    }

    pub fn card_of(&self, instance: InstanceId) -> Option<CardId> {
        match &self.nodes.get(instance.0 as usize)?.id {
            StageNodeId::Card(card) => Some(*card),
            StageNodeId::Catalog(_) => None,
        }
    }

    pub fn node_of(&self, instance: InstanceId) -> Option<&StageSceneNode> {
        self.nodes.get(instance.0 as usize)
    }

    pub fn card_of_ref(&self, reference: StageInstanceRef) -> Option<CardId> {
        (reference.epoch == self.epoch())
            .then(|| self.card_of(reference.instance))
            .flatten()
    }

    pub fn instance_of(&self, card: CardId) -> Option<InstanceId> {
        self.nodes
            .iter()
            .position(|node| node.id == StageNodeId::Card(card))
            .map(|i| InstanceId(i as u32))
    }

    pub fn instance_of_node(&self, node_id: &StageNodeId) -> Option<InstanceId> {
        self.nodes
            .iter()
            .position(|node| &node.id == node_id)
            .map(|i| InstanceId(i as u32))
    }

    pub fn instance_ref_of(&self, card: CardId) -> Option<StageInstanceRef> {
        Some(StageInstanceRef {
            epoch: self.epoch(),
            instance: self.instance_of(card)?,
        })
    }

    /// Exact octave-free pitch motion between two current scene instances.
    /// This query is independent of relation visibility and layout. Stale
    /// references, unresolved material, and differing tone counts are unavailable.
    pub fn pitch_motion(
        &self,
        from: StageInstanceRef,
        to: StageInstanceRef,
    ) -> Option<crate::harmony::PitchClassMotion> {
        if from.epoch != self.epoch() || to.epoch != self.epoch() {
            return None;
        }
        let left = self.node_of(from.instance)?.keyed.as_ref()?;
        let right = self.node_of(to.instance)?.keyed.as_ref()?;
        crate::harmony::compare_pitch_motion(left, right)
    }

    pub fn relation_ref(&self, relation: RelationId) -> Option<StageRelationRef> {
        self.snapshot.active_relation(relation)?;
        Some(StageRelationRef {
            epoch: self.epoch(),
            relation,
        })
    }

    pub fn relation(&self, reference: StageRelationRef) -> Option<&RoutedRelation> {
        (reference.epoch == self.epoch())
            .then(|| self.snapshot.active_relation(reference.relation))
            .flatten()
    }

    /// Exact source-qualified presentation identity for a relation in this
    /// snapshot. Generated claim identity remains independent from its Set
    /// occurrence endpoints.
    pub fn relation_identity(&self, reference: StageRelationRef) -> Option<StageRelationIdentity> {
        self.relation_source(reference)
            .map(StageRelationSource::identity)
    }

    pub fn relation_source(&self, reference: StageRelationRef) -> Option<&StageRelationSource> {
        self.relation(reference)?;
        (reference.epoch == self.epoch())
            .then(|| self.relation_sources.get(reference.relation.0 as usize))
            .flatten()
    }

    /// Explain one relation using the owning Woodshed layer. Set sequence is
    /// authored Set truth; catalog relations recover their typed reason and
    /// authority from `woodshed-graph` rather than asking the scene to carry
    /// product vocabulary.
    pub fn relation_detail(&self, reference: StageRelationRef) -> Option<StageRelationDetail> {
        let source = self.relation_source(reference)?.clone();
        let identity = source.identity();
        match &source {
            StageRelationSource::SetSequence { .. } => Some(StageRelationDetail {
                reference,
                identity,
                source,
                label: "sequence".into(),
                explanation: "Earlier card precedes later card in this Set.".into(),
                authority: "Set",
                weight: 100,
            }),
            StageRelationSource::Generated { relation, .. } => {
                let label = relation.kind.label().into();
                let explanation = relation.explanation.clone();
                let weight = relation.weight;
                let authority = match relation.authority {
                    woodshed_graph::RelationAuthority::Catalog => "Catalog",
                    woodshed_graph::RelationAuthority::Computed => "Computed",
                    woodshed_graph::RelationAuthority::Evidence => "Evidence",
                };
                Some(StageRelationDetail {
                    reference,
                    identity,
                    source,
                    label,
                    explanation,
                    authority,
                    weight,
                })
            },
            StageRelationSource::Context { .. } => {
                let detail = self.scene_relation_detail(reference)?;
                let label = detail.label;
                Some(StageRelationDetail {
                    reference,
                    identity,
                    source,
                    label: label.clone(),
                    explanation: label,
                    authority: "Computed",
                    weight: (self.relation(reference)?.weight.unwrap_or(0.0) * 100.0).round()
                        as u16,
                })
            },
        }
    }

    pub fn items(&self) -> Vec<(StageInstanceRef, &ProjectedItem)> {
        self.snapshot
            .active_items_in_order()
            .into_iter()
            .map(|(instance, item)| {
                (
                    StageInstanceRef {
                        epoch: self.epoch(),
                        instance,
                    },
                    item,
                )
            })
            .collect()
    }

    pub fn relations(&self) -> Vec<(StageRelationRef, &RoutedRelation)> {
        self.snapshot
            .tables
            .relations
            .iter()
            .enumerate()
            .filter_map(|(index, relation)| {
                Some((
                    StageRelationRef {
                        epoch: self.epoch(),
                        relation: RelationId(index as u32),
                    },
                    relation.as_ref()?,
                ))
            })
            .collect()
    }

    /// Explain a context relation whose source is a computed keyed reading.
    pub fn scene_relation_detail(
        &self,
        reference: StageRelationRef,
    ) -> Option<StageSceneRelationDetail> {
        let relation = self.relation(reference)?;
        let from = self.node_of(relation.from)?.id.clone();
        let to = self.node_of(relation.to)?.id.clone();
        let kind = relation.kind.clone().unwrap_or_else(|| "relation".into());
        let mut label = match kind.as_str() {
            "woodshed:keyed-shared-tones" => {
                let left = self.node_of(relation.from)?.keyed.as_ref()?;
                let right = self.node_of(relation.to)?.keyed.as_ref()?;
                let comparison = crate::harmony::compare_pitch_sets(left, right)?;
                let names = comparison
                    .shared
                    .iter()
                    .map(|tone| {
                        let pitch = woodshedding::pitch::Pitch::from_midi(
                            60 + i32::from(tone.value()),
                            woodshedding::pitch::Spelling::Sharps,
                        );
                        format!("{}{}", pitch.name, pitch.accidental)
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("shares tones: {names}")
            },
            "woodshed:keyed-diatonic" => "diatonic in".into(),
            "woodshed:chord-arpeggio" => "Same rooted tones, played sequentially".into(),
            "woodshed:scale-degree-pattern" => "Same scale, played as diatonic degree pairs".into(),
            "woodshed:chord-tone-approach" => {
                "Approaches this chord's tones chromatically; transient approach notes are included"
                    .into()
            },
            "woodshed:circle-of-fifths" => "roots a fifth apart".into(),
            "woodshed:tonnetz-parallel" => "Parallel: keep root and fifth; change the third".into(),
            "woodshed:tonnetz-relative" => {
                "Relative: retain two tones; move one by a whole step".into()
            },
            "woodshed:tonnetz-leading-tone" => {
                "Leading-tone exchange: retain two tones; move one by a semitone".into()
            },
            SEQUENCE_KIND => "sequence".into(),
            _ => kind.clone(),
        };
        if kind.starts_with("woodshed:tonnetz-") {
            let a = crate::tonnetz::triangle(self.node_of(relation.from)?.keyed.as_ref()?)?;
            let b = crate::tonnetz::triangle(self.node_of(relation.to)?.keyed.as_ref()?)?;
            let shared_vertices = a
                .iter()
                .filter(|a| b.iter().any(|b| a.0 == b.0 && a.1 == b.1))
                .count();
            if shared_vertices < 2 {
                label.push_str(" (wraps across map boundary)");
            }
        }
        Some(StageSceneRelationDetail {
            reference,
            from,
            to,
            kind,
            label,
        })
    }

    /// Every reason two staged occurrences are related, in display order.
    ///
    /// This is what selecting a fanned edge should show: all applicable
    /// reasons with their own authorities, rather than the one that ranked
    /// highest. Returns empty for a pair with no catalog identity on either
    /// side (a hand-drawn Path relates to nothing yet).
    pub fn reasons(&self, from: CardId, to: CardId, set: &Set) -> Vec<MaterialRelation> {
        let subject = |id: CardId| {
            set.cards
                .iter()
                .find(|card| card.id == id)
                .and_then(crate::history::catalog_id_for_card)
        };
        match (subject(from), subject(to)) {
            (Some(a), Some(b)) => relations_between(&a, &b),
            _ => Vec::new(),
        }
    }
}

/// Catalog identity includes articulation where it names a sequential form;
/// authored paths keep their occurrence identity as the source.
fn source_id(card: &Card) -> String {
    crate::history::catalog_id_for_card(card).unwrap_or_else(|| format!("path:{}", card.id.0))
}

/// A stable wire slug per relation family.
///
/// Written out rather than derived from `RelationKind::label`, because that
/// label is display text a future edit may reword, and this string crosses a
/// wire to viewers that match on it.
fn relation_slug(kind: RelationKind) -> &'static str {
    match kind {
        RelationKind::ContainsMaterial => "woodshed:contains",
        RelationKind::AppearsIn => "woodshed:appears-in",
        RelationKind::FitsInScale => "woodshed:fits-in-scale",
        RelationKind::ScaleAdmits => "woodshed:admits",
        RelationKind::Realizes => "woodshed:realizes",
        RelationKind::RealizedBy => "woodshed:realized-by",
        RelationKind::ExtendedBy => "woodshed:extended-by",
        RelationKind::Extends => "woodshed:extends",
        RelationKind::Alters => "woodshed:alters",
        RelationKind::SharesTones => "woodshed:shares-tones",
        RelationKind::VoiceLeadsTo => "woodshed:voice-leads-to",
        RelationKind::ModeOf => "woodshed:mode-of",
        RelationKind::ScaleNeighbor => "woodshed:scale-neighbor",
        RelationKind::UsedTogether => "woodshed:used-together",
        RelationKind::PracticedBefore => "woodshed:practiced-before",
        RelationKind::PracticedAfter => "woodshed:practiced-after",
    }
}

/// Project a Set into the portable scene contract.
///
/// Placement is a lane along x in Set order, which is honest for material
/// whose order is authoritative and gives the scene real bounds without a
/// solver. A caller running `scenomise` may overwrite the transforms; the
/// relations and identities do not change when it does.
pub fn stage_scene(set: &Set, options: &StageSceneOptions) -> StageGraphSnapshot {
    let mut scene = Scene::new();
    let graph = set.graph();
    let mut cards = Vec::with_capacity(graph.nodes.len());
    let mut nodes = Vec::with_capacity(graph.nodes.len());
    let mut occurrence_offsets = BTreeMap::<KeyedCatalogRef, usize>::new();
    let pitch_motion = options
        .context
        .as_ref()
        .is_some_and(|c| c.reading == StageGraphReading::PitchMotion);
    // Equal materials share a cost ring. Rank their stable IDs within that
    // material, so reordering the Set preserves separate pointer targets.
    let mut motion_ordinals = BTreeMap::new();
    if pitch_motion {
        let mut ordered: Vec<_> = set
            .cards
            .iter()
            .map(|card| (KeyedCatalogRef::from_card(card), card.id))
            .collect();
        ordered.sort_unstable();
        for material in ordered.chunk_by(|left, right| left.0 == right.0) {
            for (index, (_, id)) in material.iter().enumerate() {
                motion_ordinals.insert(*id, index as u64 + 1);
            }
        }
    }
    let graph_edges = graph
        .edges
        .iter()
        .filter_map(|edge| {
            Some((
                graph.nodes.iter().position(|node| node.id == edge.from)?,
                graph.nodes.iter().position(|node| node.id == edge.to)?,
            ))
        })
        .collect::<Vec<_>>();
    let positions = arrange_graph(
        options.arrangement,
        graph.nodes.len(),
        &graph_edges,
        if graph.nodes.is_empty() {
            None
        } else {
            Some(set.cursor.min(graph.nodes.len() - 1))
        },
    );
    let span = options.spacing * (graph.nodes.len() as f32).sqrt().ceil().max(1.0);

    // Items, in Set order, one per staged occurrence.
    for node in &graph.nodes {
        let Some(card) = set.cards.iter().find(|c| c.id == node.id) else {
            continue;
        };
        let source = scene.intern_source(SourceRef::new(ADAPTER, source_id(card)));
        let channels = options
            .recency
            .get(&card.id)
            .map(|heat| vec![(RECENCY_CHANNEL.to_string(), *heat)])
            .unwrap_or_default();

        let keyed = KeyedCatalogRef::from_card(card);
        let position = if pitch_motion {
            let (x, y) = crate::pitch_motion_reading::subject_position(
                keyed.as_ref(),
                options.pitch_motion_anchor.as_ref(),
                motion_ordinals.get(&card.id).copied(),
            );
            Some(Vec2::new(x, y))
        } else if options.context.is_some() {
            keyed.as_ref().and_then(|keyed| {
                let occurrence = occurrence_offsets.entry(keyed.clone()).or_default();
                let base = context_position(
                    options.context.as_ref()?.reading,
                    keyed,
                    options.pitch_motion_anchor.as_ref(),
                )?;
                let offset = *occurrence as f32 * 18.0;
                *occurrence += 1;
                Some(Vec2::new(base.x + offset, base.y + offset))
            })
        } else {
            None
        }
        .unwrap_or_else(|| {
            Vec2::new(
                (positions[node.index].0 - 0.5) * span,
                (positions[node.index].1 - 0.5) * span,
            )
        });
        scene.items.push(ProjectedItem {
            source,
            space: Scene::WORLD,
            transform: Transform2::translation(position.x, position.y),
            footprint: Footprint::Rect {
                size: options.card_size,
            },
            representation: Representation::Card,
            layer: 0,
            visible: true,
            hit: None,
            channels,
        });
        cards.push(card.id);
        nodes.push(StageSceneNode {
            id: StageNodeId::Card(card.id),
            label: card.label.clone(),
            kind: keyed
                .as_ref()
                .map(keyed_kind)
                .unwrap_or(StageNodeKind::Card),
            material: Some(card.material.clone()),
            keyed,
            foreground: true,
        });
    }

    let instance = |id: CardId| {
        cards
            .iter()
            .position(|c| *c == id)
            .map(|i| InstanceId(i as u32))
    };
    // Set order, straight from the Set's own graph so sequence truth stays
    // woodshedding's.
    let mut relations = Vec::new();
    let mut relation_sources = Vec::new();
    if options.sequence {
        for edge in &graph.edges {
            let (Some(from), Some(to)) = (instance(edge.from), instance(edge.to)) else {
                continue;
            };
            push_relation(
                &mut relations,
                &mut relation_sources,
                RoutedRelation {
                    form: Default::default(),
                    link_key: None,
                    marks: Default::default(),
                    strength: None,
                    from,
                    to,
                    space: Scene::WORLD,
                    points: vec![item_centre(&scene, from), item_centre(&scene, to)],
                    kind: Some(SEQUENCE_KIND.to_string()),
                    weight: Some(1.0),
                },
                StageRelationSource::SetSequence {
                    from: edge.from,
                    to: edge.to,
                },
            );
        }
    }

    // One source contribution per reason and displayed pair. The typed key
    // coalesces resting strokes without dropping the other source reasons.
    for (i, from_card) in cards.iter().enumerate() {
        let Some(from_material) = set.cards.iter().find(|c| c.id == *from_card) else {
            continue;
        };
        let Some(from_id) = crate::history::catalog_id_for_card(from_material) else {
            continue;
        };
        for to_card in cards.iter().skip(i + 1) {
            let Some(to_material) = set.cards.iter().find(|c| c.id == *to_card) else {
                continue;
            };
            let Some(to_id) = crate::history::catalog_id_for_card(to_material) else {
                continue;
            };
            let (Some(from), Some(to)) = (instance(*from_card), instance(*to_card)) else {
                continue;
            };
            for relation in relations_between(&from_id, &to_id) {
                if let Some(kinds) = &options.relation_kinds {
                    if !kinds.contains(&relation.kind) {
                        continue;
                    }
                }
                push_relation(
                    &mut relations,
                    &mut relation_sources,
                    RoutedRelation {
                        form: Default::default(),
                        link_key: Some(sceno::LinkKey::new(
                            sceno::LinkStratum::Surface,
                            relation.provenance.original_from.clone(),
                            relation.provenance.original_to.clone(),
                        )),
                        marks: sceno::LinkMarks {
                            forward: relation.provenance.original_from == from_id
                                && relation.provenance.original_to == to_id,
                            reverse: relation.provenance.original_from == to_id
                                && relation.provenance.original_to == from_id,
                            opposed: false,
                        },
                        strength: Some(1.0),
                        from,
                        to,
                        space: Scene::WORLD,
                        points: vec![item_centre(&scene, from), item_centre(&scene, to)],
                        kind: Some(relation_slug(relation.kind).to_string()),
                        weight: Some(f32::from(relation.weight) / 100.0),
                    },
                    StageRelationSource::Generated {
                        from_occurrence: *from_card,
                        to_occurrence: *to_card,
                        relation,
                    },
                );
            }
        }
    }

    // Quiet context is a separate keyed reading. Its positions derive from
    // tonic slots on a fixed circle around the current focus, rather than from
    // the number of disclosed nodes, so expanding breadth cannot renormalize
    // material already on screen.
    if let Some(context_options) = &options.context {
        let focused = context_options
            .focus
            .as_ref()
            .and_then(|focus| match focus {
                StageNodeId::Card(card) => set
                    .card(*card)
                    .and_then(KeyedCatalogRef::from_card)
                    .map(|keyed| (StageNodeId::Card(*card), keyed)),
                StageNodeId::Catalog(keyed) => Some((focus.clone(), keyed.clone())),
            })
            .or_else(|| {
                set.cursor_id().and_then(|card| {
                    set.card(card)
                        .and_then(KeyedCatalogRef::from_card)
                        .map(|keyed| (StageNodeId::Card(card), keyed))
                })
            })
            .or_else(|| {
                options
                    .pitch_motion_anchor
                    .clone()
                    .map(|keyed| (StageNodeId::Catalog(keyed.clone()), keyed))
            });
        if let Some((focus_id, focus_keyed)) = focused {
            let omitted = nodes
                .iter()
                .filter_map(|node| node.keyed.clone())
                .collect::<BTreeSet<_>>();
            let query = match context_options.reading {
                StageGraphReading::Tonnetz => crate::tonnetz::context,
                StageGraphReading::PitchMotion => crate::pitch_motion_reading::context,
                _ => circle_of_fifths_context,
            };
            let mut context = query(
                &focus_keyed,
                context_options.node_limit,
                &omitted,
                &context_options.retained,
            );
            crate::stage_context::disclose_chord_arpeggio(
                &mut context,
                &focus_keyed,
                context_options.node_limit,
                &omitted,
                &context_options.retained,
            );
            crate::stage_context::disclose_scale_patterns(
                &mut context,
                &focus_keyed,
                context_options.node_limit,
                &omitted,
                &context_options.retained,
            );
            crate::stage_context::disclose_chord_approaches(
                &mut context,
                &focus_keyed,
                context_options.node_limit,
                &omitted,
                &context_options.retained,
            );
            // Disclosed sequential forms survive focus changes just like other
            // retained catalog subjects; their chord-relative positions are stable.
            for retained in &context_options.retained {
                if let Some(Material::ChordApproach { name, root, .. }) = retained.to_material() {
                    let target = KeyedCatalogRef {
                        formula_id: woodshed_graph::chord_id(&name),
                        root,
                    };
                    if target != focus_keyed {
                        crate::stage_context::disclose_chord_approaches(
                            &mut context,
                            &target,
                            context_options.node_limit,
                            &omitted,
                            &context_options.retained,
                        );
                    }
                }
                if let Some(pattern) = retained
                    .to_material()
                    .filter(|material| matches!(material, Material::ScalePattern { .. }))
                {
                    if let Material::ScalePattern { name, root, .. } = pattern {
                        let scale = KeyedCatalogRef {
                            formula_id: woodshed_graph::scale_id(&name),
                            root,
                        };
                        if scale != focus_keyed {
                            crate::stage_context::disclose_scale_patterns(
                                &mut context,
                                &scale,
                                context_options.node_limit,
                                &omitted,
                                &context_options.retained,
                            );
                        }
                    }
                }
                if let Some(name) = retained.formula_id.strip_prefix("arpeggio:") {
                    let chord = KeyedCatalogRef {
                        formula_id: woodshed_graph::chord_id(name),
                        root: retained.root,
                    };
                    if chord != focus_keyed {
                        crate::stage_context::disclose_chord_arpeggio(
                            &mut context,
                            &chord,
                            context_options.node_limit,
                            &omitted,
                            &context_options.retained,
                        );
                    }
                }
            }
            let mut context_instances = BTreeMap::new();
            for node in &context.nodes {
                let Some(point) = context_position(
                    context_options.reading,
                    &node.keyed,
                    options.pitch_motion_anchor.as_ref(),
                ) else {
                    continue;
                };
                let source =
                    scene.intern_source(SourceRef::new(ADAPTER, node.keyed.formula_id.clone()));
                let instance = InstanceId(scene.items.len() as u32);
                scene.items.push(ProjectedItem {
                    source,
                    space: Scene::WORLD,
                    transform: Transform2::translation(point.x, point.y),
                    footprint: Footprint::Rect {
                        size: options.card_size,
                    },
                    representation: Representation::Card,
                    layer: -1,
                    visible: true,
                    hit: None,
                    channels: Vec::new(),
                });
                context_instances.insert(node.id.clone(), instance);
                nodes.push(StageSceneNode {
                    id: node.id.clone(),
                    label: node.label.clone(),
                    kind: node.kind,
                    material: node.keyed.to_material(),
                    keyed: Some(node.keyed.clone()),
                    foreground: false,
                });
            }
            for relation in context.relations {
                let from_id = if relation.from == StageNodeId::Catalog(focus_keyed.clone()) {
                    &focus_id
                } else {
                    &relation.from
                };
                let to_id = if relation.to == StageNodeId::Catalog(focus_keyed.clone()) {
                    &focus_id
                } else {
                    &relation.to
                };
                let from = instance_of_node_id(&nodes, from_id)
                    .or_else(|| context_instances.get(from_id).copied());
                let to = instance_of_node_id(&nodes, to_id)
                    .or_else(|| context_instances.get(to_id).copied());
                let (Some(from), Some(to)) = (from, to) else {
                    continue;
                };
                let route = RoutedRelation {
                    form: Default::default(),
                    link_key: None,
                    marks: Default::default(),
                    strength: None,
                    from,
                    to,
                    space: Scene::WORLD,
                    points: vec![item_centre(&scene, from), item_centre(&scene, to)],
                    kind: Some(relation.kind.slug().to_string()),
                    weight: Some((relation.shared_tones.max(1) as f32 / 12.0).min(1.0)),
                };
                push_relation(
                    &mut relations,
                    &mut relation_sources,
                    route,
                    StageRelationSource::Context {
                        kind: relation.kind.slug().to_string(),
                        from: relation.from,
                        to: relation.to,
                    },
                );
            }
        }
    }
    // Keyed relations are a reading over every displayed keyed realization,
    // including non-focused staged cards. Formula relations above remain
    // intact; this adds only the tonic-aware facts and deduplicates the routes
    // already emitted by the bounded context builder.
    if options.context.is_some() {
        let mut seen = BTreeSet::new();
        for route in &relations {
            if let Some(kind) = route.kind.as_deref().filter(|kind| {
                kind.starts_with("woodshed:keyed-")
                    || *kind == "woodshed:circle-of-fifths"
                    || *kind == "woodshed:chord-arpeggio"
                    || *kind == "woodshed:scale-degree-pattern"
                    || *kind == "woodshed:chord-tone-approach"
            }) {
                if let (Some(from), Some(to)) = (
                    nodes.get(route.from.0 as usize),
                    nodes.get(route.to.0 as usize),
                ) {
                    let (from, to) = if kind == "woodshed:keyed-shared-tones"
                        || kind == "woodshed:circle-of-fifths"
                    {
                        canonical_endpoints(from.id.clone(), to.id.clone())
                    } else {
                        (from.id.clone(), to.id.clone())
                    };
                    seen.insert((from, to, kind.to_string()));
                }
            }
        }
        for left_index in 0..nodes.len() {
            for right_index in (left_index + 1)..nodes.len() {
                let (Some(left), Some(right)) = (
                    nodes[left_index].keyed.as_ref(),
                    nodes[right_index].keyed.as_ref(),
                ) else {
                    continue;
                };
                let (Some(left_set), Some(right_set)) =
                    (left.pitch_classes(), right.pitch_classes())
                else {
                    continue;
                };
                let sequential_pair = if left.root == right.root {
                    match (
                        left.formula_id.strip_prefix("chord:"),
                        left.formula_id.strip_prefix("arpeggio:"),
                        right.formula_id.strip_prefix("chord:"),
                        right.formula_id.strip_prefix("arpeggio:"),
                    ) {
                        (Some(chord), _, _, Some(arp)) if chord == arp => {
                            Some((left_index, right_index))
                        },
                        (_, Some(arp), Some(chord), _) if chord == arp => {
                            Some((right_index, left_index))
                        },
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some((chord, arp)) = sequential_pair {
                    let kind = "woodshed:chord-arpeggio";
                    if seen.insert((nodes[chord].id.clone(), nodes[arp].id.clone(), kind.into())) {
                        let route = RoutedRelation {
                            form: Default::default(),
                            link_key: None,
                            marks: Default::default(),
                            strength: None,
                            from: InstanceId(chord as u32),
                            to: InstanceId(arp as u32),
                            space: Scene::WORLD,
                            points: vec![
                                item_centre(&scene, InstanceId(chord as u32)),
                                item_centre(&scene, InstanceId(arp as u32)),
                            ],
                            kind: Some(kind.into()),
                            weight: Some(1.0),
                        };
                        let source = context_source(&nodes, &route);
                        push_relation(&mut relations, &mut relation_sources, route, source);
                    }
                }
                let degree_pair = if left.root == right.root {
                    let underlying = |subject: &KeyedCatalogRef| match subject.to_material() {
                        Some(Material::ScalePattern { name, .. }) => Some(name),
                        _ => None,
                    };
                    match (
                        left.formula_id.strip_prefix("scale:"),
                        underlying(left),
                        right.formula_id.strip_prefix("scale:"),
                        underlying(right),
                    ) {
                        (Some(scale), _, _, Some(pattern_scale)) if scale == pattern_scale => {
                            Some((left_index, right_index))
                        },
                        (_, Some(pattern_scale), Some(scale), _) if scale == pattern_scale => {
                            Some((right_index, left_index))
                        },
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some((scale, pattern)) = degree_pair {
                    let kind = "woodshed:scale-degree-pattern";
                    if seen.insert((
                        nodes[scale].id.clone(),
                        nodes[pattern].id.clone(),
                        kind.into(),
                    )) {
                        let route = RoutedRelation {
                            form: Default::default(),
                            link_key: None,
                            marks: Default::default(),
                            strength: None,
                            from: InstanceId(scale as u32),
                            to: InstanceId(pattern as u32),
                            space: Scene::WORLD,
                            points: vec![
                                item_centre(&scene, InstanceId(scale as u32)),
                                item_centre(&scene, InstanceId(pattern as u32)),
                            ],
                            kind: Some(kind.into()),
                            weight: Some(1.0),
                        };
                        let source = context_source(&nodes, &route);
                        push_relation(&mut relations, &mut relation_sources, route, source);
                    }
                }
                let approach_pair = if left.root == right.root {
                    let underlying = |subject: &KeyedCatalogRef| match subject.to_material() {
                        Some(Material::ChordApproach { name, .. }) => Some(name),
                        _ => None,
                    };
                    match (
                        left.formula_id.strip_prefix("chord:"),
                        underlying(left),
                        right.formula_id.strip_prefix("chord:"),
                        underlying(right),
                    ) {
                        (Some(chord), _, _, Some(target)) if chord == target => {
                            Some((left_index, right_index))
                        },
                        (_, Some(target), Some(chord), _) if chord == target => {
                            Some((right_index, left_index))
                        },
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some((target, approach)) = approach_pair {
                    let kind = "woodshed:chord-tone-approach";
                    if seen.insert((
                        nodes[target].id.clone(),
                        nodes[approach].id.clone(),
                        kind.into(),
                    )) {
                        let route = RoutedRelation {
                            form: Default::default(),
                            link_key: None,
                            marks: Default::default(),
                            strength: None,
                            from: InstanceId(target as u32),
                            to: InstanceId(approach as u32),
                            space: Scene::WORLD,
                            points: vec![
                                item_centre(&scene, InstanceId(target as u32)),
                                item_centre(&scene, InstanceId(approach as u32)),
                            ],
                            kind: Some(kind.into()),
                            weight: Some(1.0),
                        };
                        let source = context_source(&nodes, &route);
                        push_relation(&mut relations, &mut relation_sources, route, source);
                    }
                }
                let shared = left_set.intersection(&right_set).count();
                let from = nodes[left_index].id.clone();
                let to = nodes[right_index].id.clone();
                let append = |relations: &mut Vec<RoutedRelation>,
                              sources: &mut Vec<StageRelationSource>,
                              kind: &str,
                              weight: f32| {
                    let route = RoutedRelation {
                        form: Default::default(),
                        link_key: None,
                        marks: Default::default(),
                        strength: None,
                        from: InstanceId(left_index as u32),
                        to: InstanceId(right_index as u32),
                        space: Scene::WORLD,
                        points: vec![
                            item_centre(&scene, InstanceId(left_index as u32)),
                            item_centre(&scene, InstanceId(right_index as u32)),
                        ],
                        kind: Some(kind.to_string()),
                        weight: Some(weight),
                    };
                    let source = context_source(&nodes, &route);
                    push_relation(relations, sources, route, source);
                };
                let shared_endpoints = canonical_endpoints(from.clone(), to.clone());
                if shared > 0
                    && seen.insert((
                        shared_endpoints.0,
                        shared_endpoints.1,
                        "woodshed:keyed-shared-tones".into(),
                    ))
                {
                    append(
                        &mut relations,
                        &mut relation_sources,
                        "woodshed:keyed-shared-tones",
                        shared as f32 / 12.0,
                    );
                }
                let tonic_delta = (left.root.value() + 12 - right.root.value()) % 12;
                let fifth_endpoints = canonical_endpoints(from.clone(), to.clone());
                if options
                    .context
                    .as_ref()
                    .is_some_and(|context| context.reading == StageGraphReading::CircleOfFifths)
                    && (tonic_delta == 5 || tonic_delta == 7)
                    && seen.insert((
                        fifth_endpoints.0,
                        fifth_endpoints.1,
                        "woodshed:circle-of-fifths".into(),
                    ))
                {
                    append(
                        &mut relations,
                        &mut relation_sources,
                        "woodshed:circle-of-fifths",
                        1.0,
                    );
                }
                if options
                    .context
                    .as_ref()
                    .is_some_and(|context| context.reading == StageGraphReading::Tonnetz)
                {
                    for (neighbor, kind) in crate::tonnetz::neighbors(left) {
                        if &neighbor == right {
                            append(&mut relations, &mut relation_sources, kind, 1.0);
                        }
                    }
                }
                let (chord_index, scale_index) = match (keyed_kind(left), keyed_kind(right)) {
                    (StageNodeKind::Chord, StageNodeKind::Scale) => (left_index, right_index),
                    (StageNodeKind::Scale, StageNodeKind::Chord) => (right_index, left_index),
                    _ => continue,
                };
                let chord = nodes[chord_index]
                    .keyed
                    .as_ref()
                    .unwrap()
                    .pitch_classes()
                    .unwrap();
                let scale = nodes[scale_index]
                    .keyed
                    .as_ref()
                    .unwrap()
                    .pitch_classes()
                    .unwrap();
                let from = nodes[chord_index].id.clone();
                let to = nodes[scale_index].id.clone();
                if chord.is_subset(&scale)
                    && seen.insert((from, to, "woodshed:keyed-diatonic".into()))
                {
                    let route = RoutedRelation {
                        form: Default::default(),
                        link_key: None,
                        marks: Default::default(),
                        strength: None,
                        from: InstanceId(chord_index as u32),
                        to: InstanceId(scale_index as u32),
                        space: Scene::WORLD,
                        points: vec![
                            item_centre(&scene, InstanceId(chord_index as u32)),
                            item_centre(&scene, InstanceId(scale_index as u32)),
                        ],
                        kind: Some("woodshed:keyed-diatonic".into()),
                        weight: Some(chord.len() as f32 / 12.0),
                    };
                    let source = context_source(&nodes, &route);
                    push_relation(&mut relations, &mut relation_sources, route, source);
                }
            }
        }
    }
    let mut emitted = BTreeSet::new();
    let mut retained_relations = Vec::with_capacity(relations.len());
    let mut retained_sources = Vec::with_capacity(relation_sources.len());
    for (route, source) in relations.into_iter().zip(relation_sources) {
        let Some(kind) = route.kind.as_deref() else {
            retained_relations.push(route);
            retained_sources.push(source);
            continue;
        };
        let symmetric = matches!(
            kind,
            "woodshed:keyed-shared-tones" | "woodshed:circle-of-fifths"
        );
        if !symmetric && kind != "woodshed:keyed-diatonic" {
            retained_relations.push(route);
            retained_sources.push(source);
            continue;
        }
        let (Some(from), Some(to)) = (
            nodes.get(route.from.0 as usize),
            nodes.get(route.to.0 as usize),
        ) else {
            continue;
        };
        let (from, to) = if symmetric {
            canonical_endpoints(from.id.clone(), to.id.clone())
        } else {
            (from.id.clone(), to.id.clone())
        };
        if emitted.insert((from, to, kind.to_string())) {
            retained_relations.push(route);
            retained_sources.push(source);
        }
    }
    scene.relations = retained_relations;
    let item_bounds = if options.context.is_some() {
        Rect::new(Vec2::new(-900.0, -900.0), Size2::new(1800.0, 1800.0))
    } else {
        lane_bounds(&scene, options.card_size)
    };
    let floor_padding = 48.0;
    let floor_bounds = Rect::new(
        Vec2::new(
            item_bounds.origin.x - floor_padding,
            item_bounds.origin.y - floor_padding,
        ),
        Size2::new(
            item_bounds.size.w + floor_padding * 2.0,
            item_bounds.size.h + floor_padding * 2.0,
        ),
    );
    let floor_source = scene.intern_source(SourceRef::new(ADAPTER, "stage-floor"));
    scene.backdrops.push(sceno::Backdrop {
        source: floor_source,
        space: Scene::WORLD,
        transform: Transform2::translation(
            floor_bounds.origin.x + floor_bounds.size.w * 0.5,
            floor_bounds.origin.y + floor_bounds.size.h * 0.5,
        ),
        footprint: Footprint::Rect {
            size: floor_bounds.size,
        },
        kind: "woodshed:stage-floor".into(),
        visible: true,
        collidable: false,
    });
    scene.bounds = floor_bounds;
    let mut epoch = dense_epoch(&scene, &cards);
    if let Some(owner) = options.owner_scope {
        for byte in owner.0.to_le_bytes() {
            epoch.0 = epoch.0.wrapping_mul(0x100_0000_01b3) ^ u64::from(byte);
        }
    }
    let snapshot = SceneSnapshot::from_dense(epoch, Revision(0), scene)
        .unwrap_or_else(|error| panic!("Woodshed produced an invalid Stage scene: {error:?}"));

    StageGraphSnapshot {
        snapshot,
        cards,
        nodes,
        relation_sources: retained_sources,
    }
}

fn keyed_kind(keyed: &KeyedCatalogRef) -> StageNodeKind {
    if keyed.formula_id.starts_with("chord-approach:") {
        StageNodeKind::ChordApproach
    } else if keyed.formula_id.starts_with("scale-pattern:") {
        StageNodeKind::ScalePattern
    } else if keyed.formula_id.starts_with("arpeggio:") {
        StageNodeKind::Arpeggio
    } else if keyed.formula_id.starts_with("scale:") {
        StageNodeKind::Scale
    } else {
        StageNodeKind::Chord
    }
}

fn canonical_endpoints(a: StageNodeId, b: StageNodeId) -> (StageNodeId, StageNodeId) {
    if a <= b { (a, b) } else { (b, a) }
}

fn instance_of_node_id(nodes: &[StageSceneNode], id: &StageNodeId) -> Option<InstanceId> {
    nodes
        .iter()
        .position(|node| &node.id == id)
        .map(|index| InstanceId(index as u32))
}

fn item_centre(scene: &Scene, instance: InstanceId) -> Vec2 {
    scene
        .items
        .get(instance.0 as usize)
        .map(|item| Vec2::new(item.transform.translate.x, item.transform.translate.y))
        .unwrap_or(Vec2::new(0.0, 0.0))
}

fn push_relation(
    relations: &mut Vec<RoutedRelation>,
    sources: &mut Vec<StageRelationSource>,
    relation: RoutedRelation,
    source: StageRelationSource,
) {
    relations.push(relation);
    sources.push(source);
}

fn context_source(nodes: &[StageSceneNode], relation: &RoutedRelation) -> StageRelationSource {
    let from = nodes
        .get(relation.from.0 as usize)
        .map(|node| node.id.clone())
        .expect("routed relation source has a projected node");
    let to = nodes
        .get(relation.to.0 as usize)
        .map(|node| node.id.clone())
        .expect("routed relation target has a projected node");
    StageRelationSource::Context {
        kind: relation.kind.clone().unwrap_or_else(|| "relation".into()),
        from,
        to,
    }
}

/// Fixed Circle-of-Fifths slots. Relative major/minor share a tonic position:
/// A minor aligns with C major, and their distinct formula ids remain visible.
fn context_position(
    reading: StageGraphReading,
    keyed: &KeyedCatalogRef,
    pitch_motion_anchor: Option<&KeyedCatalogRef>,
) -> Option<Vec2> {
    if let Some(Material::ChordApproach {
        name,
        root,
        direction,
    }) = keyed.to_material()
    {
        let target = KeyedCatalogRef {
            formula_id: woodshed_graph::chord_id(&name),
            root,
        };
        let offset = match direction {
            woodshedding::rehearsal::ApproachDirection::Below => Vec2::new(-320.0, -300.0),
            woodshedding::rehearsal::ApproachDirection::Above => Vec2::new(320.0, -420.0),
        };
        return context_position(reading, &target, pitch_motion_anchor)
            .map(|point| Vec2::new(point.x + offset.x, point.y + offset.y));
    }
    if let Some(Material::ScalePattern {
        name,
        root,
        pattern,
    }) = keyed.to_material()
    {
        let scale = KeyedCatalogRef {
            formula_id: woodshed_graph::scale_id(&name),
            root,
        };
        let offset = match pattern {
            woodshedding::rehearsal::ScalePattern::Thirds => 180.0,
            woodshedding::rehearsal::ScalePattern::Fourths => -180.0,
        };
        return context_position(reading, &scale, pitch_motion_anchor)
            .map(|point| Vec2::new(point.x + offset, point.y - 240.0));
    }
    // A sequential realization occupies its chord's musical slot, with a
    // representation offset so the two identities remain individually selectable.
    if let Some(name) = keyed.formula_id.strip_prefix("arpeggio:") {
        let chord = KeyedCatalogRef {
            formula_id: woodshed_graph::chord_id(name),
            root: keyed.root,
        };
        return context_position(reading, &chord, pitch_motion_anchor)
            .map(|point| Vec2::new(point.x + 36.0, point.y + 36.0));
    }
    match reading {
        StageGraphReading::Tonnetz => crate::tonnetz::position(keyed).map(|(x, y)| Vec2::new(x, y)),
        StageGraphReading::CircleOfFifths => Some(circle_context_position(keyed)),
        StageGraphReading::PitchMotion => {
            let anchor = pitch_motion_anchor?;
            crate::pitch_motion_reading::position(keyed, anchor).map(|(x, y)| Vec2::new(x, y))
        },
        StageGraphReading::Set => None,
    }
}

fn circle_context_position(keyed: &KeyedCatalogRef) -> Vec2 {
    let relative_offset = if keyed.formula_id.contains("Minor") {
        3_i16
    } else {
        0
    };
    let pitch = (i16::from(keyed.root.value()) + relative_offset).rem_euclid(12) as f32;
    let fifth_steps = (pitch * 7.0).rem_euclid(12.0);
    let angle = fifth_steps / 12.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
    let radius = match keyed.formula_id.as_str() {
        "chord:Major" => 580.0,
        "chord:Minor" => 340.0,
        "scale:Major" => 820.0,
        "scale:Minor" => 460.0,
        "chord:Major 7" => 640.0,
        "chord:Dominant 7" => 700.0,
        "chord:Minor 7" => 760.0,
        _ => 820.0,
    };
    Vec2::new(angle.cos() * radius, angle.sin() * radius)
}

/// A dense projection starts a fresh, content-addressed epoch whenever any
/// table occupant or route changes. Woodshed does not emit diffs yet, so this
/// coarse lifetime is safer than reinterpreting an `InstanceId` after reorder.
fn dense_epoch(scene: &Scene, cards: &[CardId]) -> SceneEpoch {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let mut write = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    };
    for card in cards {
        write(&card.0.to_le_bytes());
    }
    for source in &scene.sources {
        write(&(source.adapter.len() as u64).to_le_bytes());
        write(source.adapter.as_bytes());
        write(&(source.id.len() as u64).to_le_bytes());
        write(source.id.as_bytes());
    }
    for item in &scene.items {
        write(&item.source.0.to_le_bytes());
        write(&item.transform.translate.x.to_bits().to_le_bytes());
        write(&item.transform.translate.y.to_bits().to_le_bytes());
        write(&item.transform.scale.to_bits().to_le_bytes());
        write(&item.transform.rotate.to_bits().to_le_bytes());
        if let Footprint::Rect { size } = &item.footprint {
            write(&size.w.to_bits().to_le_bytes());
            write(&size.h.to_bits().to_le_bytes());
        }
        for (channel, value) in &item.channels {
            write(&(channel.len() as u64).to_le_bytes());
            write(channel.as_bytes());
            write(&value.to_bits().to_le_bytes());
        }
    }
    for backdrop in &scene.backdrops {
        write(&backdrop.source.0.to_le_bytes());
        write(&backdrop.space.0.to_le_bytes());
        write(&backdrop.transform.translate.x.to_bits().to_le_bytes());
        write(&backdrop.transform.translate.y.to_bits().to_le_bytes());
        write(&backdrop.transform.scale.to_bits().to_le_bytes());
        write(&backdrop.transform.rotate.to_bits().to_le_bytes());
        write(&(backdrop.kind.len() as u64).to_le_bytes());
        write(backdrop.kind.as_bytes());
        write(&[backdrop.visible.into(), backdrop.collidable.into()]);
        if let Footprint::Rect { size } = &backdrop.footprint {
            write(&size.w.to_bits().to_le_bytes());
            write(&size.h.to_bits().to_le_bytes());
        }
    }
    for relation in &scene.relations {
        write(&relation.from.0.to_le_bytes());
        write(&relation.to.0.to_le_bytes());
        write(&relation.space.0.to_le_bytes());
        if let Some(kind) = &relation.kind {
            write(&(kind.len() as u64).to_le_bytes());
            write(kind.as_bytes());
        }
        if let Some(weight) = relation.weight {
            write(&weight.to_bits().to_le_bytes());
        }
        for point in &relation.points {
            write(&point.x.to_bits().to_le_bytes());
            write(&point.y.to_bits().to_le_bytes());
        }
    }
    SceneEpoch(hash.max(1))
}

/// World bounds covering every placed card.
fn lane_bounds(scene: &Scene, card: Size2) -> Rect {
    let mut bounds: Option<Rect> = None;
    for item in &scene.items {
        let origin = Vec2::new(
            item.transform.translate.x - card.w * 0.5,
            item.transform.translate.y - card.h * 0.5,
        );
        let rect = Rect::new(origin, card);
        bounds = Some(match bounds {
            Some(acc) => acc.union(rect),
            None => rect,
        });
    }
    bounds.unwrap_or(Rect::new(Vec2::new(0.0, 0.0), Size2::new(0.0, 0.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use woodshedding::pitch::PitchClass;
    use woodshedding::rehearsal::{Card, LoopMode, Setting, Timing, Touch};

    #[test]
    fn equal_local_sets_have_distinct_owner_qualified_scene_epochs() {
        let mut set = Set::default();
        set.push(crate::StageState::new().card_from_lens().unwrap());
        let first = stage_scene(
            &set,
            &StageSceneOptions {
                owner_scope: Some(crate::working_sets::WorkingSetId(1)),
                ..Default::default()
            },
        );
        let second = stage_scene(
            &set,
            &StageSceneOptions {
                owner_scope: Some(crate::working_sets::WorkingSetId(2)),
                ..Default::default()
            },
        );
        assert_eq!(
            first.nodes.iter().map(|node| &node.id).collect::<Vec<_>>(),
            second.nodes.iter().map(|node| &node.id).collect::<Vec<_>>()
        );
        assert_ne!(first.snapshot.epoch, second.snapshot.epoch);
    }

    #[test]
    fn chromatic_approach_satellites_are_distinct_and_staged_targets_keep_typed_relations() {
        let base = KeyedCatalogRef {
            formula_id: "chord:Major 7".into(),
            root: PitchClass::new(0),
        };
        let mut set = Set::default();
        set.push(base.to_card().unwrap());
        let target = set.cards[0].id;
        let options = StageSceneOptions {
            context: Some(StageContextOptions {
                reading: StageGraphReading::CircleOfFifths,
                node_limit: 24,
                focus: Some(StageNodeId::Card(target)),
                ..Default::default()
            }),
            ..Default::default()
        };
        let snapshot = stage_scene(&set, &options);
        let origin = context_position(StageGraphReading::CircleOfFifths, &base, None).unwrap();
        let recipes = snapshot
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.kind == StageNodeKind::ChordApproach)
            .collect::<Vec<_>>();
        assert_eq!(recipes.len(), 2);
        for (index, node) in recipes {
            let item = snapshot.snapshot.tables.items[index].as_ref().unwrap();
            assert!((item.transform.translate.x - origin.x).abs() >= 320.0);
            let direction = match node.material.as_ref().unwrap() {
                Material::ChordApproach { direction, .. } => direction,
                _ => unreachable!(),
            };
            let expected_y = match direction {
                woodshedding::rehearsal::ApproachDirection::Below => -300.0,
                woodshedding::rehearsal::ApproachDirection::Above => -420.0,
            };
            assert_eq!(item.transform.translate.y - origin.y, expected_y);
            assert!(
                snapshot
                    .relations()
                    .iter()
                    .any(|(_, route)| route.from == InstanceId(0)
                        && route.to == InstanceId(index as u32)
                        && route.kind.as_deref() == Some("woodshed:chord-tone-approach"))
            );
            set.push(node.keyed.as_ref().unwrap().to_card().unwrap());
        }
        let staged = stage_scene(&set, &options);
        for recipe in &set.cards[1..] {
            assert!(staged.relations().iter().any(|(_, route)| route.from
                == staged.instance_of(target).unwrap()
                && route.to == staged.instance_of(recipe.id).unwrap()
                && route.kind.as_deref() == Some("woodshed:chord-tone-approach")));
        }
    }

    fn card(label: &str, material: Material) -> Card {
        Card {
            id: CardId::UNASSIGNED,
            label: label.to_string(),
            material,
            setting: Setting::default(),
            touch: Touch::default(),
            timing: Timing::default(),
            from: None,
            guitar_setup: None,
        }
    }

    #[test]
    fn ambient_patterns_have_separate_stable_slots_and_occurrence_relations() {
        let base = KeyedCatalogRef {
            formula_id: "scale:Major".into(),
            root: PitchClass::new(0),
        };
        let mut set = Set::default();
        set.push(card("C Major", base.to_material().unwrap()));
        let source = set.cards[0].id;
        let options = StageSceneOptions {
            context: Some(StageContextOptions {
                reading: StageGraphReading::CircleOfFifths,
                node_limit: 24,
                focus: Some(StageNodeId::Card(source)),
                ..Default::default()
            }),
            ..Default::default()
        };
        let snapshot = stage_scene(&set, &options);
        let base_position =
            context_position(StageGraphReading::CircleOfFifths, &base, None).unwrap();
        let patterns = snapshot
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.kind == StageNodeKind::ScalePattern)
            .collect::<Vec<_>>();
        assert_eq!(patterns.len(), 2);
        for (index, node) in patterns {
            let item = snapshot.snapshot.tables.items[index].as_ref().unwrap();
            let position = Vec2::new(item.transform.translate.x, item.transform.translate.y);
            assert!((position.x - base_position.x).abs() >= 140.0);
            assert!(
                position.y <= base_position.y - 140.0,
                "recipe labels need their own row above the source"
            );
            assert!(
                snapshot
                    .relations()
                    .iter()
                    .any(|(_, route)| route.from == InstanceId(0)
                        && route.to == InstanceId(index as u32)
                        && route.kind.as_deref() == Some("woodshed:scale-degree-pattern"))
            );
            let pattern = node.keyed.as_ref().unwrap().to_card().unwrap();
            set.push(pattern);
        }
        let staged = stage_scene(&set, &options);
        assert_eq!(
            staged
                .nodes
                .iter()
                .filter(|node| node.kind == StageNodeKind::ScalePattern && node.foreground)
                .count(),
            2
        );
        for id in [set.cards[1].id, set.cards[2].id] {
            let source_instance = staged.instance_of(source).unwrap();
            let target_instance = staged.instance_of(id).unwrap();
            assert!(
                staged
                    .relations()
                    .iter()
                    .any(|(_, route)| route.from == source_instance
                        && route.to == target_instance
                        && route.kind.as_deref() == Some("woodshed:scale-degree-pattern"))
            );
        }
    }

    fn chord(name: &str) -> Material {
        Material::Chord {
            name: name.to_string(),
            root: PitchClass::new(0),
        }
    }

    fn set_of(materials: &[(&str, Material)]) -> Set {
        Set::from_cards(
            materials.iter().map(|(l, m)| card(l, m.clone())),
            LoopMode::Off,
        )
    }

    fn item_source_count(snapshot: &StageGraphSnapshot) -> usize {
        snapshot
            .snapshot
            .tables
            .items
            .iter()
            .flatten()
            .map(|item| item.source)
            .collect::<std::collections::HashSet<_>>()
            .len()
    }

    #[test]
    fn pitch_motion_is_available_without_edges_and_rejects_stale_instances() {
        let set = set_of(&[
            ("C", chord("Major")),
            (
                "Em",
                Material::Chord {
                    name: "Minor".into(),
                    root: woodshedding::pitch::PitchClass::new(4),
                },
            ),
            ("Cmaj7", chord("Major 7")),
        ]);
        let snapshot = stage_scene(
            &set,
            &StageSceneOptions {
                sequence: false,
                relation_kinds: Some(Vec::new()),
                ..Default::default()
            },
        );
        assert!(snapshot.relations().is_empty());
        let from = snapshot.instance_ref_of(set.cards[0].id).unwrap();
        let to = snapshot.instance_ref_of(set.cards[1].id).unwrap();
        let motion = snapshot.pitch_motion(from, to).unwrap();
        assert_eq!(motion.total_semitones, 1);
        assert_eq!(motion.moves[0].from.value(), 0);
        assert_eq!(motion.moves[0].to.value(), 11);
        assert!(
            snapshot
                .pitch_motion(from, snapshot.instance_ref_of(set.cards[2].id).unwrap())
                .is_none()
        );
        let stale = StageInstanceRef {
            epoch: SceneEpoch(snapshot.epoch().0.wrapping_add(1)),
            ..from
        };
        assert!(snapshot.pitch_motion(stale, to).is_none());
    }

    #[test]
    fn each_staged_occurrence_is_its_own_instance() {
        let set = set_of(&[("one", chord("Major")), ("two", chord("Major"))]);
        let snapshot = stage_scene(&set, &StageSceneOptions::default());

        assert_eq!(
            snapshot.snapshot.active_item_count(),
            2,
            "two occurrences, two items"
        );
        assert_eq!(
            item_source_count(&snapshot),
            1,
            "one material, interned once; the Stage floor is a backdrop source"
        );
        assert_eq!(
            snapshot.snapshot.active_item(InstanceId(0)).unwrap().source,
            snapshot.snapshot.active_item(InstanceId(1)).unwrap().source,
            "both instances point at the same source"
        );
        assert_ne!(
            snapshot.cards[0], snapshot.cards[1],
            "occurrence identities stay distinct"
        );
    }

    #[test]
    fn changed_source_content_starts_a_fresh_dense_epoch() {
        let mut set = set_of(&[("one", chord("Major"))]);
        let before = stage_scene(&set, &StageSceneOptions::default());
        set.cards[0].material = chord("Minor");
        let after = stage_scene(&set, &StageSceneOptions::default());

        assert_ne!(before.epoch(), after.epoch());
        assert_eq!(before.snapshot.revision, Revision(0));
        assert_eq!(after.snapshot.revision, Revision(0));
    }

    #[test]
    fn set_order_is_drawn_and_can_be_withheld() {
        let set = set_of(&[
            ("one", chord("Major")),
            ("two", chord("Minor")),
            ("three", chord("Major 7")),
        ]);
        let with = stage_scene(&set, &StageSceneOptions::default());
        let sequence = |s: &StageGraphSnapshot| {
            s.snapshot
                .tables
                .relations
                .iter()
                .flatten()
                .filter(|r| r.kind.as_deref() == Some(SEQUENCE_KIND))
                .count()
        };
        assert_eq!(sequence(&with), 2, "three cards, two Next edges");

        let without = stage_scene(
            &set,
            &StageSceneOptions {
                sequence: false,
                ..Default::default()
            },
        );
        assert_eq!(sequence(&without), 0);
        assert_eq!(
            without.snapshot.active_item_count(),
            3,
            "withholding a relation family never drops items"
        );
    }

    #[test]
    fn independent_reasons_keep_one_link_key_in_the_scene() {
        // Major and Major 7 both share tones and stand in an extension
        // relation, which is the multi-reason case the contract exists to
        // carry without a channel map.
        let set = set_of(&[("plain", chord("Major")), ("seventh", chord("Major 7"))]);
        let snapshot = stage_scene(&set, &StageSceneOptions::default());

        let catalog: Vec<&RoutedRelation> = snapshot
            .snapshot
            .tables
            .relations
            .iter()
            .flatten()
            .filter(|r| r.kind.as_deref() != Some(SEQUENCE_KIND))
            .collect();
        assert!(
            catalog.len() > 1,
            "expected independent source contributions, got {:?}",
            catalog.iter().map(|r| &r.kind).collect::<Vec<_>>()
        );

        let kinds: Vec<&str> = catalog.iter().filter_map(|r| r.kind.as_deref()).collect();
        let unique = kinds.iter().collect::<std::collections::BTreeSet<_>>();
        assert_eq!(
            unique.len(),
            kinds.len(),
            "each reason appears once, not deduped to the best one"
        );
        assert!(catalog.iter().all(|r| r.from != r.to), "no self-relations");
        let expected_key = sceno::LinkKey::new(
            sceno::LinkStratum::Surface,
            crate::history::catalog_id_for_card(&set.cards[0]).unwrap(),
            crate::history::catalog_id_for_card(&set.cards[1]).unwrap(),
        );
        assert!(
            catalog
                .iter()
                .all(|route| route.link_key.as_ref() == Some(&expected_key)),
            "independent reasons carry one canonical source key through routing"
        );
        assert!(
            catalog
                .iter()
                .all(|route| route.marks.forward ^ route.marks.reverse),
            "each source reason preserves one original direction in this appearance"
        );
        assert!(
            catalog.iter().all(|route| route.strength == Some(1.0)),
            "each reason contributes once before rendering aggregates the link"
        );
    }

    #[test]
    fn selecting_a_pair_exposes_every_reason_with_its_authority() {
        let set = set_of(&[("plain", chord("Major")), ("seventh", chord("Major 7"))]);
        let snapshot = stage_scene(&set, &StageSceneOptions::default());
        let reasons = snapshot.reasons(snapshot.cards[0], snapshot.cards[1], &set);

        assert!(
            reasons.len() > 1,
            "all source reasons are readable from the pair"
        );
        assert!(
            reasons.iter().all(|r| !r.explanation.is_empty()),
            "every reason explains itself in the player's words"
        );
    }

    #[test]
    fn relation_inventory_identities_survive_dense_scene_epochs() {
        let set = set_of(&[("plain", chord("Major")), ("seventh", chord("Major 7"))]);
        let snake = stage_scene(&set, &StageSceneOptions::default());
        let circle = stage_scene(
            &set,
            &StageSceneOptions {
                arrangement: GraphArrangement::Circle,
                ..StageSceneOptions::default()
            },
        );
        assert_ne!(snake.epoch(), circle.epoch());

        let details = |snapshot: &StageGraphSnapshot| {
            snapshot
                .relations()
                .into_iter()
                .map(|(reference, _)| snapshot.relation_detail(reference).unwrap())
                .collect::<Vec<_>>()
        };
        let snake_details = details(&snake);
        let circle_details = details(&circle);
        assert_eq!(
            snake_details
                .iter()
                .map(|detail| detail.identity.clone())
                .collect::<Vec<_>>(),
            circle_details
                .iter()
                .map(|detail| detail.identity.clone())
                .collect::<Vec<_>>(),
            "view-local visibility keys do not inherit dense table identity"
        );
        assert!(snake_details.iter().all(|detail| {
            !detail.label.is_empty()
                && !detail.explanation.is_empty()
                && !detail.authority.is_empty()
                && detail.weight > 0
        }));
        assert!(snake_details.iter().any(|detail| {
            detail.authority == "Set"
                && matches!(&detail.identity, StageRelationIdentity::SetSequence { .. })
        }));
    }

    #[test]
    fn stage_projection_preserves_duplicate_same_kind_claims_and_inverse_source_identity() {
        let forward_set = set_of(&[("minor", chord("Minor")), ("major", chord("Major"))]);
        let forward = stage_scene(&forward_set, &StageSceneOptions::default());
        let forward_claims = forward
            .relations()
            .into_iter()
            .filter_map(|(reference, route)| {
                (route.kind.as_deref() == Some("woodshed:used-together"))
                    .then(|| forward.relation_detail(reference).unwrap())
            })
            .collect::<Vec<_>>();
        assert!(
            forward_claims.len() >= 2,
            "the same pair has multiple independent UsedTogether reasons"
        );
        let claim_ids = forward_claims
            .iter()
            .filter_map(|detail| detail.source.generated_claim().map(|(id, _)| id.clone()))
            .collect::<BTreeSet<_>>();
        assert_eq!(claim_ids.len(), forward_claims.len());
        let mut evidence_identities = BTreeSet::new();
        let mut progression_sources = BTreeSet::new();
        let mut source_by_claim = BTreeMap::new();
        for detail in &forward_claims {
            let (claim_id, provenance) = detail.source.generated_claim().unwrap();
            let [
                woodshed_graph::GeneratedEvidenceRef::ProgressionAdjacency {
                    progression_id,
                    left_role_ordinal,
                    right_role_ordinal,
                },
            ] = provenance.evidence.as_slice()
            else {
                panic!("each catalog adjacency has one exact progression reason");
            };
            progression_sources.insert(progression_id.clone());
            assert!(
                evidence_identities.insert((
                    provenance.original_from.clone(),
                    provenance.original_to.clone(),
                    progression_id.clone(),
                    *left_role_ordinal,
                    *right_role_ordinal,
                )),
                "each adjacency occurrence has its own source identity"
            );
            assert!(
                (provenance.original_from == "chord:Minor"
                    && provenance.original_to == "chord:Major")
                    || (provenance.original_from == "chord:Major"
                        && provenance.original_to == "chord:Minor"),
                "both real source directions may occur in the selected pair"
            );
            source_by_claim.insert(
                claim_id.qualified_key(),
                (
                    provenance.original_from.clone(),
                    provenance.original_to.clone(),
                    provenance.evidence.clone(),
                ),
            );
            assert_eq!(
                &detail.identity,
                &StageRelationIdentity::Generated {
                    claim_id: claim_id.clone(),
                    from_occurrence: forward_set.cards[0].id,
                    to_occurrence: forward_set.cards[1].id,
                }
            );
            assert_eq!(provenance.original_kind, RelationKind::UsedTogether);
            assert_eq!(detail.authority, "Catalog");
        }
        assert_eq!(evidence_identities.len(), forward_claims.len());
        assert!(progression_sources.len() >= 2);

        let inverse_set = set_of(&[("major", chord("Major")), ("minor", chord("Minor"))]);
        let inverse = stage_scene(&inverse_set, &StageSceneOptions::default());
        let inverse_claims = inverse
            .relations()
            .into_iter()
            .filter_map(|(reference, route)| {
                (route.kind.as_deref() == Some("woodshed:used-together"))
                    .then(|| inverse.relation_detail(reference).unwrap())
            })
            .collect::<Vec<_>>();
        let inverse_ids = inverse_claims
            .iter()
            .filter_map(|detail| detail.source.generated_claim().map(|(id, _)| id.clone()))
            .collect::<BTreeSet<_>>();
        assert_eq!(
            claim_ids, inverse_ids,
            "inverse display keeps source claim IDs"
        );
        let inverse_source_by_claim = inverse_claims
            .iter()
            .filter_map(|detail| {
                let (claim_id, provenance) = detail.source.generated_claim()?;
                Some((
                    claim_id.qualified_key(),
                    (
                        provenance.original_from.clone(),
                        provenance.original_to.clone(),
                        provenance.evidence.clone(),
                    ),
                ))
            })
            .collect::<BTreeMap<_, _>>();
        assert_eq!(source_by_claim, inverse_source_by_claim);
        assert!(inverse_claims.iter().all(|detail| {
            let exact_occurrences = matches!(&detail.identity, StageRelationIdentity::Generated {
                from_occurrence,
                to_occurrence,
                ..
            } if *from_occurrence == inverse_set.cards[0].id && *to_occurrence == inverse_set.cards[1].id);
            exact_occurrences
        }));
    }

    #[test]
    fn stage_relation_identity_changes_when_the_underlying_generated_source_changes() {
        let mut set = set_of(&[("left", chord("Minor")), ("right", chord("Major"))]);
        let before = stage_scene(&set, &StageSceneOptions::default());
        let before_ids = before
            .relations()
            .into_iter()
            .filter_map(|(reference, _)| {
                let detail = before.relation_detail(reference)?;
                detail.source.generated_claim().map(|(id, _)| id.clone())
            })
            .collect::<BTreeSet<_>>();
        set.cards[1].material = chord("Dominant 7");
        let after = stage_scene(&set, &StageSceneOptions::default());
        let after_ids = after
            .relations()
            .into_iter()
            .filter_map(|(reference, _)| {
                let detail = after.relation_detail(reference)?;
                detail.source.generated_claim().map(|(id, _)| id.clone())
            })
            .collect::<BTreeSet<_>>();
        assert_ne!(before_ids, after_ids);
        assert!(
            !before_ids.is_empty(),
            "the original source pair is indexed"
        );
        assert!(before_ids.is_disjoint(&after_ids));
    }

    #[test]
    fn a_relation_filter_is_a_view_operation() {
        let set = set_of(&[("plain", chord("Major")), ("seventh", chord("Major 7"))]);
        let only_tones = stage_scene(
            &set,
            &StageSceneOptions {
                relation_kinds: Some(vec![RelationKind::SharesTones]),
                sequence: false,
                ..Default::default()
            },
        );
        assert!(
            only_tones
                .snapshot
                .tables
                .relations
                .iter()
                .flatten()
                .all(|r| r.kind.as_deref() == Some(relation_slug(RelationKind::SharesTones))),
            "only the requested family survives"
        );
        assert_eq!(
            only_tones.snapshot.active_item_count(),
            2,
            "Set truth is untouched"
        );
    }

    #[test]
    fn a_hand_drawn_path_is_placed_but_relates_to_nothing() {
        let set = set_of(&[
            (
                "drawn",
                Material::Path {
                    positions: vec![(0, 3), (1, 5)],
                    root: PitchClass::new(0),
                },
            ),
            ("chord", chord("Major")),
        ]);
        let snapshot = stage_scene(&set, &StageSceneOptions::default());

        assert_eq!(snapshot.snapshot.active_item_count(), 2);
        assert_eq!(
            item_source_count(&snapshot),
            2,
            "a path carries its own content, so the two items use two sources"
        );
        let catalog = snapshot
            .snapshot
            .tables
            .relations
            .iter()
            .flatten()
            .filter(|r| r.kind.as_deref() != Some(SEQUENCE_KIND))
            .count();
        assert_eq!(catalog, 0, "a path names no catalog formula");
    }

    #[test]
    fn circle_context_keeps_relative_pairs_and_extensions_in_distinct_slots() {
        let set = set_of(&[
            ("C major", chord("Major")),
            (
                "A minor",
                Material::Chord {
                    name: "Minor".into(),
                    root: PitchClass::new(9),
                },
            ),
        ]);
        let snapshot = stage_scene(
            &set,
            &StageSceneOptions {
                context: Some(StageContextOptions {
                    node_limit: 12,
                    ..StageContextOptions::default()
                }),
                ..StageSceneOptions::default()
            },
        );
        let positions = snapshot
            .snapshot
            .tables
            .items
            .iter()
            .flatten()
            .map(|item| {
                (
                    item.transform.translate.x.to_bits(),
                    item.transform.translate.y.to_bits(),
                )
            })
            .collect::<BTreeSet<_>>();
        assert_eq!(positions.len(), snapshot.snapshot.active_item_count());
    }

    #[test]
    fn circle_context_completes_the_twelve_major_fifth_links_through_a_staged_c() {
        let set = set_of(&[("C", chord("Major"))]);
        let snapshot = stage_scene(
            &set,
            &StageSceneOptions {
                context: Some(StageContextOptions {
                    node_limit: 36,
                    ..StageContextOptions::default()
                }),
                ..StageSceneOptions::default()
            },
        );
        let major = |instance: InstanceId| {
            snapshot
                .node_of(instance)
                .and_then(|node| node.keyed.as_ref())
                .is_some_and(|keyed| keyed.formula_id == "chord:Major")
        };
        let fifths = snapshot
            .relations()
            .into_iter()
            .filter(|(_, relation)| {
                relation.kind.as_deref() == Some("woodshed:circle-of-fifths")
                    && major(relation.from)
                    && major(relation.to)
            })
            .map(|(_, relation)| {
                canonical_endpoints(
                    snapshot.node_of(relation.from).unwrap().id.clone(),
                    snapshot.node_of(relation.to).unwrap().id.clone(),
                )
            })
            .collect::<BTreeSet<_>>();
        assert_eq!(fifths.len(), 12, "expected the complete major-key circle");
        let c = StageNodeId::Card(set.cards[0].id);
        for root in [5, 7] {
            assert!(fifths.contains(&canonical_endpoints(
                c.clone(),
                StageNodeId::Catalog(KeyedCatalogRef {
                    formula_id: "chord:Major".into(),
                    root: PitchClass::new(root),
                }),
            )));
        }
    }

    #[test]
    fn tonnetz_has_twenty_four_triads_and_thirty_six_transformations() {
        let set = set_of(&[("C", chord("Major"))]);
        let snapshot = stage_scene(
            &set,
            &StageSceneOptions {
                context: Some(StageContextOptions {
                    reading: StageGraphReading::Tonnetz,
                    node_limit: 36,
                    ..StageContextOptions::default()
                }),
                ..StageSceneOptions::default()
            },
        );
        assert_eq!(
            snapshot
                .nodes
                .iter()
                .filter(|node| node.kind == StageNodeKind::Chord)
                .count(),
            24
        );
        let arpeggio = snapshot
            .nodes
            .iter()
            .find(|node| node.kind == StageNodeKind::Arpeggio)
            .expect("the chord also discloses its sequential realization");
        assert_eq!(
            arpeggio.keyed.as_ref().unwrap().formula_id,
            "arpeggio:Major"
        );
        assert_eq!(snapshot.cards.len(), 1);
        let transformations: Vec<_> = snapshot
            .relations()
            .into_iter()
            .filter(|(_, route)| {
                route
                    .kind
                    .as_deref()
                    .is_some_and(|kind| kind.starts_with("woodshed:tonnetz-"))
            })
            .collect();
        assert_eq!(transformations.len(), 36);
        let staged = snapshot.instance_of(set.cards[0].id).unwrap();
        let incident: Vec<_> = transformations
            .iter()
            .filter(|(_, route)| route.from == staged || route.to == staged)
            .collect();
        assert_eq!(incident.len(), 3);
        for (reference, _) in incident {
            assert!(
                !snapshot
                    .scene_relation_detail(*reference)
                    .unwrap()
                    .label
                    .contains("wraps")
            );
        }
        assert!(transformations.iter().any(|(reference, _)| {
            snapshot
                .scene_relation_detail(*reference)
                .unwrap()
                .label
                .contains("wraps")
        }));
        assert!(
            !snapshot
                .relations()
                .iter()
                .any(|(_, route)| route.kind.as_deref() == Some("woodshed:circle-of-fifths"))
        );
    }

    #[test]
    fn focused_catalog_context_has_no_duplicate_symmetric_shared_tone_routes() {
        let set = set_of(&[("C", chord("Major"))]);
        let focus = KeyedCatalogRef {
            formula_id: "chord:Major".into(),
            root: PitchClass::new(2),
        };
        let snapshot = stage_scene(
            &set,
            &StageSceneOptions {
                context: Some(StageContextOptions {
                    focus: Some(StageNodeId::Catalog(focus)),
                    node_limit: 24,
                    ..StageContextOptions::default()
                }),
                ..StageSceneOptions::default()
            },
        );
        let mut keys = BTreeSet::new();
        for (_, relation) in snapshot.relations() {
            if relation.kind.as_deref() != Some("woodshed:keyed-shared-tones") {
                continue;
            }
            let from = snapshot.node_of(relation.from).unwrap().id.clone();
            let to = snapshot.node_of(relation.to).unwrap().id.clone();
            assert!(keys.insert(canonical_endpoints(from, to)));
        }
    }

    #[test]
    fn recency_rides_the_scene_rather_than_a_host_side_lookup() {
        let set = set_of(&[("one", chord("Major")), ("two", chord("Minor"))]);
        let mut recency = BTreeMap::new();
        recency.insert(set.cards[0].id, 0.75);
        let snapshot = stage_scene(
            &set,
            &StageSceneOptions {
                recency,
                ..Default::default()
            },
        );

        assert_eq!(
            snapshot
                .snapshot
                .active_item(InstanceId(0))
                .unwrap()
                .channels,
            vec![(RECENCY_CHANNEL.to_string(), 0.75)],
            "a remote viewer shades from the scene, not from woodshed's store"
        );
        assert!(
            snapshot
                .snapshot
                .active_item(InstanceId(1))
                .unwrap()
                .channels
                .is_empty()
        );
    }

    #[test]
    fn instances_and_occurrences_map_both_ways() {
        let set = set_of(&[("one", chord("Major")), ("two", chord("Minor"))]);
        let snapshot = stage_scene(&set, &StageSceneOptions::default());

        for (i, card) in snapshot.cards.iter().enumerate() {
            let instance = InstanceId(i as u32);
            assert_eq!(snapshot.card_of(instance), Some(*card));
            assert_eq!(snapshot.instance_of(*card), Some(instance));
        }
        assert_eq!(snapshot.card_of(InstanceId(99)), None);
    }

    #[test]
    fn epoch_qualifies_instance_and_relation_table_ids() {
        let set = set_of(&[("one", chord("Major")), ("two", chord("Major 7"))]);
        let first = stage_scene(&set, &StageSceneOptions::default());
        let instance = first.instance_ref_of(first.cards[0]).unwrap();
        let relation = first.relations()[0].0;
        assert_eq!(first.card_of_ref(instance), Some(first.cards[0]));
        assert!(first.relation(relation).is_some());

        let rearranged = stage_scene(
            &set,
            &StageSceneOptions {
                arrangement: GraphArrangement::Circle,
                ..StageSceneOptions::default()
            },
        );
        assert_ne!(first.epoch(), rearranged.epoch());
        assert_eq!(rearranged.card_of_ref(instance), None);
        assert!(rearranged.relation(relation).is_none());
        assert_eq!(
            StageRelationRef::from_key(&relation.key()),
            Some(relation),
            "the Cambium string seam preserves SceneEpoch and RelationId"
        );
    }

    #[test]
    fn an_empty_set_projects_an_empty_scene_not_a_broken_one() {
        let snapshot = stage_scene(&Set::default(), &StageSceneOptions::default());
        assert_eq!(snapshot.snapshot.active_item_count(), 0);
        assert!(
            snapshot
                .snapshot
                .tables
                .relations
                .iter()
                .flatten()
                .next()
                .is_none()
        );
        assert_eq!(
            snapshot.snapshot.tables.spaces.iter().flatten().count(),
            1,
            "the world space still exists"
        );
    }

    #[test]
    fn the_lane_grows_with_the_set_and_every_card_is_inside_it() {
        let set = set_of(&[
            ("one", chord("Major")),
            ("two", chord("Minor")),
            ("three", chord("Major 7")),
        ]);
        let options = StageSceneOptions::default();
        let snapshot = stage_scene(&set, &options);
        let bounds = snapshot.snapshot.tables.bounds;

        assert!(bounds.size.w >= options.spacing * 2.0);
        for item in snapshot.snapshot.tables.items.iter().flatten() {
            let x = item.transform.translate.x;
            assert!(
                x >= bounds.origin.x && x <= bounds.origin.x + bounds.size.w,
                "card at {x} fell outside the framed bounds"
            );
        }
    }
    #[test]
    fn staged_sequential_forms_keep_distinct_sources_and_occurrence_relations() {
        let mut set = set_of(&[("Cmaj7", chord("Major 7"))]);
        let source = set.cards[0].id;
        let state = crate::StageState::new();
        let first = state.stage_chord_arpeggio(&mut set, source).unwrap();
        let second = state.stage_chord_arpeggio(&mut set, source).unwrap();
        let snapshot = stage_scene(
            &set,
            &StageSceneOptions {
                context: Some(StageContextOptions::default()),
                ..Default::default()
            },
        );
        let chord_instance = snapshot.instance_of(source).unwrap();
        for occurrence in [first, second] {
            let arp_instance = snapshot.instance_of(occurrence).unwrap();
            assert!(
                snapshot
                    .relations()
                    .iter()
                    .any(|(_, route)| route.from == chord_instance
                        && route.to == arp_instance
                        && route.kind.as_deref() == Some("woodshed:chord-arpeggio"))
            );
            assert!(
                snapshot
                    .reasons(source, occurrence, &set)
                    .iter()
                    .any(|reason| reason.kind == RelationKind::RealizedBy)
            );
            assert_eq!(
                snapshot
                    .node_of(arp_instance)
                    .unwrap()
                    .keyed
                    .as_ref()
                    .unwrap()
                    .formula_id,
                "arpeggio:Major 7"
            );
        }
        let foreground = stage_scene(&set, &StageSceneOptions::default());
        assert_eq!(
            item_source_count(&foreground),
            2,
            "chord and arpeggio have distinct catalog sources, repeated arpeggios share one source"
        );
    }
}
