//! The Stage screen over live state (S2).
//!
//! Header dropdowns (tuning, root, using Cambium `select`), the lens strip
//! (Scale / Chord / Arpeggio / Progression / Exercise), a per-lens catalog
//! sidebar, and the fretboard rendered as DOM dots. The runner state is
//! [`UiState`]: the portable `woodshed_core::StageState` plus the
//! view-layer dropdown state; hosts call [`UiState::sync`] after any
//! dispatch so dropdown picks land in the core state.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use cambium::{
    AnyView, FocusEvent, FocusPhase, GenetCtx, GenetElement, GraphCanvasEvent, GraphCanvasNode,
    GraphCanvasRelation, GraphCanvasSubgraph, GraphCanvasSwatch, GraphViewport, SelectState,
    TextInput, clickable, custom_leaf, el, map_state, on_focus, select, text, text_field_typed,
};
pub use guitar::route_host_events as route_guitar_events;
pub use looper::recorder::{
    RECORDER_MOUNT, RecorderKey, dispatch as dispatch_recorder, projection as recorder_projection,
};
pub use looper::{RecorderBuffer, RecorderObservation};
use woodshed_core::arrangement::{GraphArrangement, arrange_graph};
use woodshed_core::audio::{
    AudioRequest, CalibrationStatus, TRANSPORT_MAX_BPM, TRANSPORT_MIN_BPM, TransportState,
    TunerState,
};
use woodshed_core::harmony::KeyedCatalogRef;
use woodshed_core::history::{
    EngagementKind, ObservationProvenance, PracticeHistory, catalog_id_for_card,
};
use woodshed_core::loop_plan::{LoopPlan, LoopSegmentId, LooperConfig};
use woodshed_core::mere::{MereScope, WoodshedMereSnapshot, woodshed_mere};
use woodshed_core::search::{SearchHit, search_corpus};
use woodshed_core::settings::{AppSettings, RelatedGraphScope, SettingsPage, StageGraphReading};
use woodshed_core::song::SongDoc;
use woodshed_core::stage_context::{StageNodeId, StageNodeKind};
use woodshed_core::stage_scene::{
    StageGraphSnapshot, StageInstanceRef, StageRelationIdentity, StageRelationRef,
    StageRelationSource, StageSceneOptions, stage_scene,
};
use woodshed_core::storage::{AppSection, PersistedSession};
use woodshed_core::{Lens, ROOT_NAMES, RelatedTarget, StageState, set_from_practice, tunings};
use woodshedding::rehearsal::{Card, CardId, FretWindow, Hold, MarkMode, Set, Touch};

use crate::fretboard_leaf::{BoardGeom, FRETBOARD_LEAF_KEY, Orientation};

use crate::theme::ThemeMode;
use crate::workspace::{
    WoodshedWorkspace, WorkspaceEffect, WorkspaceEvent, WorkspaceOutcome, WorkspacePanel,
};

pub mod arrangement_editor;
mod audition;
pub mod canvas_camera;
mod chord_approaches;
mod connected;
mod connected_scales;
mod context;
mod context_card;
#[cfg(test)]
mod context_tests;
mod contextual_navigation;
mod guitar;
mod instances;
mod looper;
pub mod music_editor;
mod musical_context;
pub mod note_clock;
pub mod ontology;
mod overview;
pub mod overview_atmosphere;
pub mod overview_dynamics;
pub mod overview_folds;
mod overview_presentation;
mod timing;
pub use overview_presentation::OverviewPresentation;
mod practice_clock;
pub use practice_clock::{
    PracticeCardEndReason, PracticeClockCommand, PracticeClockObservation, PracticeClockProjection,
    PracticeClockStatus,
};
pub mod relationship;
pub use overview::{
    OVERVIEW_GRAPH_LEAF_KEY, overview_snapshot, overview_source_swatch, overview_swatch,
};
pub use relationship::{RELATIONSHIP_GRAPH_LEAF_KEY, relationship_swatch};
mod audio_status;
mod comparison;
mod diagrams;
mod passages;
mod pitch_motion;
mod rehearsal;
mod related;
mod scale_patterns;
mod set_tray;
mod settings;
mod shapes;
pub mod suggestions;
mod templates;
mod tools;

pub const NEIGHBORHOOD_LEAF_KEY: u64 = 0x5753_4e42;
pub const SET_GRAPH_LEAF_KEY: u64 = 0x5753_5347;

/// How many related suggestions the graph swatch and the pane both show, so a
/// node and its row stay in lockstep.
pub const RELATED_LIMIT: usize = 6;

/// The Related graph as a Cambium swatch: the current material at the centre,
/// each suggestion a kind-coloured satellite, star edges. A node's id is the
/// suggestion's [`RelatedTarget`] (`None` = the centre), so a node links 1:1 to
/// its pane row and clicking navigates. Built once and shared by the view (which
/// renders it) and the host (which paints its leaf), the sanctioned pattern.
pub fn related_mere_snapshot(ui: &UiState) -> WoodshedMereSnapshot {
    match ui.app_settings.stage.related.graph_scope {
        RelatedGraphScope::Mere => woodshed_mere(&ui.practice_history, MereScope::Whole),
        RelatedGraphScope::Selection => {
            ui.stage
                .catalog_id()
                .map_or_else(WoodshedMereSnapshot::default, |center| {
                    woodshed_mere(
                        &ui.practice_history,
                        MereScope::Selection {
                            center: &center,
                            depth: ui.app_settings.stage.related.relation_depth,
                        },
                    )
                })
        },
    }
}

/// Generated source facts for an opened assertion pair, independent of the
/// Related canvas's current lens and depth filter. A depth-one catalog
/// neighborhood contains all source relations between the directed endpoints.
pub fn opened_claims_mere_snapshot(ui: &UiState, from: &str) -> WoodshedMereSnapshot {
    woodshed_mere(
        &ui.practice_history,
        MereScope::Selection {
            center: from,
            depth: 1,
        },
    )
}

pub fn related_swatch_from_snapshot(
    snapshot: &WoodshedMereSnapshot,
    ui: &UiState,
    expanded: bool,
) -> GraphCanvasSwatch<String, &'static str> {
    let selected = ui.stage.catalog_id();
    let projected = swatch_projection(snapshot, selected.as_deref(), if expanded { 12 } else { 7 });
    let edges = projected.edges();
    let focus = selected.as_deref().and_then(|id| projected.node_index(id));
    let positions = arrange_graph(
        ui.app_settings.stage.related.arrangement,
        projected.nodes.len(),
        &edges,
        focus,
    );
    let nodes = projected
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| GraphCanvasNode {
            id: node.id.clone(),
            kind: node.kind.label(),
            position: positions[index],
            label: node.title.clone(),
            key: Some(node.id.clone()),
        })
        .collect();
    let mut source_links = BTreeSet::new();
    for relation in &projected.relations {
        source_links.insert(scenograph::link::LinkKey::new(
            scenograph::link::LinkStratum::Surface,
            relation.provenance.original_from.clone(),
            relation.provenance.original_to.clone(),
        ));
    }
    let relations = source_links
        .into_iter()
        .map(|key| {
            let summary = related::claims_link_reading_for_pair(ui, &key.first, &key.second)
                .and_then(|pair| pair.links.into_iter().find(|link| link.key == key))
                .map(|link| link.rest_summary(&key.first, &key.second))
                .unwrap_or_default();
            GraphCanvasRelation {
                id: key.stable_id(),
                link_key: Some(key.clone()),
                marks: summary.marks,
                strength: summary.strength,
                from: key.first.clone(),
                to: key.second.clone(),
                kind: "surface-link".into(),
                label: format!(
                    "{} held assertions · {} legacy members",
                    summary.held_assertions, summary.legacy_members
                ),
                route: Vec::new(),
                visible: true,
                emphasized: ui.related_relation.as_deref() == Some(key.stable_id().as_str()),
            }
        })
        .collect();
    let (w, h) = if expanded { (300, 210) } else { (232, 120) };
    let mut swatch = GraphCanvasSwatch::new(
        NEIGHBORHOOD_LEAF_KEY,
        GraphCanvasSubgraph {
            nodes,
            edges: Vec::new(),
        },
    )
    .with_relations(relations)
    .with_size(w, h)
    .with_label(format!(
        "{} · {} of {} materials",
        match ui.app_settings.stage.related.graph_scope {
            RelatedGraphScope::Mere => "Woodshed mere",
            RelatedGraphScope::Selection => "Selection relations",
        },
        projected.nodes.len(),
        snapshot.nodes.len(),
    ))
    .with_node_labels(expanded);
    swatch.selected = selected;
    swatch.hovered = ui
        .related_hover
        .map(|target| ui.stage.related_target_id(target));
    swatch
}

/// Project the full joined snapshot into a bounded disclosure tree for a small
/// swatch. The mere retains every node and relation; this view chooses a
/// weighted spanning neighborhood so cross-links cannot turn a 300px preview
/// into an induced-graph hairball. Every relation between each disclosed
/// parent/child pair survives; the canvas draws one resting stroke and the
/// shared pair reader exposes each independent reason.
fn swatch_projection(
    snapshot: &WoodshedMereSnapshot,
    center: Option<&str>,
    node_budget: usize,
) -> WoodshedMereSnapshot {
    let Some(center) = center
        .filter(|id| snapshot.node_index(id).is_some())
        .or_else(|| snapshot.nodes.first().map(|node| node.id.as_str()))
    else {
        return WoodshedMereSnapshot::default();
    };
    let node_budget = node_budget.max(1);
    let mut chosen = vec![center.to_string()];
    let mut discovered = BTreeSet::from([center.to_string()]);
    let mut disclosure_pairs = BTreeSet::new();
    let mut queue = VecDeque::from([center.to_string()]);

    while chosen.len() < node_budget {
        let Some(current) = queue.pop_front() else {
            break;
        };
        let mut candidates = BTreeMap::<String, u16>::new();
        for relation in &snapshot.relations {
            let other = if relation.source == current {
                Some(relation.target.as_str())
            } else if relation.target == current {
                Some(relation.source.as_str())
            } else {
                None
            };
            let Some(other) = other.filter(|id| !discovered.contains(*id)) else {
                continue;
            };
            candidates
                .entry(other.to_string())
                .and_modify(|weight| *weight = (*weight).max(relation.weight))
                .or_insert(relation.weight);
        }
        let mut candidates = candidates.into_iter().collect::<Vec<_>>();
        candidates.sort_by(|(a_id, a_weight), (b_id, b_weight)| {
            b_weight.cmp(a_weight).then_with(|| a_id.cmp(b_id))
        });
        for (other, _) in candidates {
            if chosen.len() >= node_budget {
                break;
            }
            if !discovered.insert(other.clone()) {
                continue;
            }
            disclosure_pairs.insert(ordered_pair(&current, &other));
            chosen.push(other.clone());
            queue.push_back(other);
        }
    }

    let nodes = chosen
        .into_iter()
        .filter_map(|id| snapshot.nodes.iter().find(|node| node.id == id).cloned())
        .collect::<Vec<_>>();
    let relations = snapshot
        .relations
        .iter()
        .filter(|relation| {
            disclosure_pairs.contains(&ordered_pair(&relation.source, &relation.target))
        })
        .cloned()
        .collect();
    WoodshedMereSnapshot { nodes, relations }
}

fn ordered_pair(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.to_string(), b.to_string())
    } else {
        (b.to_string(), a.to_string())
    }
}

pub fn related_swatch(ui: &UiState) -> GraphCanvasSwatch<String, &'static str> {
    let snapshot = related_mere_snapshot(ui);
    let mut swatch = related_swatch_from_snapshot(&snapshot, ui, ui.related_expanded);
    swatch.viewport = ui.related_viewport;
    swatch
}

/// The current Set as a numbered, selectable graph. The ordered Set remains
/// the source document; this adapter supplies bounded layout and applies the
/// user's relation-visibility setting for the graph-canvas component.
///
/// Nodes are keyed by [`CardId`], so selection, hover, and the DOM key survive
/// reorder and removal. The visible number and the serpentine slot are read off
/// current order and change freely under it.
pub fn set_graph_snapshot(ui: &UiState) -> StageGraphSnapshot {
    let context = (ui.app_settings.stage.set_graph_reading != StageGraphReading::Set).then(|| {
        woodshed_core::stage_context::StageContextOptions {
            reading: ui.app_settings.stage.set_graph_reading,
            focus: ui.context_focus.clone().map(StageNodeId::Catalog),
            node_limit: if ui.app_settings.stage.context.enabled {
                let configured = ui.app_settings.stage.context.node_limit();
                if ui.context_focus.is_none() && ui.context_disclosed.is_empty() {
                    configured.min(16)
                } else {
                    configured
                }
            } else {
                0
            },
            retained: ui.context_disclosed.clone(),
        }
    });
    stage_scene(
        &ui.set,
        &StageSceneOptions {
            owner_scope: Some(ui.working_sets.active_id),
            arrangement: ui.app_settings.stage.set_arrangement,
            // Availability belongs to the scene; family and per-relation
            // visibility are view state applied below. Keeping every
            // derivable relation here also keeps the epoch stable when the
            // user edits which edges are present.
            sequence: true,
            context,
            pitch_motion_anchor: ui.pitch_motion_anchor.clone(),
            ..StageSceneOptions::default()
        },
    )
}

/// One source-qualified Stage relation as the Set inventory presents it.
/// `visible` is presentation state; hiding it does not change Set or generated
/// source truth.
#[derive(Clone, Debug, PartialEq)]
pub struct SetGraphRelationMember {
    pub reference: StageRelationRef,
    pub identity: StageRelationIdentity,
    pub source: StageRelationSource,
    pub pair: String,
    pub relation: String,
    pub explanation: String,
    pub authority: &'static str,
    pub weight: u16,
    pub visible: bool,
}

fn set_graph_relation_visible(ui: &UiState, identity: &StageRelationIdentity) -> bool {
    let family_visible = !matches!(identity, StageRelationIdentity::SetSequence { .. })
        || ui
            .app_settings
            .stage
            .shows_relation(woodshedding::rehearsal::SetGraphEdgeKind::Next);
    family_visible && !ui.set_graph_hidden_relations.contains(identity)
}

fn stage_relation_identity_wire_key(identity: &StageRelationIdentity) -> String {
    let components: Vec<String> = match identity {
        StageRelationIdentity::SetSequence { from, to } => {
            vec!["set-sequence".into(), from.0.to_string(), to.0.to_string()]
        },
        StageRelationIdentity::Generated {
            claim_id,
            from_occurrence,
            to_occurrence,
        } => vec![
            "generated".into(),
            claim_id.qualified_key(),
            from_occurrence.0.to_string(),
            to_occurrence.0.to_string(),
        ],
        StageRelationIdentity::Context { kind, from, to } => vec![
            "context".into(),
            kind.clone(),
            from.wire_key(),
            to.wire_key(),
        ],
    };
    components
        .iter()
        .map(|component| format!("{}:{component}", component.len()))
        .collect::<String>()
}

/// Authored Set sequence and exact generated claims for the current Set,
/// including members withheld from this view. Context edges have their own
/// graph controls and are not part of this inventory.
pub fn set_graph_relation_choices(
    snapshot: &StageGraphSnapshot,
    ui: &UiState,
) -> Vec<SetGraphRelationMember> {
    snapshot
        .relations()
        .into_iter()
        .filter_map(|(reference, _)| {
            let detail = snapshot.relation_detail(reference)?;
            let (pair, identity_visible) = match &detail.source {
                StageRelationSource::SetSequence { from, to } => {
                    let from_index = ui.set.cards.iter().position(|card| card.id == *from)?;
                    let to_index = ui.set.cards.iter().position(|card| card.id == *to)?;
                    let from_card = &ui.set.cards[from_index];
                    let to_card = &ui.set.cards[to_index];
                    (
                        format!(
                            "{} {} → {} {}",
                            from_index + 1,
                            from_card.label,
                            to_index + 1,
                            to_card.label
                        ),
                        true,
                    )
                },
                StageRelationSource::Generated {
                    from_occurrence,
                    to_occurrence,
                    ..
                } => {
                    let from_index = ui
                        .set
                        .cards
                        .iter()
                        .position(|card| card.id == *from_occurrence)?;
                    let to_index = ui
                        .set
                        .cards
                        .iter()
                        .position(|card| card.id == *to_occurrence)?;
                    let from_card = &ui.set.cards[from_index];
                    let to_card = &ui.set.cards[to_index];
                    (
                        format!(
                            "{} {} → {} {}",
                            from_index + 1,
                            from_card.label,
                            to_index + 1,
                            to_card.label
                        ),
                        true,
                    )
                },
                // Context edges have their own foreground/context controls;
                // the Set inventory is for authored sequence and exact
                // generated claims between Set occurrences.
                StageRelationSource::Context { .. } => return None,
            };
            let visible = identity_visible && set_graph_relation_visible(ui, &detail.identity);
            Some(SetGraphRelationMember {
                reference,
                identity: detail.identity,
                source: detail.source,
                pair,
                relation: detail.label,
                explanation: detail.explanation,
                authority: detail.authority,
                weight: detail.weight,
                visible,
            })
        })
        .collect()
}

fn scene_position(snapshot: &StageGraphSnapshot, x: f32, y: f32) -> (f32, f32) {
    let bounds = snapshot.snapshot.tables.bounds;
    let x = if bounds.size.w > 0.0 {
        (x - bounds.origin.x) / bounds.size.w
    } else {
        0.5
    };
    let y = if bounds.size.h > 0.0 {
        (y - bounds.origin.y) / bounds.size.h
    } else {
        0.5
    };
    (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
}

fn stage_node_kind(kind: StageNodeKind, foreground: bool) -> &'static str {
    match (foreground, kind) {
        (true, StageNodeKind::Card) => "staged:Card",
        (true, StageNodeKind::Chord) => "staged:Chord",
        (true, StageNodeKind::Scale) => "staged:Scale",
        (false, StageNodeKind::Chord) => "context:Chord",
        (false, StageNodeKind::Scale) => "context:Scale",
        (false, StageNodeKind::Card) => "context:Card",
        (true, StageNodeKind::Arpeggio) => "staged:Arpeggio",
        (false, StageNodeKind::Arpeggio) => "context:Arpeggio",
        (true, StageNodeKind::ScalePattern) => "staged:ScalePattern",
        (false, StageNodeKind::ScalePattern) => "context:ScalePattern",
        (true, StageNodeKind::ChordApproach) => "staged:ChordApproach",
        (false, StageNodeKind::ChordApproach) => "context:ChordApproach",
    }
}

fn context_relation_visible(
    ui: &UiState,
    snapshot: &StageGraphSnapshot,
    reference: StageRelationRef,
) -> bool {
    let Some(relation) = snapshot.relation(reference) else {
        return false;
    };
    let Some(from) = snapshot.node_of(relation.from) else {
        return false;
    };
    let Some(to) = snapshot.node_of(relation.to) else {
        return false;
    };
    if ui.app_settings.stage.set_graph_reading == StageGraphReading::Tonnetz {
        return relation
            .kind
            .as_deref()
            .is_some_and(|kind| kind.starts_with("woodshed:tonnetz-"))
            && (from.foreground
                || to.foreground
                || ui.context_focus.as_ref().is_some_and(|focus| {
                    from.keyed.as_ref() == Some(focus) || to.keyed.as_ref() == Some(focus)
                }));
    }
    from.foreground
        || to.foreground
        || ui.context_focus.as_ref().is_some_and(|focus| {
            from.keyed.as_ref() == Some(focus) || to.keyed.as_ref() == Some(focus)
        })
        // The major-chord chain supplies quiet landmarks even before focus.
        || (relation.kind.as_deref() == Some("woodshed:circle-of-fifths")
            && from.keyed.as_ref().is_some_and(|keyed| keyed.formula_id == "chord:Major")
            && to.keyed.as_ref().is_some_and(|keyed| keyed.formula_id == "chord:Major"))
}

pub fn set_graph_swatch_from_snapshot(
    snapshot: &StageGraphSnapshot,
    ui: &UiState,
    expanded: bool,
) -> GraphCanvasSwatch<StageInstanceRef, &'static str> {
    let nodes = snapshot
        .items()
        .into_iter()
        .filter_map(|(reference, item)| {
            let node = snapshot.node_of(reference.instance)?;
            let position = match &node.id {
                StageNodeId::Card(card_id) => ui
                    .set_graph_positions
                    .get(card_id)
                    .copied()
                    .unwrap_or_else(|| {
                        scene_position(
                            snapshot,
                            item.transform.translate.x,
                            item.transform.translate.y,
                        )
                    }),
                StageNodeId::Catalog(keyed) => ui
                    .context_positions
                    .get(&keyed.wire_key())
                    .copied()
                    .unwrap_or_else(|| {
                        scene_position(
                            snapshot,
                            item.transform.translate.x,
                            item.transform.translate.y,
                        )
                    }),
            };
            Some(GraphCanvasNode {
                id: reference,
                kind: stage_node_kind(
                    node.kind,
                    node.foreground
                        || matches!(&node.id, StageNodeId::Catalog(keyed) if ui.context_focus.as_ref() == Some(keyed)),
                ),
                position,
                label: match &node.id {
                    StageNodeId::Card(card) => {
                        let number = ui.set.cards.iter().position(|item| item.id == *card).unwrap_or(0) + 1;
                        format!("{number} · {}", node.label)
                    },
                    StageNodeId::Catalog(_) if node.kind == StageNodeKind::Scale => format!("{} scale", node.label),
                    StageNodeId::Catalog(_) => node.label.clone(),
                },
                key: Some(match &node.id {
                    StageNodeId::Card(card) => format!("stage-card-{}", card.0),
                    StageNodeId::Catalog(keyed) => format!("stage-context-{}", keyed.wire_key()),
                }),
            })
        })
        .collect::<Vec<_>>();
    let node_position = |reference: StageInstanceRef| {
        nodes
            .iter()
            .find(|node| node.id == reference)
            .map(|node| node.position)
    };
    let mut relations = Vec::new();
    let mut generated_links: Vec<(
        scenograph::link::LinkKey,
        StageInstanceRef,
        StageInstanceRef,
        Vec<(f32, f32)>,
        String,
        String,
        BTreeSet<String>,
    )> = Vec::new();
    for (reference, relation) in snapshot.relations().into_iter() {
        let from = StageInstanceRef {
            epoch: snapshot.epoch(),
            instance: relation.from,
        };
        let to = StageInstanceRef {
            epoch: snapshot.epoch(),
            instance: relation.to,
        };
        let (Some(from_position), Some(to_position)) = (node_position(from), node_position(to))
        else {
            continue;
        };
        let mut route = relation
            .points
            .iter()
            .map(|point| scene_position(snapshot, point.x, point.y))
            .collect::<Vec<_>>();
        if route.len() < 2 {
            route = vec![from_position, to_position];
        } else {
            route[0] = from_position;
            let last = route.len() - 1;
            route[last] = to_position;
        }
        let kind = relation.kind.as_deref().unwrap_or("relation");
        let from_label = snapshot
            .node_of(from.instance)
            .map(|node| node.label.as_str())
            .unwrap_or("node");
        let to_label = snapshot
            .node_of(to.instance)
            .map(|node| node.label.as_str())
            .unwrap_or("node");
        match snapshot.relation_source(reference) {
            Some(StageRelationSource::Generated {
                from_occurrence,
                to_occurrence,
                relation,
            }) => {
                let identity = StageRelationIdentity::Generated {
                    claim_id: relation.claim_id.clone(),
                    from_occurrence: *from_occurrence,
                    to_occurrence: *to_occurrence,
                };
                if !set_graph_relation_visible(ui, &identity) {
                    continue;
                }
                let key = scenograph::link::LinkKey::new(
                    scenograph::link::LinkStratum::Surface,
                    relation.provenance.original_from.clone(),
                    relation.provenance.original_to.clone(),
                );
                let display_from = ui
                    .set
                    .cards
                    .iter()
                    .find(|card| card.id == *from_occurrence)
                    .and_then(catalog_id_for_card);
                let display_to = ui
                    .set
                    .cards
                    .iter()
                    .find(|card| card.id == *to_occurrence)
                    .and_then(catalog_id_for_card);
                let (Some(display_from), Some(display_to)) = (display_from, display_to) else {
                    continue;
                };
                let (from, to, route, display_from, display_to) =
                    if (from.epoch.0, from.instance.0) <= (to.epoch.0, to.instance.0) {
                        (from, to, route, display_from, display_to)
                    } else {
                        let mut reversed_route = route;
                        reversed_route.reverse();
                        (to, from, reversed_route, display_to, display_from)
                    };
                let assertion_id = format!("generated:{}", relation.claim_id.qualified_key());
                if let Some((.., eligible_ids)) =
                    generated_links
                        .iter_mut()
                        .find(|(peer_key, peer_from, peer_to, ..)| {
                            *peer_key == key && *peer_from == from && *peer_to == to
                        })
                {
                    eligible_ids.insert(assertion_id);
                } else {
                    generated_links.push((
                        key,
                        from,
                        to,
                        route,
                        display_from,
                        display_to,
                        BTreeSet::from([assertion_id]),
                    ));
                }
            },
            Some(source) => {
                let identity = source.identity();
                relations.push(GraphCanvasRelation {
                    id: reference.key(),
                    link_key: None,
                    marks: sceno::LinkMarks::default(),
                    strength: relation.weight.unwrap_or(1.0),
                    from,
                    to,
                    kind: kind.to_string(),
                    label: format!("{from_label} · {kind} · {to_label}"),
                    route,
                    visible: set_graph_relation_visible(ui, &identity),
                    emphasized: ui.set_graph_relation == Some(reference),
                });
            },
            None => relations.push(GraphCanvasRelation {
                id: reference.key(),
                link_key: None,
                marks: sceno::LinkMarks::default(),
                strength: relation.weight.unwrap_or(1.0),
                from,
                to,
                kind: kind.to_string(),
                label: format!("{from_label} · {kind} · {to_label}"),
                route,
                visible: context_relation_visible(ui, snapshot, reference),
                emphasized: false,
            }),
        }
    }
    for (key, from, to, route, display_from, display_to, eligible_ids) in generated_links {
        let summary = related::claims_link_reading_for_pair(ui, &key.first, &key.second)
            .and_then(|pair| pair.links.into_iter().find(|link| link.key == key))
            .map(|mut link| {
                // Rendering counts only the source rows eligible in this
                // appearance. Opening still reads the complete source pair.
                for bucket in &mut link.buckets {
                    bucket
                        .assertions
                        .retain(|assertion| eligible_ids.contains(&assertion.id));
                }
                link.rest_summary(&display_from, &display_to)
            });
        let summary = summary.unwrap_or_else(|| scenograph::link::LinkRestSummary {
            strength: 1.0,
            ..Default::default()
        });
        let id = key.stable_id();
        relations.push(GraphCanvasRelation {
            id,
            link_key: Some(key.clone()),
            marks: summary.marks,
            strength: summary.strength,
            from,
            to,
            kind: "surface-link".into(),
            label: format!("{} held claims", summary.held_assertions),
            route,
            visible: true,
            emphasized: ui.set_graph_opened_link.as_ref() == Some(&key),
        });
    }
    let (width, height) = if expanded {
        ui.app_settings.stage.set_graph_size()
    } else {
        (300, 104)
    };
    let mut swatch = GraphCanvasSwatch::new(
        SET_GRAPH_LEAF_KEY,
        GraphCanvasSubgraph {
            nodes,
            edges: Vec::new(),
        },
    )
    .with_relations(relations)
    .with_size(width, height)
    .with_label("Staged Set graph")
    .with_expand(false)
    .with_node_labels(expanded && !ui.set_graph_drag_active)
    .with_deferred_drag_rebuild(true);
    swatch.viewport = ui.set_graph_viewport;
    if ui.app_settings.stage.set_graph_reading != StageGraphReading::Set {
        swatch.hit_size = 20.0;
        swatch.edge_width = 0.6;
        // Musical labels stay beside fixed tonic slots, independently of
        // whichever relations are currently disclosed.
        swatch.show_labels = false;
    }
    swatch.selected = ui
        .scope_card_anchors
        .get(&ui.working_sets.active_id)
        .copied()
        .or_else(|| ui.set.cursor_id())
        .and_then(|card| snapshot.instance_ref_of(card));
    swatch.focus = ui
        .context_focus
        .as_ref()
        .and_then(|focus| {
            snapshot
                .instance_of_node(&StageNodeId::Catalog(focus.clone()))
                .or_else(|| {
                    let node = snapshot
                        .nodes
                        .iter()
                        .find(|node| node.keyed.as_ref() == Some(focus))?;
                    snapshot.instance_of_node(&node.id)
                })
        })
        .map(|instance| StageInstanceRef {
            epoch: snapshot.epoch(),
            instance,
        });
    // Focus and hover emphasis are the canvas component's own state (it reads
    // native focus from its node buttons, so the ring is never painted where
    // the keyboard is not). This view supplies only the Set's truth.
    swatch
}

pub fn set_graph_swatch(ui: &UiState) -> GraphCanvasSwatch<StageInstanceRef, &'static str> {
    let snapshot = set_graph_snapshot(ui);
    set_graph_swatch_from_snapshot(&snapshot, ui, ui.set_tray_expanded)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StagePage {
    #[default]
    Catalog,
    Templates,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolPage {
    #[default]
    Fretboard,
    Metronome,
    Tuner,
}

/// Fretboard layout (redesign P4): how the Stage arranges catalog and
/// neck. All three render the same resolved positions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BoardLayout {
    /// Catalog sidebar beside the neck (the classic).
    #[default]
    TwoPane,
    /// Full-width neck up top, catalog as a wrapping strip beneath.
    Hero,
    /// The neck alone, enlarged; the catalog stays on the other layouts.
    FullCanvas,
}

impl BoardLayout {
    pub const ALL: [BoardLayout; 3] = [
        BoardLayout::TwoPane,
        BoardLayout::Hero,
        BoardLayout::FullCanvas,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BoardLayout::TwoPane => "Two pane",
            BoardLayout::Hero => "Hero",
            BoardLayout::FullCanvas => "Full canvas",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|l| l.label() == name)
    }

    /// Root class suffix; descendant CSS keys sizing off it.
    fn class(self) -> &'static str {
        match self {
            BoardLayout::TwoPane => "layout-two-pane",
            BoardLayout::Hero => "layout-hero",
            BoardLayout::FullCanvas => "layout-canvas",
        }
    }
}

/// Coarse layout class derived by the host from available logical width.
/// It changes only presentation, never selected or persisted musical state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ViewportClass {
    #[default]
    Wide,
    Medium,
    Narrow,
}

impl ViewportClass {
    /// These are width bands rather than device names. They preserve a usable
    /// fretboard before the shell starts to crowd it.
    pub fn for_width(width: f32) -> Self {
        if width < 760.0 {
            Self::Narrow
        } else if width < 1_180.0 {
            Self::Medium
        } else {
            Self::Wide
        }
    }

    fn class(self) -> &'static str {
        match self {
            Self::Wide => "viewport-wide",
            Self::Medium => "viewport-medium",
            Self::Narrow => "viewport-narrow",
        }
    }
}

/// MIDI panel state (audio-depth slice 13). Port lists + connection
/// status are host-populated; selections + toggles are view-owned and
/// the host realizes them through the `MidiBackend` seam. Transient (not
/// persisted — port availability is session-dependent).
pub struct MidiUiState {
    /// Available ports, host-populated on startup + refresh.
    pub input_ports: Vec<String>,
    pub output_ports: Vec<String>,
    /// Dropdown selection: index 0 = "None", else `ports[idx - 1]`.
    pub input_dd: SelectState,
    pub output_dd: SelectState,
    /// Slave the transport BPM to incoming MIDI clock.
    pub clock_slave: bool,
    /// Send 24-PPQN clock + Start/Stop to the connected output.
    pub clock_out: bool,
    /// Host-polled readout: BPM derived from incoming clock.
    pub clock_bpm: Option<f32>,
    /// Host-populated connection status.
    pub connected_in: Option<String>,
    pub connected_out: Option<String>,
    pub output_notice: Option<String>,
    /// Host-reported backend diagnostic, when MIDI setup or refresh fails.
    pub error: Option<String>,
    /// Host-polled recent-events readout (newest last).
    pub events: Vec<String>,
    /// One-shot: re-scan the port lists. Host consumes after dispatch.
    pub refresh_requested: bool,
}

impl MidiUiState {
    pub fn new() -> Self {
        Self {
            input_ports: Vec::new(),
            output_ports: Vec::new(),
            input_dd: SelectState::new(0).with_label("MIDI input"),
            output_dd: SelectState::new(0).with_label("MIDI output"),
            clock_slave: false,
            clock_out: false,
            clock_bpm: None,
            connected_in: None,
            connected_out: None,
            output_notice: None,
            error: None,
            events: Vec::new(),
            refresh_requested: false,
        }
    }

    pub fn selected_input(&self) -> Option<&str> {
        selected_port_name(&self.input_ports, self.input_dd.selected)
    }

    pub fn selected_output(&self) -> Option<&str> {
        selected_port_name(&self.output_ports, self.output_dd.selected)
    }

    /// Replace the available port lists while preserving selections by name.
    /// A selected port that disappeared becomes "None"; its old index is
    /// never applied to the replacement list.
    pub fn refresh_ports(&mut self, inputs: Vec<String>, outputs: Vec<String>) {
        self.input_dd.selected = self
            .selected_input()
            .and_then(|selected| inputs.iter().position(|port| port == selected))
            .map_or(0, |index| index + 1);
        self.output_dd.selected = self
            .selected_output()
            .and_then(|selected| outputs.iter().position(|port| port == selected))
            .map_or(0, |index| index + 1);
        self.input_ports = inputs;
        self.output_ports = outputs;
    }
}

fn selected_port_name(ports: &[String], selection: usize) -> Option<&str> {
    selection
        .checked_sub(1)
        .and_then(|index| ports.get(index))
        .map(String::as_str)
}

impl Default for MidiUiState {
    fn default() -> Self {
        Self::new()
    }
}

/// One explicit WAV-export decision. The host owns the accepted audio
/// snapshot, chooser, destination and replacement-token lifetime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopExportRequest {
    ChooseDestination,
    Replace(u64),
    CancelReplace(u64),
}

/// A view-originated intent for the Genet host to admit and durably save.
/// Views never mutate the owner journal directly because that would report a
/// success before the session store accepted the new journal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PersonalRelationIntent {
    Assert {
        expected_source_id: woodshed_core::personal_relations::PersonalRelationSourceId,
        expected_revision: u64,
        from: String,
        to: String,
        note: Option<String>,
        at_ms: Option<u64>,
    },
    Confirm {
        expected_source_id: woodshed_core::personal_relations::PersonalRelationSourceId,
        expected_revision: u64,
        id: String,
        from: String,
        to: String,
        at_ms: Option<u64>,
    },
    Withdraw {
        expected_source_id: woodshed_core::personal_relations::PersonalRelationSourceId,
        expected_revision: u64,
        id: String,
        from: String,
        to: String,
        at_ms: Option<u64>,
    },
}

/// Runner state: the portable core slice plus view-layer widget state.
pub struct UiState {
    comparison: comparison::Comparison,
    desk: passages::Desk,
    /// Active subject packs, available to additional views and projections.
    pub ontology: Result<mere_ontology::Profile, String>,
    /// Selected progression and quality; only filters the board’s visible positions.
    progression_quality: Option<(&'static str, &'static str)>,
    pub audio_pack: Option<audio_packs::PackSelection>,
    pub pack_actions: Vec<audio_pack_views::PackAction>,
    pub pack_busy: bool,
    pub suggestions: suggestions::SuggestionTray,
    pub pack_notice: String,
    /// Host-reflected recorder projection; PCM stays shared and never enters Session.
    pub recorder_observation: looper::RecorderObservation,
    pub stage: StageState,
    pub set: Set,
    pub working_sets: woodshed_core::working_sets::WorkingSets,
    pub catalog_explorations: woodshed_core::catalog_explorations::CatalogExplorations,
    pub musical_context: woodshed_core::musical_context::MusicalContext,
    pub rehearsal_owner: Option<woodshed_core::working_sets::WorkingSetId>,
    pub rehearsal_stage: Option<StageState>,
    pub rehearsal_observed_midi: Option<Vec<i32>>,
    pub set_presentations:
        BTreeMap<woodshed_core::working_sets::WorkingSetId, instances::SetPresentation>,
    pub retained_sets: woodshed_core::retained_sets::RetainedSets,
    pub relationship_reading_json: Option<String>,
    pub relationship_open: bool,
    pub relationship_cards: Vec<CardId>,
    pub relationship_choice_owner: Option<woodshed_core::working_sets::WorkingSetId>,
    pub relationship_label: TextInput,
    pub relationship_notice: Option<String>,
    /// The selected canonical Surface link in the relationship editor. This
    /// is presentation state; the retained reading remains the authority.
    pub relationship_opened_link: Option<scenograph::link::LinkKey>,
    pub relationship_opened_link_layout: Option<scenograph::link::OpenedLinkLayout>,
    pub retained_set_name: TextInput,
    pub arrangement_editor: arrangement_editor::ArrangementEditor,
    pub music_editor: music_editor::MusicEditor,
    overview_projection: std::cell::RefCell<woodshed_core::session_overview::OverviewProjection>,
    pub overview_focus: Option<woodshed_core::session_overview::OverviewNodeId>,
    pub overview_notice: Option<String>,
    /// In-memory scope visits name existing owners and Card occurrences only.
    pub(super) scope_navigation: contextual_navigation::Navigation,
    pub(crate) scope_navigation_hint: Option<cambium::scope_navigation::ScopeDirection>,
    panel_overflow: cambium::PopoverState,
    pub(crate) scope_navigation_notice: Option<String>,
    pub(super) scope_navigation_rejected_json: Option<String>,
    /// Visual Card anchors are separate from the runner's Set cursor.
    pub(crate) scope_card_anchors: BTreeMap<woodshed_core::working_sets::WorkingSetId, CardId>,
    pub overview_folds: overview_folds::OverviewFolds,
    pub overview_viewport: GraphViewport,
    /// View-local cameras for the Related graph and relationship editor.
    /// Presentation only; not persisted.
    pub related_viewport: GraphViewport,
    pub relationship_viewport: GraphViewport,
    pub overview_positions: BTreeMap<woodshed_core::session_overview::OverviewNodeId, (f32, f32)>,
    pub overview_roles: BTreeMap<woodshed_core::session_overview::OverviewNodeId, String>,
    pub overview_background: BTreeSet<woodshed_core::session_overview::OverviewNodeId>,
    pub overview_dynamics: overview_dynamics::OverviewDynamics,
    pub overview_atmosphere: overview_atmosphere::OverviewAtmosphere,
    pub overview_ambient: overview_atmosphere::OverviewAmbient,
    pub overview_movement_controls: bool,
    pub overview_motion: bool,
    pub overview_reduced_motion: bool,
    pub overview_unrecognized_presentation_json: Option<String>,
    pub practice_history: PracticeHistory,
    /// Session-owned assertions. The core-owned journal is the authority;
    /// this field is only the live source handle used by the view adapters.
    pub personal_relations: Option<woodshed_core::personal_relations::PersonalRelationSource>,
    pub app_settings: AppSettings,
    pub appearance: crate::appearance::AppearanceState,
    pub appearance_notice: Option<String>,
    pub appearance_authoring_available: bool,
    pub appearance_close_app: bool,
    /// Woodshed's bounded workspace over the existing product surfaces. The shared component
    /// owns its tab/split mechanics; Woodshed maps the selected panel back to these views.
    pub workspace: WoodshedWorkspace,
    /// Host decisions requested by workspace gestures. A tear-out is deliberately only a typed
    /// request here; desktop window creation remains a host policy.
    pub workspace_effects: Vec<WorkspaceEffect>,
    /// Rehearsal dwell transport running (transient).
    pub rehearsal_running: bool,
    pub rehearsal_pending: bool,
    pub rehearsal_epoch: u64,
    /// The desktop host opts into device-clock-managed rehearsal after it binds
    /// the existing OutputRuntime. Portable view fixtures keep the legacy path.
    pub practice_clock_managed: bool,
    /// User intent; the host freezes/resumes this exact run epoch and voice.
    pub rehearsal_paused: bool,
    /// Frozen disposable realization for the active run. It never enters Session.
    pub rehearsal_clock_program: Option<woodshed_core::PracticeProgram>,
    /// Original owner Set order, used to reject stale/reordered source snapshots.
    pub rehearsal_clock_source_order: Vec<CardId>,
    /// Original Set cursor passed separately from the unrotated program.
    pub rehearsal_clock_start_cursor: usize,
    /// Host-facing non-audio intents for explicit Set cursor controls.
    pub practice_clock_commands: Vec<PracticeClockCommand>,
    /// Device clock projection consumed by views/leaves; no view timer is used.
    pub practice_clock_projection: Option<PracticeClockProjection>,
    /// Active device-frame measurement for the open accepted Card.
    pub rehearsal_active_frames: u64,
    pub rehearsal_sample_rate: Option<u32>,
    /// Current device-owned live Stage event projection for fretboard leaves.
    pub stage_clock_event: Option<u32>,
    pub stage_clock_contacts: Vec<(usize, u8)>,
    pub stage_clock_beat_ticks: u64,
    pub card_timing_notice: Option<String>,
    pub audition_notice: Option<String>,
    pending_auditions: Vec<std::sync::Arc<()>>,
    latest_audition: Option<std::sync::Arc<()>>,
    /// Last explicit shape-selection failure, scoped to its Card occurrence.
    pub card_shape_notice: Option<(CardId, String)>,
    pub song: SongDoc,
    pub looper: LooperConfig,
    /// References to sealed companion PCM; hosts own loading and writing it.
    pub loop_captures: woodshed_core::loop_capture::LoopCaptureManifest,
    /// Links to the hosted Hocket takes; the host keeps this current.
    pub recorder_links: woodshed_core::loop_capture::TakeLinks,
    pub guitar_links: woodshed_core::guitar_links::GuitarLinks,
    /// Takes Purge would drop, as the host last counted them.
    pub loop_purgeable: usize,
    /// The person pressed Purge and has not yet confirmed or cancelled.
    pub loop_purge_confirm: bool,
    /// Export to Hocket was pressed; the host chooses a file and writes it.
    pub loop_hocket_export: bool,
    pub loop_hocket_notice: Option<String>,
    pub loop_capture_notice: Option<String>,
    /// Completed live custody, including takes not yet confirmed in storage.
    pub loop_retained_ids: Vec<LoopSegmentId>,
    /// Transient export decisions drained once by the host, independently
    /// of audio commands. No destination path enters persisted practice.
    pub loop_export_requests: Vec<LoopExportRequest>,
    pub loop_export_busy: bool,
    pub loop_export_notice: Option<String>,
    /// Opaque host replacement token and display filename, never a path.
    pub loop_export_replace: Option<(u64, String)>,
    /// Host-admitted snapshot, distinct from a requested edit that failed
    /// readiness or is waiting for capture to stop. Never persisted.
    pub loop_admitted: Option<LoopPlan>,
    pub loop_notice: Option<String>,
    pub loop_selected: Option<LoopSegmentId>,
    /// Process-local session generation. Reset/open replaces this identity so
    /// a host cannot reuse transient PCM under repeated persisted Card ids.
    pub audio_session: std::sync::Arc<()>,
    pub song_playing: bool,
    /// Host-polled live bar cursor during playback (timeline follow).
    pub song_bar_live: usize,
    /// Which bar the editor targets (click a chip to select).
    pub song_edit_cursor: usize,
    /// One-shot commands for the audio host, in the order they were asked
    /// for. Push with [`Self::request`]; the host drains the queue each sync.
    /// Continuous audio state (transport, tuner, record-replace) is not here:
    /// it is realized idempotently from this struct every frame.
    pub audio_requests: Vec<AudioRequest>,
    pub section: AppSection,
    pub stage_page: StagePage,
    pub tool_page: ToolPage,
    /// Host-observed width band. This is transient rather than a user setting.
    pub viewport: ViewportClass,
    /// Host window width for surfaces that use the available workspace extent.
    pub viewport_width: f32,
    /// Host-observed window height in logical px, transient. Bounds a vertical
    /// fretboard so a tall neck scrolls inside its viewport instead of running off
    /// the page; 0 until the host reports it (treated as "unbounded").
    pub viewport_h: f32,
    /// Window-chrome requests the host consumes after dispatch (CSD).
    pub transport: TransportState,
    pub tuner: TunerState,
    /// A device/stream failure reported by the host's audio backend.
    pub audio_error: Option<String>,
    pub audio_availability: woodshed_core::audio::AudioAvailability,
    pub tuning_dd: SelectState,
    pub root_dd: SelectState,
    /// Direct arrangement picker for the expanded Set graph. The durable value
    /// stays in `AppSettings`; this is only the dropdown's open/selected state.
    pub set_arrangement_dd: SelectState,
    /// Corpus search field (a small always-available field in the nav row).
    pub search: TextInput,
    /// Whether the results list shows. Focusing the field opens it; a hit or
    /// a restored query closes it, so a saved query never covers the Stage.
    /// Shared with the field's focus handler, which sees only its
    /// `TextInput`. Transient.
    pub search_open: std::rc::Rc<std::cell::Cell<bool>>,
    /// Rename buffer for the selected card's label. A text field owns a
    /// `TextInput`, but a card stores a plain `String`, so the buffer loads on
    /// selection change and writes back as you type — see
    /// [`Self::sync_card_rename`]. `card_rename_for` is the card index the
    /// buffer currently holds, which is what makes "did the selection move?"
    /// answerable. Transient.
    pub card_rename: TextInput,
    pub card_rename_for: Option<usize>,
    pub card_rename_owner: Option<(woodshed_core::working_sets::WorkingSetId, CardId)>,
    /// MIDI panel state (Settings tab).
    pub midi: MidiUiState,
    /// The Guitar section: Ringdown's projection, its view state and the
    /// commands its screens emit, which the host hands to the session.
    pub guitar: guitar::GuitarUi,
    /// Latency-calibration state (Settings tab). `calib_active` drives host
    /// polling; the calibration commands ride `audio_requests`.
    pub calib_status: CalibrationStatus,
    pub calib_active: bool,
    /// Accepted round-trip latency (ms), host-reflected.
    pub latency_ms: Option<f32>,
    /// Looper (song-mode record) state. Recording status and per-bar loop
    /// flags are host-reflected; `song_record_replace` is a view-owned
    /// toggle; the toggle/clear commands ride `audio_requests`.
    pub song_recording: bool,
    pub song_loop_bars: Vec<bool>,
    pub song_record_replace: bool,
    /// Whether the document-bottom Set tray shows its Cards and editor.
    pub set_tray_expanded: bool,
    /// Wall-clock now, Unix epoch milliseconds, refreshed by the host each
    /// frame. The view layer reads no clock of its own (a browser host has a
    /// different one, and the portable core has none), so every practice event
    /// is dated from here. `None` on a host that supplies no clock, which dates
    /// its events as unknown rather than as 1970.
    pub now_ms: Option<u64>,
    /// Host clock sampled at the interaction boundary; deterministic tests
    /// leave this absent and supply `now_ms` directly.
    pub event_clock: Option<fn() -> Option<u64>>,
    /// When the rehearsal's active card became active. The span between this and
    /// the completion is the measured practice the evidence layer rests on, so
    /// it is a real elapsed measurement, not a per-card guess.
    pub card_started_ms: Option<u64>,
    /// Authored instruction captured when its observed runner span opened.
    pub rehearsal_observed_card: Option<Card>,
    // Set-graph hover and focus emphasis are owned by `cambium::graph_canvas`.
    // They were transient paint state this struct held only to route back into
    // the view on the next rebuild; the component keeps them now.
    /// Whether the selected graph node is expanded into the shared Card editor.
    pub set_graph_card_expanded: bool,
    /// Node positions moved in this view. They override the arrangement in the
    /// Cambium adapter and never alter Set order or persisted material truth.
    pub set_graph_positions: BTreeMap<CardId, (f32, f32)>,
    /// View-local camera for background pan and wheel zoom. Card expansion and
    /// layout changes preserve it because neither operation changes graph truth.
    pub set_graph_viewport: GraphViewport,
    /// A captured Set-graph gesture is in progress. The desktop host reads
    /// this to keep pointer motion on the view-only fast path; Up clears it and
    /// permits the ordinary backend/persistence tail once for the gesture.
    pub set_graph_drag_active: bool,
    /// Source-qualified relations withheld from this graph view. The keys
    /// survive dense scene epochs and affect only this presentation.
    /// Transient until a named graph-view blueprint owns it.
    pub set_graph_hidden_relations: BTreeSet<StageRelationIdentity>,
    /// The activated scene relation, qualified by the dense scene epoch.
    pub set_graph_relation: Option<StageRelationRef>,
    /// Opened source-owned generated link in the Set graph. Sequence and
    /// computed-context routes retain their separate operational identity.
    pub set_graph_opened_link: Option<scenograph::link::LinkKey>,
    /// Note markers the user has pinned as `(string_index, fret)` to keep their
    /// detail card open. Multi-pin, to compare. Transient (not persisted).
    pub pinned_markers: Vec<(usize, u8)>,
    /// The marker under the pointer right now, as `(string_index, fret)`, whose
    /// detail card peeks (hover shows, click marks). Set on hover Enter, cleared
    /// on Leave. Transient.
    pub hover_peek: Option<(usize, u8)>,
    /// The Related suggestion under the pointer, shared by the graph swatch and
    /// the suggestions pane so hovering either highlights the other. Transient.
    pub related_hover: Option<RelatedTarget>,
    /// Whether the Related graph swatch is expanded to its taller size.
    pub related_expanded: bool,
    /// Activated relation cell in the joined-mere swatch.
    pub related_relation: Option<String>,
    /// Directed catalog endpoints currently opened in the personal assertion
    /// reader. `LinkKey` is derived on read; it is not a stored pair object.
    pub personal_link_pair: Option<(String, String)>,
    pub personal_link_history: bool,
    pub personal_link_layout: Option<scenograph::link::OpenedLinkLayout>,
    pub personal_relation_note: TextInput,
    pub personal_relation_intents: Vec<PersonalRelationIntent>,
    /// View-local focus in the wider Stage context graph. Focusing a
    /// background material does not change Set order or cursor selection.
    pub context_focus: Option<KeyedCatalogRef>,
    /// Inspected cross-catalog discovery, anchored to an authored occurrence.
    pub arpeggio_source: Option<CardId>,
    /// A qualified failure from the latest discovery action.
    pub discovery_notice: Option<String>,
    /// Formula-containment exploration anchored to an authored chord occurrence.
    pub scale_source: Option<CardId>,
    pub scale_subject: Option<KeyedCatalogRef>,
    pub scale_notice: Option<String>,
    pub scale_limit: usize,
    pub pattern_source: Option<CardId>,
    pub scale_pattern: Option<woodshedding::rehearsal::ScalePattern>,
    pub pattern_subject: Option<KeyedCatalogRef>,
    pub pattern_notice: Option<String>,
    pub approach_source: Option<CardId>,
    pub approach_target: Option<CardId>,
    pub approach_direction: Option<woodshedding::rehearsal::ApproachDirection>,
    pub approach_subject: Option<KeyedCatalogRef>,
    pub approach_notice: Option<String>,
    /// Captured on entering Pitch motion; browsing never retargets the layout.
    pub pitch_motion_anchor: Option<KeyedCatalogRef>,
    /// Keyed context identities already disclosed during this view session.
    /// The scene adapter uses these as retained nodes when focus moves.
    pub context_disclosed: BTreeSet<KeyedCatalogRef>,
    /// Manual positions for catalog nodes in the wider context graph. Staged
    /// occurrence positions remain in `set_graph_positions`.
    pub context_positions: BTreeMap<String, (f32, f32)>,
    /// Whether practice is written anywhere at all.
    ///
    /// False for a session the user chose to run with no persona: there is no
    /// key to seal it with and no persona to seal it to, so nothing is stored
    /// and the window closing is the end of it. The app plays exactly the same
    /// either way, which is why the nav row says so rather than leaving it to
    /// be discovered on the next launch.
    pub practice_saved: bool,
    /// Live persistence outcome; never serialized as an authored preference.
    pub practice_save_notice: Option<String>,
    pub practice_close_pending: bool,
    pub practice_discard_close: bool,
    /// The startup persona pick, while one is open. `Some` only on a machine
    /// whose vault holds several personas with none chosen; the host seeds it
    /// before the first frame and clears it when the choice is acted on. While
    /// it is set, [`stage_root`] renders the gate instead of the product.
    pub persona: Option<crate::persona::PersonaPick>,
    /// Set by the Settings row that asks to practise as somebody else. The
    /// host takes it, reads the vault, and puts the gate up; a view cannot,
    /// because reading the roster is vault work.
    pub persona_switch_requested: bool,
    pub pending_persona_switch: Option<crate::persona::PendingSwitch>,
    /// What is protecting this session, reported by the store when it opened.
    /// `None` before a store opens at all, which includes a declined gate.
    pub seal: Option<crate::persona::PracticeSeal>,
    /// A host-owned diagnostic when the personal assertion source could not
    /// be durably initialized or an exact action was refused.
    pub personal_relation_notice: Option<String>,
}

impl Default for UiState {
    fn default() -> Self {
        Self::new()
    }
}

impl UiState {
    pub fn new() -> Self {
        let stage = StageState::new();
        let app_settings = AppSettings::default();
        let set_arrangement_dd = SelectState::new(app_settings.stage.set_arrangement.index())
            .with_label("Set arrangement");
        Self {
            progression_quality: None,
            ontology: ontology::load(
                std::env::var_os("WOODSHED_ONTOLOGY_DIR")
                    .as_deref()
                    .map(std::path::Path::new),
            ),
            comparison: Default::default(),
            desk: Default::default(),
            set: Set::default(),
            working_sets: Default::default(),
            catalog_explorations: Default::default(),
            musical_context: Default::default(),
            rehearsal_owner: None,
            rehearsal_stage: None,
            rehearsal_observed_midi: None,
            set_presentations: BTreeMap::new(),
            retained_sets: Default::default(),
            relationship_reading_json: None,
            relationship_open: false,
            relationship_cards: Vec::new(),
            relationship_choice_owner: None,
            relationship_label: TextInput::new(String::new()),
            relationship_notice: None,
            relationship_opened_link: None,
            relationship_opened_link_layout: None,
            retained_set_name: TextInput::new(""),
            arrangement_editor: Default::default(),
            music_editor: Default::default(),
            overview_projection: Default::default(),
            overview_focus: None,
            overview_notice: None,
            scope_navigation: Default::default(),
            scope_navigation_hint: None,
            panel_overflow: Default::default(),
            scope_navigation_notice: None,
            scope_navigation_rejected_json: None,
            scope_card_anchors: Default::default(),
            overview_folds: Default::default(),
            overview_viewport: GraphViewport::default(),
            related_viewport: GraphViewport::default(),
            relationship_viewport: GraphViewport::default(),
            overview_positions: BTreeMap::new(),
            overview_roles: BTreeMap::new(),
            overview_background: BTreeSet::new(),
            overview_dynamics: overview_dynamics::OverviewDynamics::default(),
            overview_atmosphere: overview_atmosphere::OverviewAtmosphere::default(),
            overview_ambient: overview_atmosphere::OverviewAmbient::default(),
            overview_movement_controls: false,
            overview_motion: false,
            overview_reduced_motion: true,
            overview_unrecognized_presentation_json: None,
            practice_history: PracticeHistory::default(),
            personal_relations: None,
            app_settings,
            appearance: Default::default(),
            appearance_notice: None,
            appearance_authoring_available: false,
            appearance_close_app: false,
            workspace: WoodshedWorkspace::new(),
            workspace_effects: Vec::new(),
            rehearsal_running: false,
            rehearsal_pending: false,
            rehearsal_epoch: 0,
            practice_clock_managed: false,
            rehearsal_paused: false,
            rehearsal_clock_program: None,
            rehearsal_clock_source_order: Vec::new(),
            rehearsal_clock_start_cursor: 0,
            practice_clock_commands: Vec::new(),
            practice_clock_projection: None,
            rehearsal_active_frames: 0,
            rehearsal_sample_rate: None,
            stage_clock_event: None,
            stage_clock_contacts: Vec::new(),
            stage_clock_beat_ticks: 0,
            card_timing_notice: None,
            audition_notice: None,
            pending_auditions: Vec::new(),
            latest_audition: None,
            card_shape_notice: None,
            song: SongDoc::default(),
            audio_pack: None,
            pack_actions: Vec::new(),
            pack_busy: false,
            suggestions: Default::default(),
            pack_notice: String::new(),
            looper: LooperConfig::default(),
            recorder_observation: Default::default(),
            loop_captures: Default::default(),
            recorder_links: Default::default(),
            guitar_links: Default::default(),
            loop_purgeable: 0,
            loop_purge_confirm: false,
            loop_hocket_export: false,
            loop_hocket_notice: None,
            loop_capture_notice: None,
            loop_retained_ids: Vec::new(),
            loop_export_requests: Vec::new(),
            loop_export_busy: false,
            loop_export_notice: None,
            loop_export_replace: None,
            loop_admitted: None,
            loop_notice: None,
            loop_selected: None,
            audio_session: std::sync::Arc::new(()),
            song_playing: false,
            song_bar_live: 0,
            song_edit_cursor: 0,
            audio_requests: Vec::new(),
            section: AppSection::Stage,
            stage_page: StagePage::default(),
            tool_page: ToolPage::default(),
            viewport: ViewportClass::default(),
            viewport_width: 0.0,
            viewport_h: 0.0,
            transport: TransportState::default(),
            tuner: TunerState::default(),
            audio_error: None,
            audio_availability: Default::default(),
            tuning_dd: SelectState::new(stage.tuning_idx),
            root_dd: SelectState::new(stage.root_idx),
            set_arrangement_dd,
            search: TextInput::new(""),
            search_open: Default::default(),
            card_rename: TextInput::new(""),
            card_rename_for: None,
            card_rename_owner: None,
            midi: MidiUiState::new(),
            guitar: Default::default(),
            calib_status: CalibrationStatus::Idle,
            calib_active: false,
            latency_ms: None,
            song_recording: false,
            song_loop_bars: Vec::new(),
            song_record_replace: false,
            set_tray_expanded: true,
            now_ms: None,
            event_clock: None,
            card_started_ms: None,
            rehearsal_observed_card: None,
            set_graph_card_expanded: false,
            set_graph_positions: BTreeMap::new(),
            set_graph_viewport: GraphViewport::default(),
            set_graph_drag_active: false,
            set_graph_hidden_relations: BTreeSet::new(),
            set_graph_relation: None,
            set_graph_opened_link: None,
            pinned_markers: Vec::new(),
            hover_peek: None,
            related_hover: None,
            related_expanded: false,
            related_relation: None,
            personal_link_pair: None,
            personal_link_history: false,
            personal_link_layout: None,
            personal_relation_note: TextInput::new(String::new()),
            personal_relation_intents: Vec::new(),
            context_focus: None,
            arpeggio_source: None,
            discovery_notice: None,
            scale_source: None,
            scale_subject: None,
            scale_notice: None,
            scale_limit: 4,
            pattern_source: None,
            scale_pattern: None,
            pattern_subject: None,
            pattern_notice: None,
            approach_source: None,
            approach_target: None,
            approach_direction: None,
            approach_subject: None,
            approach_notice: None,
            pitch_motion_anchor: None,
            context_disclosed: BTreeSet::new(),
            context_positions: BTreeMap::new(),
            practice_saved: true,
            practice_save_notice: None,
            practice_close_pending: false,
            practice_discard_close: false,
            persona: None,
            persona_switch_requested: false,
            pending_persona_switch: None,
            seal: None,
            personal_relation_notice: None,
            stage,
        }
    }

    /// Apply a shared-workbench event, then route only the selected Woodshed surface. Existing
    /// product pages remain their own renderers; this is their bounded workspace entry point.
    pub fn apply_workspace_event(&mut self, event: WorkspaceEvent) -> WorkspaceOutcome {
        let outcome = self.workspace.apply(event);
        match outcome {
            WorkspaceOutcome::Activated(panel) => self.show_workspace_panel(panel),
            WorkspaceOutcome::Effect(effect) => self.workspace_effects.push(effect),
            WorkspaceOutcome::Changed | WorkspaceOutcome::Unchanged => {},
        }
        outcome
    }

    pub fn activate_workspace_panel(&mut self, panel: WorkspacePanel) {
        self.workspace.ensure_panel(panel);
        let _ = self.apply_workspace_event(WorkspaceEvent::activate(panel));
        // The represented section may have changed through an unrepresented legacy pill (Tools
        // or Looper) while this panel stayed active. Selecting an already-active tab still has
        // to return the host to the surface it names.
        self.show_workspace_panel(panel);
    }

    /// Route the legacy section pills through the workspace when that section has a workspace
    /// panel. Looper and Tools remain deliberately outside this four-panel first slice.
    pub fn select_app_section(&mut self, section: AppSection) {
        let panel = match section {
            AppSection::Stage => Some(WorkspacePanel::Practice),
            AppSection::Rehearsal => Some(WorkspacePanel::Set),
            AppSection::Settings => Some(WorkspacePanel::Settings),
            AppSection::Looper | AppSection::Guitar | AppSection::Tools => None,
        };
        if let Some(panel) = panel {
            self.activate_workspace_panel(panel);
        } else {
            self.section = section;
        }
    }

    fn show_workspace_panel(&mut self, panel: WorkspacePanel) {
        self.relationship_open = false;
        match panel {
            WorkspacePanel::Overview => self.section = AppSection::Stage,
            WorkspacePanel::Practice => self.section = AppSection::Stage,
            WorkspacePanel::Set => self.section = AppSection::Rehearsal,
            WorkspacePanel::Related => {
                self.section = AppSection::Stage;
                self.related_expanded = true;
            },
            WorkspacePanel::Arrangement => {
                self.section = AppSection::Stage;
                self.sync_arrangement_scene();
            },
            WorkspacePanel::Settings => self.section = AppSection::Settings,
        }
    }

    /// Apply one event from the epoch-qualified Set scene. Drag positions are
    /// view-local, generated link activation opens its shared source pair, and
    /// operational sequence/context relation ids stay epoch-qualified.
    pub fn handle_set_graph_event(
        &mut self,
        snapshot: &StageGraphSnapshot,
        event: GraphCanvasEvent<StageInstanceRef>,
    ) {
        // Captured terminal events must release the host tail even when the
        // scene changed during the gesture. Cancel keeps the last accepted pin.
        if let GraphCanvasEvent::Drag(drag) = &event {
            if matches!(
                drag.phase,
                cambium::PointerPhase::Up | cambium::PointerPhase::Cancel
            ) {
                self.set_graph_drag_active = false;
            }
            if matches!(drag.phase, cambium::PointerPhase::Cancel) {
                return;
            }
        }
        if snapshot.epoch() != set_graph_snapshot(self).epoch() {
            return;
        }
        match event {
            GraphCanvasEvent::Activate(reference) => {
                if reference.epoch != snapshot.epoch() {
                    return;
                }
                let Some(node) = snapshot.node_of(reference.instance) else {
                    return;
                };
                if let StageNodeId::Catalog(keyed) = &node.id {
                    for node in &snapshot.nodes {
                        if let StageNodeId::Catalog(existing) = &node.id {
                            self.context_disclosed.insert(existing.clone());
                        }
                    }
                    self.focus_context_catalog(keyed.clone());
                    self.set_graph_relation = None;
                    self.set_graph_opened_link = None;
                    return;
                }
                let Some(id) = snapshot.card_of_ref(reference) else {
                    return;
                };
                let was_selected = self.set.cursor_id() == Some(id);
                if !self.set.select_id(id) {
                    return;
                }
                self.remember_card_scope(id);
                self.set_graph_relation = None;
                self.set_graph_opened_link = None;
                self.set_graph_card_expanded = if was_selected {
                    !self.set_graph_card_expanded
                } else {
                    true
                };
            },
            GraphCanvasEvent::Drag(drag) => {
                if matches!(
                    self.app_settings.stage.set_graph_reading,
                    StageGraphReading::Tonnetz | StageGraphReading::PitchMotion
                ) {
                    // Moving one chord would detach it from its three pitches.
                    // The whole lattice remains navigable through pan/zoom.
                    self.set_graph_drag_active = false;
                    return;
                }
                if matches!(drag.phase, cambium::PointerPhase::Up) {
                    self.set_graph_drag_active = false;
                }
                if drag.id.epoch != snapshot.epoch() {
                    return;
                }
                // A stale release must still close the host's cheap drag tail.
                // The position remains epoch-qualified and is ignored below.
                if let Some(card) = snapshot.card_of_ref(drag.id) {
                    self.set_graph_positions.insert(card, drag.position);
                    if !matches!(drag.phase, cambium::PointerPhase::Up) {
                        self.set_graph_drag_active = true;
                    }
                } else if let Some(StageNodeId::Catalog(keyed)) =
                    snapshot.node_of(drag.id.instance).map(|node| &node.id)
                {
                    self.context_positions
                        .insert(keyed.wire_key(), drag.position);
                    self.context_disclosed.insert(keyed.clone());
                    if !matches!(drag.phase, cambium::PointerPhase::Up) {
                        self.set_graph_drag_active = true;
                    }
                }
            },
            GraphCanvasEvent::RelationActivate(key) => {
                let generated_key = snapshot.relations().into_iter().find_map(|(reference, _)| {
                    match snapshot.relation_source(reference)? {
                        StageRelationSource::Generated { relation, .. }
                            if scenograph::link::LinkKey::new(
                                scenograph::link::LinkStratum::Surface,
                                relation.provenance.original_from.clone(),
                                relation.provenance.original_to.clone(),
                            )
                            .stable_id()
                                == key =>
                        {
                            Some(scenograph::link::LinkKey::new(
                                scenograph::link::LinkStratum::Surface,
                                relation.provenance.original_from.clone(),
                                relation.provenance.original_to.clone(),
                            ))
                        },
                        _ => None,
                    }
                });
                if let Some(link_key) = generated_key {
                    if self.set_graph_opened_link.as_ref() == Some(&link_key) {
                        self.set_graph_opened_link = None;
                        self.personal_link_pair = None;
                    } else {
                        self.set_graph_opened_link = Some(link_key.clone());
                        self.personal_link_pair =
                            Some((link_key.first.clone(), link_key.second.clone()));
                        self.personal_link_history = false;
                        self.personal_link_layout = None;
                        self.personal_relation_notice = None;
                    }
                    self.set_graph_relation = None;
                    return;
                }
                let Some(reference) = StageRelationRef::from_key(&key) else {
                    return;
                };
                if snapshot.relation(reference).is_some() {
                    self.set_graph_opened_link = None;
                    self.personal_link_pair = None;
                    self.set_graph_relation =
                        (self.set_graph_relation != Some(reference)).then_some(reference);
                    if self.set_graph_relation == Some(reference) {
                        if let Some(StageRelationSource::Generated { relation, .. }) =
                            snapshot.relation_source(reference)
                        {
                            self.personal_link_pair = Some((
                                relation.provenance.original_from.clone(),
                                relation.provenance.original_to.clone(),
                            ));
                            self.personal_link_history = false;
                            self.personal_link_layout = None;
                            self.personal_relation_notice = None;
                        }
                    }
                }
            },
            GraphCanvasEvent::Pan { delta } => {
                self.set_graph_viewport.pan.0 += delta.0;
                self.set_graph_viewport.pan.1 += delta.1;
            },
            GraphCanvasEvent::Zoom { factor } => {
                self.set_graph_viewport.zoom =
                    (self.set_graph_viewport.zoom * factor).clamp(0.25, 8.0);
            },
            GraphCanvasEvent::Expand => self.set_tray_expanded = true,
        }
    }

    /// Toggle one relation's presence in this graph view. The scene relation
    /// and Set truth remain untouched. Withholding the selected relation also
    /// clears the ephemeral activation because its hit target disappears.
    pub fn toggle_set_graph_relation(
        &mut self,
        snapshot: &StageGraphSnapshot,
        identity: StageRelationIdentity,
    ) {
        let now_hidden = if self.set_graph_hidden_relations.remove(&identity) {
            false
        } else {
            self.set_graph_hidden_relations.insert(identity.clone());
            true
        };
        if now_hidden
            && self
                .set_graph_relation
                .and_then(|reference| snapshot.relation_identity(reference))
                .is_some_and(|selected| selected == identity)
        {
            self.set_graph_relation = None;
        }
    }

    /// Present every derivable relation. Family visibility is restored too,
    /// so "Show all" means all rather than only all members of an already
    /// filtered family.
    pub fn show_all_set_graph_relations(&mut self) {
        self.set_graph_hidden_relations.clear();
        for kind in woodshedding::rehearsal::SetGraphEdgeKind::ALL {
            if !self.app_settings.stage.shows_relation(kind) {
                self.app_settings.stage.toggle_relation(kind);
            }
        }
    }

    /// Withhold every currently derivable relation from this graph view.
    pub fn hide_all_set_graph_relations(&mut self, snapshot: &StageGraphSnapshot) {
        self.set_graph_hidden_relations
            .extend(
                snapshot
                    .relations()
                    .into_iter()
                    .filter_map(|(reference, _)| {
                        matches!(
                            snapshot.relation_source(reference),
                            Some(
                                StageRelationSource::SetSequence { .. }
                                    | StageRelationSource::Generated { .. }
                            )
                        )
                        .then(|| snapshot.relation_identity(reference))
                        .flatten()
                    }),
            );
        self.set_graph_relation = None;
    }

    /// Jump to a search result: focus the target lens/tab (or fill the
    /// set, or swap the tuning), then clear the field so the dropdown
    /// closes.
    fn apply_search_hit(&mut self, hit: SearchHit) {
        let practice = !matches!(&hit, SearchHit::Recipe(_));
        match hit {
            SearchHit::Scale(i) => {
                self.stage.set_lens(Lens::Scales);
                self.stage.select_scale(i);
                self.stage_page = StagePage::Catalog;
                self.section = AppSection::Stage;
            },
            SearchHit::Chord(i) => {
                self.stage.set_lens(Lens::Chords);
                self.stage.select_chord(i);
                self.stage_page = StagePage::Catalog;
                self.section = AppSection::Stage;
            },
            SearchHit::Arpeggio(i) => {
                self.stage.set_lens(Lens::Arpeggios);
                self.stage.select_arpeggio(i);
                self.stage_page = StagePage::Catalog;
                self.section = AppSection::Stage;
            },
            SearchHit::Progression(i) => {
                self.stage.set_lens(Lens::Progressions);
                self.stage.select_progression(i);
                self.stage_page = StagePage::Catalog;
                self.section = AppSection::Stage;
            },
            SearchHit::Exercise(i) => {
                self.stage.set_lens(Lens::Exercises);
                self.stage.select_exercise(i);
                self.stage_page = StagePage::Catalog;
                self.section = AppSection::Stage;
            },
            SearchHit::Recipe(i) => {
                if let Some(ps) = woodshedding::practice::catalog().get(i) {
                    self.create_working_set_from(ps.name.clone(), set_from_practice(ps));
                    self.select_app_section(AppSection::Rehearsal);
                }
            },
            SearchHit::Tuning(i) => {
                self.stage.set_tuning(i);
                self.app_settings.tuning.tuning_idx = self.stage.tuning_idx;
                self.tuning_dd = SelectState::new(self.stage.tuning_idx);
                self.section = AppSection::Stage;
            },
        }
        if practice {
            self.activate_workspace_panel(WorkspacePanel::Practice);
        }
        self.search = TextInput::new("");
        self.search_open.set(false);
    }

    /// Mirror dropdown picks into the core state. Hosts call this after
    /// every dispatch (the `select` widget mutates only its own
    /// `SelectState`).
    pub fn sync(&mut self) {
        self.sync_music_editor();
        self.sync_arrangement_scene();
        self.sync_rehearsal_observation();
        self.stage.set_tuning(self.tuning_dd.selected);
        self.app_settings.tuning.tuning_idx = self.stage.tuning_idx;
        self.stage.set_root(self.root_dd.selected);
        let arrangement = GraphArrangement::at(self.set_arrangement_dd.selected);
        if arrangement != self.app_settings.stage.set_arrangement {
            self.set_graph_arrangement(arrangement);
        }
    }

    /// Apply a durable Set layout and release positions pinned under the old
    /// one. Musical order and relation truth are untouched.
    pub fn set_graph_arrangement(&mut self, arrangement: GraphArrangement) {
        self.app_settings.stage.set_arrangement = arrangement;
        self.set_arrangement_dd.selected = arrangement.index();
        self.set_graph_positions.clear();
        self.context_positions.clear();
        self.set_graph_relation = None;
        self.context_focus = None;
        self.context_disclosed.clear();
    }

    /// Change the musical arrangement and release view-local state belonging
    /// to the previous projection.
    pub fn set_graph_reading(&mut self, reading: StageGraphReading) {
        if self.app_settings.stage.set_graph_reading == reading {
            return;
        }
        self.pitch_motion_anchor = (reading == StageGraphReading::PitchMotion)
            .then(|| self.pitch_motion_anchor_choice())
            .flatten();
        self.app_settings.stage.set_graph_reading = reading;
        if reading != StageGraphReading::Set
            && self.app_settings.stage.set_graph_size() == (520, 260)
        {
            self.app_settings.stage.resize_set_graph(520, 520);
        }
        self.set_graph_positions.clear();
        self.context_positions.clear();
        self.context_disclosed.clear();
        self.context_focus = None;
        self.set_graph_relation = None;
        self.set_graph_viewport = Default::default();
    }

    pub fn theme(&self) -> ThemeMode {
        ThemeMode::from_name(&self.app_settings.appearance.theme).unwrap_or_default()
    }

    pub fn set_theme(&mut self, theme: ThemeMode) {
        let fonts = self.appearance.choice(&self.app_settings.appearance).fonts;
        self.app_settings.appearance.theme = theme.label().to_string();
        self.app_settings.appearance.theme_choice = if fonts.is_empty() {
            None
        } else {
            let mut choice = tabard::theme::choice::ThemeChoice::new(theme.theme_id(), None);
            choice.fonts = fonts;
            Some(choice)
        };
    }

    pub fn board_layout(&self) -> BoardLayout {
        BoardLayout::from_name(&self.app_settings.fretboard.board_layout).unwrap_or_default()
    }

    pub fn set_board_layout(&mut self, layout: BoardLayout) {
        self.app_settings.fretboard.board_layout = layout.label().to_string();
    }

    /// The neck window shown now, `(from, to)`, both resolved: `to` reflects the
    /// instrument's full neck when no explicit end is set. `sync_neck` keeps
    /// `self.stage`'s frets in step with the settings, so these read from it.
    pub fn neck_from(&self) -> u8 {
        self.stage.fret_start
    }
    pub fn neck_to(&self) -> u8 {
        self.stage.fret_count
    }
    /// Whether the end auto-tracks the instrument's full neck (no explicit end).
    pub fn neck_is_full(&self) -> bool {
        self.app_settings.fretboard.neck_end.is_none()
    }

    /// The largest fret the range may reach — matches `apply_neck`'s clamp.
    const NECK_MAX: i32 = 30;

    /// Nudge the window's first fret, kept in `0..=to`.
    pub fn nudge_neck_start(&mut self, delta: i32) {
        let to = self.neck_to() as i32;
        let next = (self.app_settings.fretboard.neck_start as i32 + delta).clamp(0, to);
        self.app_settings.fretboard.neck_start = next as u8;
    }

    /// Nudge the window's last fret, kept in `from..=NECK_MAX`. Setting it makes
    /// the end explicit (it stops auto-tracking the instrument).
    pub fn nudge_neck_end(&mut self, delta: i32) {
        let from = self.app_settings.fretboard.neck_start as i32;
        let next = (self.neck_to() as i32 + delta).clamp(from, Self::NECK_MAX);
        self.app_settings.fretboard.neck_end = Some(next as u8);
    }

    /// Reset the end to the instrument's full neck (auto-tracking).
    pub fn set_neck_full(&mut self) {
        self.app_settings.fretboard.neck_end = None;
    }

    /// Pin or unpin a marker's detail card (multi-pin, so clicking toggles).
    pub fn toggle_pin(&mut self, string_index: usize, fret: u8) {
        let key = (string_index, fret);
        if let Some(i) = self.pinned_markers.iter().position(|&p| p == key) {
            self.pinned_markers.remove(i);
        } else {
            self.pinned_markers.push(key);
        }
    }

    pub fn is_pinned(&self, string_index: usize, fret: u8) -> bool {
        self.pinned_markers.contains(&(string_index, fret))
    }

    pub fn clear_pins(&mut self) {
        self.pinned_markers.clear();
    }

    /// Mark or unmark a board position on the card under the Rehearsal cursor.
    /// Marking is a neutral selection; [`Self::card_mark_mode`] decides what it
    /// does to playback. The board is the material editor ("click edits, hover
    /// shows").
    pub fn toggle_card_mark(&mut self, string_index: usize, fret: u8) {
        if self.set.cards.is_empty() {
            return;
        }
        let cursor = self.set.cursor.min(self.set.cards.len() - 1);
        let marked = &mut self.set.cards[cursor].setting.marked;
        let key = (string_index, fret);
        if let Some(i) = marked.iter().position(|&p| p == key) {
            marked.remove(i);
        } else {
            marked.push(key);
        }
    }

    /// The card under the Rehearsal cursor, if any.
    fn current_card(&self) -> Option<&Card> {
        self.set
            .cards
            .get(self.set.cursor.min(self.set.cards.len().saturating_sub(1)))
    }

    /// A foreground Card owned by the running Set inherits the same captured
    /// setup as its runner. Other editors and catalog auditions use live Stage.
    pub fn current_card_stage(&self) -> &StageState {
        if self.is_current_set_rehearsing() {
            self.rehearsal_stage.as_ref().unwrap_or(&self.stage)
        } else {
            &self.stage
        }
    }

    /// Whether a board position is marked on the card under the cursor.
    pub fn card_marked(&self, string_index: usize, fret: u8) -> bool {
        self.current_card()
            .is_some_and(|c| c.setting.marked.contains(&(string_index, fret)))
    }

    /// The mark mode of the card under the cursor (Off if there is no card).
    pub fn card_mark_mode(&self) -> MarkMode {
        self.current_card()
            .map(|c| c.setting.mark_mode)
            .unwrap_or_default()
    }

    /// Set the mark mode of the card under the cursor.
    pub fn set_card_mark_mode(&mut self, mode: MarkMode) {
        if self.set.cards.is_empty() {
            return;
        }
        let cursor = self.set.cursor.min(self.set.cards.len() - 1);
        self.set.cards[cursor].setting.mark_mode = mode;
    }

    /// Clear every mark on the card under the cursor.
    pub fn clear_card_marks(&mut self) {
        if self.set.cards.is_empty() {
            return;
        }
        let cursor = self.set.cursor.min(self.set.cards.len() - 1);
        self.set.cards[cursor].setting.marked.clear();
    }

    /// Whether a position is silenced (and dimmed) by the current mark mode:
    /// Solo excludes the unmarked, Mute excludes the marked. With nothing
    /// marked the mode is inert.
    pub fn card_excluded(&self, string_index: usize, fret: u8) -> bool {
        let Some(card) = self.current_card() else {
            return false;
        };
        if card.setting.marked.is_empty() {
            return false;
        }
        let marked = card.setting.marked.contains(&(string_index, fret));
        match card.setting.mark_mode {
            MarkMode::Off => false,
            MarkMode::Solo => !marked,
            MarkMode::Mute => marked,
        }
    }

    /// What a Stage-board marker click does: in draw mode it appends the marker
    /// to the hand-drawn path; otherwise it pins the detail card (the prior
    /// behaviour). Resolved at click time so toggling Draw needs no rebuild.
    pub fn board_marker_click(&mut self, string_index: usize, fret: u8) {
        if self.write_contact(string_index, fret) {
            return;
        }
        if self.stage.draw_mode {
            self.stage.append_to_path(string_index, fret);
        } else {
            self.toggle_pin(string_index, fret);
        }
    }

    pub fn nudge_bpm(&mut self, delta: f32) {
        self.transport.nudge_bpm(delta);
        self.app_settings.metronome.bpm = self.transport.bpm;
    }

    pub fn set_bpm(&mut self, bpm: f32) {
        self.transport.bpm = bpm.clamp(TRANSPORT_MIN_BPM, TRANSPORT_MAX_BPM);
        self.app_settings.metronome.bpm = self.transport.bpm;
    }

    fn selected_card_index(&self) -> Option<usize> {
        (!self.set.cards.is_empty()).then(|| self.set.cursor.min(self.set.cards.len() - 1))
    }

    /// Push the neck-window settings (start + end, or the instrument default)
    /// into the stage each frame, so the board's extent tracks the settings and
    /// the current instrument with no special-casing of tuning/settings changes.
    pub fn sync_neck(&mut self) {
        self.stage.apply_neck(
            self.app_settings.fretboard.neck_start,
            self.app_settings.fretboard.neck_end,
        );
    }

    /// Keep the rename buffer and the selected card's label in step. The buffer
    /// is authoritative while the selection holds still (so typing renames the
    /// card); moving to another card reloads it from that card. The host calls
    /// this each frame.
    pub fn sync_card_rename(&mut self) {
        let Some(cursor) = self.selected_card_index() else {
            self.card_rename_for = None;
            return;
        };
        let owner = (self.working_sets.active_id, self.set.cards[cursor].id);
        if self.card_rename_for != Some(cursor) || self.card_rename_owner != Some(owner) {
            // Selection moved: adopt this card's label.
            self.card_rename = TextInput::new(self.set.cards[cursor].label.clone());
            self.card_rename_for = Some(cursor);
            self.card_rename_owner = Some(owner);
        } else if self.card_rename.text() != self.set.cards[cursor].label {
            // Typed: the buffer is the rename.
            self.set.cards[cursor].label = self.card_rename.text().to_string();
        }
    }

    pub fn cycle_card_touch(&mut self) {
        let Some(cursor) = self.selected_card_index() else {
            return;
        };
        let card = &mut self.set.cards[cursor];
        card.touch = match &card.touch {
            Touch::Block => Touch::Arpeggiate {
                direction: Default::default(),
                inversion: 0,
            },
            Touch::Arpeggiate {
                direction,
                inversion,
            } => {
                use woodshed_core::arpeggio::ArpeggioDirection as D;
                match direction {
                    D::UpDown => Touch::Arpeggiate {
                        direction: D::Up,
                        inversion: *inversion,
                    },
                    D::Up => Touch::Arpeggiate {
                        direction: D::Down,
                        inversion: *inversion,
                    },
                    D::Down => Touch::Walk,
                }
            },
            Touch::Walk => Touch::Block,
        };
    }

    pub fn cycle_card_hold(&mut self) {
        let Some(cursor) = self.selected_card_index() else {
            return;
        };
        let card = &mut self.set.cards[cursor];
        card.timing.hold = match card.timing.hold {
            Hold::Manual => Hold::Bars(2),
            Hold::Bars(2) => Hold::Bars(4),
            Hold::Bars(4) => Hold::Bars(8),
            Hold::Bars(_) => Hold::Seconds(30.0),
            Hold::Seconds(_) | Hold::Reps(_) => Hold::Manual,
        };
    }

    pub fn nudge_card_bpm(&mut self, delta: f32) {
        let Some(cursor) = self.selected_card_index() else {
            return;
        };
        let card = &mut self.set.cards[cursor];
        let base = card.timing.bpm.unwrap_or(self.transport.bpm);
        card.timing.bpm = Some((base + delta).clamp(30.0, 300.0));
    }

    pub fn shift_card_window(&mut self, delta: i8) {
        let Some(cursor) = self.selected_card_index() else {
            return;
        };
        let max_fret = if self.set.cards[cursor].setting.voicing_idx.is_some() {
            match self
                .current_card_stage()
                .card_fret_limit(&self.set.cards[cursor])
            {
                Ok(limit) => limit,
                Err(reason) => {
                    self.card_shape_notice = Some((self.set.cards[cursor].id, reason.to_string()));
                    return;
                },
            }
        } else {
            self.current_card_stage().fret_count
        };
        let card = &mut self.set.cards[cursor];
        let window = card
            .setting
            .fret_window
            .unwrap_or(FretWindow { start: 0, span: 4 });
        let max_start = max_fret.saturating_sub(window.span);
        let min_start = if card.setting.voicing_idx.is_some() {
            card.setting.capo.unwrap_or(0).min(max_start)
        } else {
            0
        };
        let start = if delta < 0 {
            window.start.saturating_sub(delta.unsigned_abs())
        } else {
            window.start.saturating_add(delta as u8)
        }
        .clamp(min_start, max_start);
        card.setting.fret_window = Some(FretWindow {
            start,
            span: window.span,
        });
    }

    pub fn clear_card_window(&mut self) {
        let Some(cursor) = self.selected_card_index() else {
            return;
        };
        self.set.cards[cursor].setting.fret_window = None;
    }

    /// Update the transient layout band after a host resize. Returns whether a
    /// view rebuild is required.
    pub fn set_viewport_width(&mut self, width: f32) -> bool {
        let next = ViewportClass::for_width(width);
        let resized = (self.viewport_width - width).abs() >= 16.0;
        if resized {
            self.viewport_width = width;
            self.panel_overflow.close();
        }
        if self.viewport == next && !resized {
            false
        } else {
            self.viewport = next;
            true
        }
    }

    /// Record the host's window height (logical px), which bounds a vertical
    /// board's scroll viewport. Rebuild only on a meaningful change, so a resize
    /// drag does not rebuild every pixel.
    pub fn set_viewport_height(&mut self, height: f32) -> bool {
        if (self.viewport_h - height).abs() >= 16.0 {
            self.viewport_h = height;
            true
        } else {
            false
        }
    }

    /// Pitches + shape for the on-demand "♪ Hear" preview, resolved from
    /// context: the current rehearsal card on the Rehearsal tab, else the
    /// active Stage lens. Empty pitches = nothing to voice. The host calls
    /// this when it drains an [`AudioRequest::PreviewVoicing`].
    pub fn preview_voicing(&self) -> woodshed_core::CardPreviewResult {
        if self.section == AppSection::Rehearsal && !self.set.cards.is_empty() {
            let cursor = self.set.cursor.min(self.set.cards.len() - 1);
            return self
                .current_card_stage()
                .card_sounding_pitches_at_tempo(&self.set.cards[cursor], self.transport.bpm);
        }
        Ok(self.stage.voicing_preview())
    }

    pub fn refresh_event_time(&mut self) {
        if let Some(clock) = self.event_clock {
            self.now_ms = clock();
        }
    }

    pub fn request_preview(&mut self) {
        if self.section == AppSection::Rehearsal {
            self.request_card_preview();
            return;
        }
        let (pitches, duration_s, strum_s) = self.stage.voicing_preview();
        let card = self.stage.card_from_lens();
        let subject = card
            .as_ref()
            .and_then(catalog_id_for_card)
            .or_else(|| self.stage.catalog_id());
        let provenance = card.as_ref().and_then(|card| {
            ObservationProvenance::capture_in_set(card, self.working_sets.active_id).ok()
        });
        self.request_observed_preview((pitches, duration_s, strum_s), subject, None, provenance);
    }

    /// Resolve retained sound at the interaction, retaining its source through admission.
    pub fn request_card_preview(&mut self) {
        let Some(card) = self.current_card().cloned() else {
            return;
        };
        let preview = match self
            .current_card_stage()
            .card_sounding_pitches_at_tempo(&card, self.transport.bpm)
        {
            Ok(preview) => preview,
            Err(error) => {
                self.card_timing_notice = Some(format!(
                    "{}: {error}",
                    self.practice_card_caption(self.working_sets.active_id, card.id)
                ));
                return;
            },
        };
        self.card_timing_notice = None;
        match self.bound_card_preview(&card, self.working_sets.active_id, None, preview) {
            Ok(request) => self.request(AudioRequest::CardPreview(request)),
            Err(error) => self.card_timing_notice = Some(error),
        }
    }

    /// Both mounts consume the same retained Card projector and paint leaf.
    pub fn selected_card_board_visible(&self) -> bool {
        !self.set.cards.is_empty() && self.section == AppSection::Rehearsal
    }

    /// Ask the audio host to do one thing. Requests are kept in order and
    /// drained by the host each sync; asking twice does it twice.
    pub fn request(&mut self, request: AudioRequest) {
        self.audio_requests.push(request);
    }

    pub fn stage_current(&mut self, from_id: Option<String>) {
        self.refresh_event_time();
        let subject_id = self.stage.catalog_id();
        if let Some(card) = self.stage.card_from_lens() {
            self.set.push(card);
            if let Some(subject_id) = subject_id {
                let provenance = self.set.cards.last().and_then(|card| {
                    ObservationProvenance::capture_in_set(card, self.working_sets.active_id).ok()
                });
                self.practice_history.record_observation(
                    self.now_ms,
                    subject_id,
                    EngagementKind::Staged,
                    from_id,
                    None,
                    provenance,
                );
            }
        }
    }

    /// Save the hand-drawn path as a card in the set — draw → save → practice.
    /// The drawing is kept, so you can refine and save a variant. No history
    /// record: a drawn path is not a catalog subject.
    pub fn save_drawn_path(&mut self) {
        if let Some(card) = self.stage.card_from_drawn_path() {
            self.set.push(card);
        }
    }

    /// Request this instruction; its observation opens only on host admission.
    pub fn record_rehearsal_cursor(&mut self) {
        self.rehearsal_epoch = self.rehearsal_epoch.wrapping_add(1);
        self.rehearsal_pending = true;
        if self.rehearsal_owner.is_none() {
            self.rehearsal_owner = Some(self.working_sets.active_id);
        }
        if self.rehearsal_stage.is_none() {
            self.capture_runner_stage();
        }
        let Some(card) = self.rehearsal_card().cloned() else {
            return;
        };
        let preview = match self.rehearsal_sounding_pitches() {
            Ok(Some(preview)) => preview,
            Ok(None) => return,
            Err(error) => {
                self.refuse_current_rehearsal(format!(
                    "{}: {error}",
                    self.practice_card_caption(
                        self.rehearsal_owner.unwrap_or(self.working_sets.active_id),
                        card.id
                    )
                ));
                return;
            },
        };
        let owner = self.rehearsal_owner.unwrap_or(self.working_sets.active_id);
        match self.bound_card_preview(&card, owner, Some(self.rehearsal_epoch), preview) {
            Ok(request) => self.request(AudioRequest::CardPreview(request)),
            Err(error) => self.refuse_current_rehearsal(error),
        }
    }

    fn finish_rehearsal_observation(&mut self, kind: EngagementKind) {
        if self.pair_running() {
            self.rehearsal_observed_card = None;
            return;
        }
        self.refresh_event_time();
        let Some(card) = self.rehearsal_observed_card.take() else {
            return;
        };
        let practiced_ms = if self.practice_clock_managed {
            self.rehearsal_sample_rate
                .filter(|rate| *rate > 0)
                .and_then(|rate| {
                    self.rehearsal_active_frames
                        .checked_mul(1_000)
                        .map(|frames_ms| frames_ms / u64::from(rate))
                })
        } else {
            match (self.now_ms, self.card_started_ms) {
                (Some(now), Some(started)) => now.checked_sub(started),
                _ => None,
            }
        };
        self.card_started_ms = None;
        if let Some(id) = catalog_id_for_card(&card) {
            self.practice_history
                .record_observation(self.now_ms, id, kind, None, practiced_ms, {
                    let mut provenance = ObservationProvenance::capture_in_set(
                        &card,
                        self.rehearsal_owner.unwrap_or(self.working_sets.active_id),
                    )
                    .ok();
                    if let Some(value) = &mut provenance {
                        value.presented_midi = self.rehearsal_observed_midi.clone();
                    }
                    provenance
                });
        }
    }

    pub fn complete_rehearsal_cursor(&mut self) {
        self.finish_rehearsal_observation(EngagementKind::Completed);
    }

    /// The managed host freezes and resumes this run at its device clock. The
    /// legacy view-fixture path retains its older toggle behavior.
    pub fn toggle_rehearsal(&mut self) {
        if self.practice_clock_managed {
            self.toggle_managed_rehearsal();
            return;
        }
        if self.is_current_set_rehearsing() {
            self.stop_rehearsal();
        } else if !self.set.cards.is_empty() {
            self.stop_rehearsal();
            self.rehearsal_owner = Some(self.working_sets.active_id);
            self.capture_runner_stage();
            self.rehearsal_running = true;
            self.record_rehearsal_cursor();
        }
    }

    /// Selection, removal and instruction edits close the old event-time
    /// snapshot before the replacement instruction begins. No edit is credited
    /// retroactively to the instruction it replaced.
    fn sync_rehearsal_observation(&mut self) {
        if !self.rehearsal_running {
            return;
        }
        if self.practice_clock_managed {
            if let Err(reason) = self.validate_live_clock_source() {
                self.stop_rehearsal();
                self.card_timing_notice = Some(reason);
            }
            return;
        }
        if self.rehearsal_pending && self.audio_requests.iter().any(|request| {
            matches!(request, AudioRequest::CardPreview(request) if request.run_epoch == Some(self.rehearsal_epoch) && self.card_preview_is_current(request))
        }) { return; }
        let changed = self
            .rehearsal_observed_card
            .as_ref()
            .and_then(|card| serde_json::to_value(card).ok())
            != self
                .rehearsal_card()
                .and_then(|card| serde_json::to_value(card).ok());
        if changed {
            self.finish_rehearsal_observation(EngagementKind::Rehearsed);
            self.rehearsal_observed_card = None;
            self.card_started_ms = None;
            if self.rehearsal_set().cards.is_empty() {
                self.stop_rehearsal();
            } else {
                self.record_rehearsal_cursor();
            }
        }
    }

    /// Snapshot the persistable subset (the W0.2 seam's payload).
    pub fn to_persisted(&self) -> PersistedSession {
        let mut session = PersistedSession::capture(
            &self.stage,
            self.section,
            &self.set,
            &self.song,
            &self.practice_history,
        );
        session.audio_pack = self.audio_pack.clone();
        session.suggestions = self.suggestions.ledger.clone();
        session.retained_sets = self.retained_sets.clone();
        session.working_sets = self.working_sets.clone();
        session.looper = self.looper.clone();
        session.loop_captures = self.loop_captures.clone();
        session.recorder_links = self.recorder_links.clone();
        session.guitar_links = self.guitar_links.clone();
        session.retain_guitar_links();
        session.musical_context = self.musical_context.normalized();
        session.relationship_reading_json = self.relationship_reading_json.clone();
        session.overview_presentation_json = self
            .overview_unrecognized_presentation_json
            .clone()
            .or_else(|| OverviewPresentation::capture(self).to_json());
        session.catalog_explorations = self.catalog_explorations.clone();
        session.personal_relations = self
            .personal_relations
            .as_ref()
            .map(woodshed_core::personal_relations::PersonalRelationSource::persisted);
        session.active_exploration = Some(self.capture_exploration());
        session.workspace_json = Some(
            self.workspace
                .to_snapshot_json()
                .expect("Woodshed only persists canonical workspace events"),
        );
        session.scope_navigation_json = Some(
            self.persist_scope_navigation()
                .expect("Woodshed scope navigation has a serializable session schema"),
        );
        session
    }

    /// Restore a persisted session (indices clamp; unknown theme names
    /// fall back to the default).
    pub fn apply_persisted(
        &mut self,
        session: &PersistedSession,
        app_settings: AppSettings,
    ) -> Option<crate::workspace::WorkspaceSnapshotError> {
        self.overview_projection = Default::default();
        session.restore(&mut self.stage, &app_settings);
        self.audio_pack = session.audio_pack.clone();
        self.suggestions = suggestions::SuggestionTray {
            ledger: session.suggestions.clone(),
            ..Default::default()
        };
        self.pack_actions.clear();
        self.pack_busy = false;
        self.pack_notice.clear();
        self.arrangement_editor = Default::default();
        self.music_editor = Default::default();
        self.set = session.set.clone();
        self.retained_sets = session.retained_sets.clone();
        self.working_sets = session.working_sets.clone();
        self.musical_context = session.musical_context.normalized();
        self.relationship_reading_json = session.relationship_reading_json.clone();
        self.catalog_explorations = session.catalog_explorations.clone();
        self.personal_relations = session
            .personal_relations
            .clone()
            .map(woodshed_core::personal_relations::PersonalRelationSource::restore);
        self.rehearsal_owner = None;
        self.rehearsal_stage = None;
        self.rehearsal_observed_midi = None;
        self.set_presentations.clear();
        self.overview_unrecognized_presentation_json = session
            .overview_presentation_json
            .as_deref()
            .filter(|json| OverviewPresentation::is_unknown_version(json))
            .map(str::to_owned);
        self.overview_dynamics = overview_dynamics::OverviewDynamics::default();
        self.overview_ambient = overview_atmosphere::OverviewAmbient::default();
        self.overview_movement_controls = false;
        OverviewPresentation::from_json(session.overview_presentation_json.as_deref())
            .unwrap_or_default()
            .apply(self);
        self.overview_notice = None;
        self.card_rename_for = None;
        self.rehearsal_running = false;
        self.rehearsal_pending = false;
        self.rehearsal_epoch = self.rehearsal_epoch.wrapping_add(1);
        self.rehearsal_paused = false;
        self.rehearsal_clock_program = None;
        self.rehearsal_clock_source_order.clear();
        self.practice_clock_commands.clear();
        self.practice_clock_projection = None;
        self.rehearsal_active_frames = 0;
        self.rehearsal_sample_rate = None;
        self.stage_clock_event = None;
        self.stage_clock_contacts.clear();
        self.stage_clock_beat_ticks = 0;
        self.card_timing_notice = None;
        self.rehearsal_observed_card = None;
        self.card_started_ms = None;
        self.audition_notice = None;
        self.pending_auditions.clear();
        self.latest_audition = None;
        self.song = session.song.clone();
        self.looper = session.looper.clone();
        self.loop_captures = session.loop_captures.clone();
        self.recorder_links = session.recorder_links.clone();
        self.guitar_links = session.guitar_links.clone();
        self.loop_purgeable = 0;
        self.loop_purge_confirm = false;
        self.loop_hocket_export = false;
        self.loop_hocket_notice = None;
        self.loop_capture_notice = None;
        self.loop_retained_ids = session
            .loop_captures
            .takes
            .iter()
            .map(|take| take.id)
            .chain(session.recorder_links.active.iter().map(|active| active.id))
            .collect();
        self.loop_admitted = None;
        self.recorder_observation = Default::default();
        self.loop_export_requests.clear();
        self.loop_export_busy = false;
        self.loop_export_notice = None;
        self.loop_export_replace = None;
        self.loop_notice = None;
        self.loop_selected = None;
        self.audio_session = std::sync::Arc::new(());
        self.song_playing = false;
        self.song_recording = false;
        self.song_loop_bars.clear();
        self.audio_requests.clear();
        self.practice_history = session.practice_history.clone();
        self.app_settings = app_settings;
        self.appearance.reset_active();
        self.appearance
            .reset_font_editor(&self.app_settings.appearance);
        if let Some(config) = &session.active_exploration {
            config.apply(&mut self.stage, &mut self.app_settings);
            self.search = TextInput::new(config.search_query.clone());
            self.search_open.set(false);
        }
        self.set_graph_positions.clear();
        self.context_positions.clear();
        self.set_graph_drag_active = false;
        self.set_graph_hidden_relations.clear();
        self.set_graph_relation = None;
        self.related_relation = None;
        self.context_focus = session
            .active_exploration
            .as_ref()
            .and_then(|config| config.context_focus.clone());
        self.arpeggio_source = None;
        self.discovery_notice = None;
        self.scale_source = None;
        self.scale_subject = None;
        self.scale_notice = None;
        self.scale_limit = 4;
        self.pattern_source = None;
        self.scale_pattern = None;
        self.pattern_subject = None;
        self.pattern_notice = None;
        self.approach_source = None;
        self.approach_target = None;
        self.approach_direction = None;
        self.approach_subject = None;
        self.approach_notice = None;
        self.context_disclosed.clear();
        self.card_shape_notice = None;
        self.pitch_motion_anchor = (self.app_settings.stage.set_graph_reading
            == StageGraphReading::PitchMotion)
            .then(|| self.pitch_motion_anchor_choice())
            .flatten();
        // The one bounded migration for sessions written before occurrence
        // identity: Cards gain ids, the legacy single-boolean edge toggle
        // becomes a relation set. Both persist on the next save, and both
        // are idempotent for sessions written after.
        self.set.ensure_card_ids();
        self.app_settings.stage.adopt_legacy_relation_visibility();
        self.section = session.section;
        self.transport.bpm = self
            .app_settings
            .metronome
            .bpm
            .clamp(TRANSPORT_MIN_BPM, TRANSPORT_MAX_BPM);
        self.app_settings.metronome.bpm = self.transport.bpm;
        self.tuning_dd = SelectState::new(self.stage.tuning_idx);
        self.root_dd = SelectState::new(self.stage.root_idx);
        self.set_arrangement_dd = SelectState::new(self.app_settings.stage.set_arrangement.index())
            .with_label("Set arrangement");
        let workspace_error = session.workspace_json.as_deref().and_then(|json| {
            match WoodshedWorkspace::from_snapshot_json(json) {
                Ok(workspace) => {
                    self.workspace = workspace;
                    None
                },
                Err(error) => Some(error),
            }
        });
        if matches!(
            self.section,
            AppSection::Looper | AppSection::Guitar | AppSection::Tools
        ) {
            self.restore_scope_navigation(session.scope_navigation_json.as_deref());
            return workspace_error;
        }
        if workspace_error.is_none() && session.workspace_json.is_some() {
            if let Some(panel) = self.workspace.active_panel() {
                self.show_workspace_panel(panel);
            }
        } else {
            self.select_app_section(session.section);
        }
        self.restore_scope_navigation(session.scope_navigation_json.as_deref());
        workspace_error
    }
}

/// Boxed heterogeneous child view over [`UiState`].
pub type UiChild = Box<dyn AnyView<UiState, (), GenetCtx, GenetElement>>;

fn pill(section: AppSection, active: bool) -> UiChild {
    Box::new(clickable(
        el("span", text(section.label()))
            .attr("class", if active { "pill pill-active" } else { "pill" }),
        move |ui: &mut UiState, _| {
            ui.select_app_section(section);
        },
    ))
}

/// A compact projection of the shared workspace tree. The component's surface renderer can
/// replace this strip later; today this keeps the shared root visibly driven by the same typed
/// tab events without replacing Stage, Rehearsal, or Settings themselves.
fn workspace_strip(ui: &UiState) -> UiChild {
    let active = ui.workspace.active_panel();
    // Reserve the compass, current scope, row padding and overflow trigger.
    // Buttons are 30px plus a 4px gap. Leave room for the resize deadband.
    let panels = WorkspacePanel::ALL;
    let count = if ui.viewport_width <= 0.0 {
        panels.len()
    } else {
        (((ui.viewport_width - 280.) / 34.).floor() as usize).min(panels.len())
    };
    let (shown, hidden) = panels.split_at(count);
    let buttons: Vec<UiChild> = shown.iter().copied().map(|panel| {
        let mark = match panel {
            WorkspacePanel::Overview => "⊞",
            WorkspacePanel::Practice => "♫",
            WorkspacePanel::Set => "☷",
            WorkspacePanel::Related => "◇",
            WorkspacePanel::Arrangement => "▥",
            WorkspacePanel::Settings => "⚙",
        };
        let selected = active == Some(panel);
        Box::new(cambium::icon_button(mark, panel.label(), move |ui: &mut UiState, _| {
            ui.activate_workspace_panel(panel);
        }).attr("class", if selected { "workspace-panel workspace-panel-active" } else { "workspace-panel" })
            .attr("aria-pressed", selected.to_string())) as UiChild
    }).collect();
    let overflow = (!hidden.is_empty()).then(|| cambium::popover_with_icon(
        cambium::Popover::new("Workspace panels", &ui.panel_overflow)
            .with_placement(cambium::PopoverPlacement::BelowEnd)
            .with_trigger_attr("class", "workspace-overflow"),
        Some("⋯"),
        |ui: &mut UiState, event| ui.panel_overflow.apply(event),
        || {
            let choices = hidden.iter().copied().map(|panel| {
                cambium::button(panel.label(), move |ui: &mut UiState, _| {
                    ui.panel_overflow.close();
                    ui.activate_workspace_panel(panel);
                }).attr("aria-pressed", (active == Some(panel)).to_string())
            }).collect::<Vec<_>>();
            Some(Box::new(el("div", choices).attr("class", "workspace-choices")))
        },
    ));
    Box::new(el("div", (
        el("div", (ui.scope_navigation_widget(), ui.scope_trail_widget(), buttons, overflow))
            .attr("class", "workspace-strip"),
        ui.scope_navigation_notice.as_ref().map(|notice| {
            el("span", text(notice.clone()))
                .attr("class", "scope-navigation-notice")
                .attr("role", "alert")
        }),
    )))
}

fn header(ui: &UiState) -> UiChild {
    let tuning_names: Vec<&str> = tunings().iter().map(|t| t.name).collect();
    let tuning_dd = map_state(select(&ui.tuning_dd, &tuning_names), |ui: &mut UiState| {
        &mut ui.tuning_dd
    });
    let root_dd = map_state(select(&ui.root_dd, &ROOT_NAMES), |ui: &mut UiState| {
        &mut ui.root_dd
    });
    Box::new(
        el(
            "div",
            (
                el("span", text("Tuning")).attr("class", "header-label"),
                tuning_dd,
                el("span", ()).attr("class", "header-gap"),
                el("span", text("Root")).attr("class", "header-label"),
                root_dd,
            ),
        )
        .attr("class", "header-row"),
    )
}

fn transport(ui: &UiState) -> UiChild {
    let play_label = if ui.transport.playing { "Stop" } else { "Play" };
    let tuner_label = if ui.tuner_is_listening() {
        "Tuner: on"
    } else if ui.tuner.enabled {
        "Tuner: requested"
    } else {
        "Tuner: off"
    };
    let readout = if matches!(
        ui.audio_availability.output,
        woodshed_core::audio::AudioStreamStatus::Failed(_)
    ) {
        ui.audio_output_status()
    } else if ui.tuner.enabled || ui.tuner_is_listening() {
        ui.tuner_status()
    } else {
        String::new()
    };
    Box::new(
        el(
            "div",
            (
                clickable(
                    el("div", text(play_label)).attr("class", "t-btn"),
                    |ui: &mut UiState, _| {
                        ui.transport.playing = !ui.transport.playing;
                    },
                ),
                clickable(
                    el("div", text("-")).attr("class", "t-btn t-narrow"),
                    |ui: &mut UiState, _| ui.nudge_bpm(-5.0),
                ),
                el("div", text(format!("{:.0} bpm", ui.transport.bpm))).attr("class", "t-readout"),
                clickable(
                    el("div", text("+")).attr("class", "t-btn t-narrow"),
                    |ui: &mut UiState, _| ui.nudge_bpm(5.0),
                ),
                clickable(
                    el("div", text("♪ Hear catalog")).attr("class", "t-btn t-hear"),
                    |ui: &mut UiState, _| ui.request_preview(),
                ),
                el("span", ()).attr("class", "header-gap"),
                clickable(
                    el("div", text(tuner_label)).attr("class", "t-btn"),
                    |ui: &mut UiState, _| {
                        ui.tuner.enabled = !ui.tuner.enabled;
                        if !ui.tuner.enabled {
                            ui.tuner.reading = None;
                        }
                    },
                ),
                el("div", text(readout)).attr("class", "t-readout"),
                ui.audio_error.as_ref().map(|reason| {
                    el("div", text(format!("Audio operation: {reason}")))
                        .attr("class", "audio-notice")
                }),
                el("span", ()).attr("class", "header-gap"),
                clickable(
                    el("div", text("Stage")).attr("class", "t-btn"),
                    |ui: &mut UiState, _| ui.stage_current(None),
                ),
                el("div", text(format!("{} cards", ui.set.cards.len()))).attr("class", "t-readout"),
            ),
        )
        .attr("class", "transport"),
    )
}

fn lens_strip(ui: &UiState) -> UiChild {
    let mut items: Vec<UiChild> = Lens::ALL
        .iter()
        .map(|&lens| {
            let class = if ui.stage_page == StagePage::Catalog && lens == ui.stage.lens {
                "lens lens-active"
            } else {
                "lens"
            };
            Box::new(clickable(
                el("div", text(lens.label())).attr("class", class),
                move |ui: &mut UiState, _| {
                    ui.stage_page = StagePage::Catalog;
                    ui.stage.set_lens(lens);
                },
            )) as UiChild
        })
        .collect();
    let templates_class = if ui.stage_page == StagePage::Templates {
        "lens lens-active"
    } else {
        "lens"
    };
    items.push(Box::new(clickable(
        el("div", text("Sets")).attr("class", templates_class),
        |ui: &mut UiState, _| ui.stage_page = StagePage::Templates,
    )));
    Box::new(el("div", items).attr("class", "lens-strip"))
}

fn sidebar(ui: &UiState) -> UiChild {
    let items: Vec<UiChild> = match ui.stage.lens {
        Lens::Scales => ui
            .stage
            .scales()
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let class = if i == ui.stage.scale_idx {
                    "side-item side-active"
                } else {
                    "side-item"
                };
                Box::new(clickable(
                    el("div", text(s.name)).attr("class", class),
                    move |ui: &mut UiState, _| {
                        ui.stage.select_scale(i);
                    },
                )) as UiChild
            })
            .collect(),
        Lens::Chords => ui
            .stage
            .chords()
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let class = if i == ui.stage.chord_idx {
                    "side-item side-active"
                } else {
                    "side-item"
                };
                let label = if c.symbol.is_empty() {
                    c.name.to_string()
                } else {
                    format!("{} ({})", c.name, c.symbol)
                };
                Box::new(clickable(
                    el("div", text(label)).attr("class", class),
                    move |ui: &mut UiState, _| {
                        ui.stage.select_chord(i);
                    },
                )) as UiChild
            })
            .collect(),
        Lens::Arpeggios => ui
            .stage
            .chords()
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let class = if i == ui.stage.arpeggio_idx {
                    "side-item side-active"
                } else {
                    "side-item"
                };
                let label = if c.symbol.is_empty() {
                    c.name.to_string()
                } else {
                    format!("{} ({})", c.name, c.symbol)
                };
                Box::new(clickable(
                    el("div", text(label)).attr("class", class),
                    move |ui: &mut UiState, _| {
                        ui.stage.select_arpeggio(i);
                    },
                )) as UiChild
            })
            .collect(),
        Lens::Progressions => ui
            .stage
            .progressions()
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let class = if ui.stage.progression_idx == Some(i) {
                    "side-item side-active"
                } else {
                    "side-item"
                };
                Box::new(clickable(
                    el("div", text(p.name)).attr("class", class),
                    move |ui: &mut UiState, _| {
                        ui.stage.select_progression(i);
                    },
                )) as UiChild
            })
            .collect(),
        Lens::Exercises => ui
            .stage
            .exercises()
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let class = if i == ui.stage.exercise_idx {
                    "side-item side-active"
                } else {
                    "side-item"
                };
                Box::new(clickable(
                    el("div", text(e.name)).attr("class", class),
                    move |ui: &mut UiState, _| {
                        ui.stage.select_exercise(i);
                    },
                )) as UiChild
            })
            .collect(),
    };
    Box::new(el("div", items).attr("class", "side"))
}

/// Render a transport lens's board (Arpeggio / Exercise / Progression) on the
/// painted leaf, so it shares the crisp neck, orientation, marker style, and
/// scroll viewport that Scale / Chord use. `controls` sits above the neck (a
/// transport deck or the progression's chord cards); `caption` reads below. The
/// leaf itself is fed by the host from `lens_markers`; here we place it and draw
/// the label overlay from the same markers, so paint and labels agree. The
/// transport's current step is drawn bright by the leaf (its `active`) and its
/// label is brightened to match.
fn leaf_section_board(
    ui: &UiState,
    markers: &[woodshed_core::LensMarker],
    controls: UiChild,
    caption: String,
    aria: String,
) -> UiChild {
    let string_count = ui.stage.string_count();
    let geom = BoardGeom {
        string_count,
        fret_start: ui.stage.fret_start,
        fret_count: ui.stage.fret_count,
        orientation: Orientation::from_name(&ui.app_settings.fretboard.orientation),
    };
    let (w, h) = geom.size_u32();
    let (mw, mh) = geom.marker_size();
    let labels: Vec<UiChild> = markers
        .iter()
        .filter(|m| geom.in_window(m.fret) && m.string_index < string_count)
        .map(|m| {
            let (px, py) = geom.note_pos(m.string_index, m.fret);
            let (lx, ly) = (px - mw / 2.0, py - mh / 2.0);
            let class = if m.is_current {
                "fret-label step"
            } else if m.is_trail {
                // The Exercise's fading trail: dimmed to match its faint marker.
                "fret-label excluded"
            } else {
                "fret-label"
            };
            // A spoken marker: its note, then where it sits (guitar-numbered
            // strings, 1 = highest). The painted neck is invisible to the DOM, so
            // this is how the notes reach assistive tech and a semantic driver.
            let a11y = format!(
                "{}, string {}, fret {}",
                m.label,
                string_count - m.string_index,
                m.fret
            );
            Box::new(
                el("div", text(m.label.clone()))
                    .attr("class", class)
                    .attr("aria-label", a11y)
                    .attr(
                        "style",
                        format!("left:{lx:.1}px; top:{ly:.1}px; width:{mw:.1}px; height:{mh:.1}px"),
                    ),
            ) as UiChild
        })
        .collect();
    Box::new(
        el(
            "div",
            (
                controls,
                el(
                    "div",
                    (
                        custom_leaf::<UiState, ()>(FRETBOARD_LEAF_KEY, w, h),
                        el("div", labels)
                            .attr("class", "label-layer")
                            .attr("style", format!("width:{w}px; height:{h}px")),
                    ),
                )
                .attr("class", board_viewport_class(geom.orientation))
                .attr("aria-label", aria)
                .attr(
                    "style",
                    board_viewport_style(geom.orientation, w, h, ui.viewport_h),
                ),
                el("div", text(caption)).attr("class", "scale-name"),
            ),
        )
        .attr("class", "board"),
    ) as UiChild
}

fn exercise_board_view(ui: &UiState) -> UiChild {
    let state = &ui.stage;
    let board = state.exercise_board();
    let play_label = if state.exercise_playing {
        "Pause"
    } else {
        "Run"
    };
    let deck: UiChild = Box::new(
        el(
            "div",
            (
                clickable(
                    el("div", text(play_label)).attr("class", "t-btn"),
                    |ui: &mut UiState, _| {
                        ui.stage.exercise_playing = !ui.stage.exercise_playing;
                        if !ui.stage.exercise_playing {
                            ui.request(AudioRequest::CancelPreview);
                        }
                    },
                ),
                clickable(
                    el("div", text("Step")).attr("class", "t-btn"),
                    |ui: &mut UiState, _| ui.stage.exercise_advance(),
                ),
                clickable(
                    el("div", text("<")).attr("class", "t-btn t-narrow"),
                    |ui: &mut UiState, _| ui.stage.exercise_nudge_fret(-1),
                ),
                el("div", text(format!("fret {}", board.starting_fret))).attr("class", "t-readout"),
                clickable(
                    el("div", text(">")).attr("class", "t-btn t-narrow"),
                    |ui: &mut UiState, _| ui.stage.exercise_nudge_fret(1),
                ),
            ),
        )
        .attr("class", "transport"),
    );
    let caption = format!(
        "{} — step {}/{} · {}",
        board.name,
        board.step + 1,
        board.total,
        board.description,
    );
    let aria = format!("{} exercise, {} notes", board.name, board.dots.len());
    leaf_section_board(ui, &ui.stage.lens_markers().0, deck, caption, aria)
}

fn progression_board_view(ui: &UiState) -> UiChild {
    let Some(board) = ui.stage.progression_board() else {
        return Box::new(
            el(
                "div",
                el("div", text("Pick a progression from the list.")).attr("class", "placeholder"),
            )
            .attr("class", "board"),
        );
    };
    let terms = ui
        .ontology
        .as_ref()
        .ok()
        .map(ontology::ChordTerms::from_profile)
        .unwrap_or_default();
    let controls = terms.progression_controls(&board, ui.progression_quality);
    let mut caption = format!(
        "{} — {} · fretboard: {}",
        ui.stage.material_name(),
        board.description,
        board.expanded_label,
    );
    if let Err(error) = &ui.ontology {
        caption.push_str(&format!(" · Chord ontology unavailable: {error}"));
    }
    let aria = format!(
        "{} progression, {} chord tones",
        ui.stage.material_name(),
        board.dots.len()
    );
    leaf_section_board(ui, &ui.stage.lens_markers().0, controls, caption, aria)
}

fn arpeggio_board_view(ui: &UiState) -> UiChild {
    use woodshed_core::arpeggio::ArpeggioDirection;
    let state = &ui.stage;
    let board = state.arpeggio_board();
    let dir_label = match board.direction {
        ArpeggioDirection::UpDown => "Up-Down",
        ArpeggioDirection::Up => "Up",
        ArpeggioDirection::Down => "Down",
    };
    let play_label = if state.arpeggio_playing {
        "Pause"
    } else {
        "Run"
    };
    let deck: UiChild = Box::new(
        el(
            "div",
            (
                clickable(
                    el("div", text(play_label)).attr("class", "t-btn"),
                    |ui: &mut UiState, _| {
                        ui.stage.arpeggio_playing = !ui.stage.arpeggio_playing;
                        if !ui.stage.arpeggio_playing {
                            ui.request(AudioRequest::CancelPreview);
                        }
                    },
                ),
                clickable(
                    el("div", text("Step")).attr("class", "t-btn"),
                    |ui: &mut UiState, _| ui.stage.arpeggio_advance(),
                ),
                clickable(
                    el("div", text(dir_label)).attr("class", "t-btn"),
                    |ui: &mut UiState, _| ui.stage.arpeggio_cycle_direction(),
                ),
                clickable(
                    el("div", text(board.inversion_label.clone())).attr("class", "t-btn"),
                    |ui: &mut UiState, _| ui.stage.arpeggio_cycle_inversion(),
                ),
                clickable(
                    el("div", text("<")).attr("class", "t-btn t-narrow"),
                    |ui: &mut UiState, _| {
                        let b = ui.stage.arpeggio_board();
                        let prev = (b.position_idx + b.shape_count - 1) % b.shape_count;
                        ui.stage.arpeggio_select_position(prev);
                    },
                ),
                el(
                    "div",
                    text(format!(
                        "shape {}/{}",
                        board.position_idx + 1,
                        board.shape_count
                    )),
                )
                .attr("class", "t-readout"),
                clickable(
                    el("div", text(">")).attr("class", "t-btn t-narrow"),
                    |ui: &mut UiState, _| {
                        let b = ui.stage.arpeggio_board();
                        let next = (b.position_idx + 1) % b.shape_count;
                        ui.stage.arpeggio_select_position(next);
                    },
                ),
            ),
        )
        .attr("class", "transport"),
    );
    let caption = format!(
        "{} — frets {}-{}, step {}/{}",
        state.material_name(),
        board.start_fret,
        board.start_fret + woodshed_core::arpeggio::ARP_SHAPE_SPAN,
        board.step + 1,
        board.walk_len,
    );
    let aria = format!(
        "{} arpeggio, {} notes",
        state.material_name(),
        board.dots.len()
    );
    leaf_section_board(ui, &ui.stage.lens_markers().0, deck, caption, aria)
}

/// Every fretboard sits in a `.board-viewport`: an overflow container that also
/// serves as its overlay's containing block, so the leaf and its absolute
/// label/card layers clip and scroll as one. Shared by all four board lenses.
fn board_viewport_class(_orientation: Orientation) -> &'static str {
    "board-viewport"
}

/// The viewport's inline size + which axis scrolls. A horizontal neck runs along
/// x: the flex column bounds its width, so `overflow-x:auto` scrolls the excess
/// frets while its short height is pinned exactly — a wide range fits the pane and
/// scrolls instead of pushing the layout. A vertical neck runs along y, where the
/// row gives no natural height bound, so the host-reported window height bounds
/// it: a tall neck is capped and `overflow-y:auto` scrolls it internally, while a
/// neck shorter than the cap keeps its own height. `avail_h` is the window's
/// logical height (0 = not yet reported → the board keeps its natural height).
fn board_viewport_style(orientation: Orientation, w: u32, h: u32, avail_h: f32) -> String {
    match orientation {
        Orientation::Horizontal => {
            format!("height:{h}px; overflow-x:auto; overflow-y:hidden;")
        },
        Orientation::Vertical => {
            // The board's share of the window, leaving room for the header, lens
            // strip, deck, and caption. Below the cap the neck uses its own height,
            // so a short neck shows no needless scrollbar.
            let cap = (avail_h * 0.60).round() as u32;
            if avail_h > 0.0 && cap > 0 && h > cap {
                format!("width:{w}px; height:{cap}px; overflow-y:auto; overflow-x:hidden;")
            } else {
                format!("width:{w}px;")
            }
        },
    }
}

/// A pinned marker's detail card. Cards flow in a wrapping strip under the
/// board (never overlapping each other or the neck — the old marker-anchored
/// popovers stacked illegibly when adjacent markers were pinned). Shows note +
/// octave, scale degree + interval, the string/fret, Play, and an unpin ×.
fn note_card(d: &woodshed_core::FretDot, string_count: usize) -> UiChild {
    let title = format!("{}{}", d.label, d.octave);
    let sub = if d.degree.is_empty() {
        d.interval_name.clone()
    } else {
        format!("{} · {}", d.degree, d.interval_name)
    };
    // Guitar-style numbering: string 1 is the highest (largest index).
    let pos = format!("string {} · fret {}", string_count - d.string_index, d.fret);
    let freq = d.frequency;
    let (si, fret) = (d.string_index, d.fret);
    Box::new(
        el(
            "div",
            (
                el(
                    "div",
                    (
                        el("span", text(title)).attr("class", "note-card-title"),
                        clickable(
                            el("span", text("×")).attr("class", "note-card-close"),
                            move |ui: &mut UiState, _| ui.toggle_pin(si, fret),
                        ),
                    ),
                )
                .attr("class", "note-card-head"),
                el("div", text(sub)).attr("class", "note-card-row"),
                el("div", text(pos)).attr("class", "note-card-row"),
                clickable(
                    el("div", text("♪ Play")).attr("class", "note-card-play"),
                    move |ui: &mut UiState, _| ui.request(AudioRequest::PreviewNote(freq)),
                ),
            ),
        )
        .attr("class", "note-card"),
    ) as UiChild
}

pub(super) fn board(ui: &UiState) -> UiChild {
    let state = &ui.stage;
    if state.lens == Lens::Arpeggios {
        return arpeggio_board_view(ui);
    }
    if state.lens == Lens::Progressions {
        return progression_board_view(ui);
    }
    if state.lens == Lens::Exercises {
        return exercise_board_view(ui);
    }
    let dot_list = ui.comparison_dots();
    let [card, candidate] = ui.layers();
    let string_count = state.string_count();
    // The board is painted by a Sprigging leaf (crisp strings/wires/nut/inlays
    // and coloured markers). Over it sit two CSS layers: the note labels (each a
    // click target that pins its detail card — multi-pin, so clicking toggles)
    // and the pinned cards. Positions come from the leaf's own marker geometry so
    // overlay and paint align.
    let geom = BoardGeom {
        string_count,
        fret_start: state.fret_start,
        fret_count: state.fret_count,
        orientation: Orientation::from_name(&ui.app_settings.fretboard.orientation),
    };
    let (w, h) = geom.size_u32();
    let (mw, mh) = geom.marker_size();
    let labels: Vec<UiChild> = dot_list
        .iter()
        .map(|d| {
            let (si, fret) = (d.string_index, d.fret);
            let (px, py) = geom.note_pos(si, fret);
            let lx = px - mw / 2.0;
            let ly = py - mh / 2.0;
            // While drawing, a marker on the path shows its step number instead
            // of its note name, so the order reads without playing it. A path may
            // revisit a note, so its indices join ("2,5").
            let steps: Vec<String> = state
                .authored_path
                .iter()
                .enumerate()
                .filter(|(_, &p)| p == (si, fret))
                .map(|(i, _)| (i + 1).to_string())
                .collect();
            let numbered = state.draw_mode && !steps.is_empty();
            let label_text = if numbered {
                steps.join(",")
            } else {
                d.label.clone()
            };
            let class = if numbered {
                "fret-label step"
            } else if ui.comparison.highlight
                == Some(woodshed_core::comparisons::pitch_class(d.frequency))
            {
                "fret-label cmp-lit"
            } else if candidate.contains(&(si, fret)) && card.contains(&(si, fret)) {
                "fret-label cmp-both"
            } else if candidate.contains(&(si, fret)) {
                "fret-label cmp-next"
            } else if card.contains(&(si, fret)) {
                "fret-label cmp-card"
            } else if state
                .chosen_position()
                .is_some_and(|p| !p.contacts.contains(&(si, fret)))
            {
                "fret-label cmp-dim"
            } else if ui.is_pinned(si, fret) {
                "fret-label pinned"
            } else {
                "fret-label"
            };
            // A marker is a real, named button in the accessibility tree: the
            // paint gives no semantics, so the spoken note/role/place rides here
            // as an aria-label (also what a semantic driver resolves it by).
            let mut a11y = woodshed_core::marker_a11y_label(d, string_count);
            if card.contains(&(si, fret)) {
                a11y.push_str(", selected Card")
            }
            if candidate.contains(&(si, fret)) {
                a11y.push_str(", candidate")
            }
            Box::new(clickable(
                el("div", text(label_text))
                    .attr("class", if d.is_root {
                        format!("{class} fret-root")
                    } else {
                        class.to_owned()
                    })
                    .attr("role", "button")
                    .attr("aria-label", a11y)
                    .attr(
                        "style",
                        format!("left:{lx:.1}px; top:{ly:.1}px; width:{mw:.1}px; height:{mh:.1}px"),
                    ),
                move |ui: &mut UiState, _| ui.board_marker_click(si, fret),
            )) as UiChild
        })
        .collect();
    // Pinned cards flow in a wrapping strip below the neck — never overlapping
    // each other (adjacent pins used to stack their popovers) and never hiding
    // the board.
    let cards: Vec<UiChild> = ui
        .pinned_markers
        .iter()
        .filter_map(|&(si, fret)| {
            dot_list
                .iter()
                .find(|d| d.string_index == si && d.fret == fret)
                .map(|d| note_card(d, string_count))
        })
        .collect();
    let card_strip = (!cards.is_empty()).then(|| el("div", cards).attr("class", "note-card-strip"));
    Box::new(
        el(
            "div",
            (
                // The board sits in a scroll viewport: the leaf keeps its natural
                // size (a wide neck is wider than the pane), and the viewport —
                // an overflow container that is also the overlay's containing
                // block — clips and scrolls the leaf and its absolute label
                // layer together. So an arbitrary fret range fits the pane and
                // the neck scrolls, instead of the board pushing the layout wide.
                el(
                    "div",
                    (
                        custom_leaf::<UiState, ()>(FRETBOARD_LEAF_KEY, w, h),
                        // The overlay layer spans the whole board, not just its
                        // auto content box: a lifted layer fully inside the
                        // viewport clip has that clip dropped (so its markers would
                        // escape), but a full-board box spills the clip and keeps
                        // it, so the labels clip and scroll with the leaf.
                        el("div", labels)
                            .attr("class", "label-layer")
                            .attr("style", format!("width:{w}px; height:{h}px")),
                    ),
                )
                .attr("class", board_viewport_class(geom.orientation))
                // Names the neck as a region so assistive tech announces which
                // board this is before the player steps through its notes.
                .attr(
                    "aria-label",
                    format!(
                        "{} fretboard, {} notes, frets {}\u{2013}{}",
                        state.material_name(),
                        dot_list.len(),
                        state.fret_start,
                        state.fret_count
                    ),
                )
                .attr(
                    "style",
                    board_viewport_style(geom.orientation, w, h, ui.viewport_h),
                ),
                card_strip,
                el(
                    "div",
                    (
                        clickable(
                            el(
                                "div",
                                text(if state.scale_run_playing {
                                    "■ Stop"
                                } else {
                                    "♪ Run"
                                }),
                            )
                            .attr("class", "run-btn"),
                            |ui: &mut UiState, _| {
                                ui.stage.toggle_scale_run();
                                if !ui.stage.scale_run_playing {
                                    ui.request(AudioRequest::CancelPreview);
                                }
                            },
                        ),
                        clickable(
                            el("div", text("Path")).attr(
                                "class",
                                if state.path_shown {
                                    "run-btn path-on"
                                } else {
                                    "run-btn"
                                },
                            ),
                            |ui: &mut UiState, _| ui.stage.toggle_path(),
                        ),
                        clickable(
                            el(
                                "div",
                                text(if state.draw_mode {
                                    format!("Draw ({})", state.authored_path.len())
                                } else {
                                    "Draw".to_string()
                                }),
                            )
                            .attr(
                                "class",
                                if state.draw_mode {
                                    "run-btn draw-on"
                                } else {
                                    "run-btn"
                                },
                            ),
                            |ui: &mut UiState, _| ui.stage.toggle_draw_mode(),
                        ),
                        // Path-editing tools: appear once you're drawing or have
                        // a drawn path. Retrograde, rotate the start, undo, clear.
                        (state.draw_mode || !state.authored_path.is_empty()).then(|| {
                            el(
                                "div",
                                (
                                    clickable(
                                        el("div", text("Undo")).attr("class", "draw-tool"),
                                        |ui: &mut UiState, _| ui.stage.undo_path(),
                                    ),
                                    clickable(
                                        el("div", text("Reverse")).attr("class", "draw-tool"),
                                        |ui: &mut UiState, _| ui.stage.reverse_path(),
                                    ),
                                    clickable(
                                        el("div", text("Rotate")).attr("class", "draw-tool"),
                                        |ui: &mut UiState, _| ui.stage.rotate_path(),
                                    ),
                                    // Move the shape a whole octave, which keeps
                                    // every note's pitch class — so it stays on
                                    // the material's tones. The spider's move.
                                    // Shown only when it fits: on the default
                                    // 12-fret neck an octave rarely does, and a
                                    // button that silently no-ops is worse than
                                    // no button.
                                    state.can_shift_path(-12).then(|| {
                                        clickable(
                                            el("div", text("8ve -")).attr("class", "draw-tool"),
                                            |ui: &mut UiState, _| ui.stage.shift_path(-12),
                                        )
                                    }),
                                    state.can_shift_path(12).then(|| {
                                        clickable(
                                            el("div", text("8ve +")).attr("class", "draw-tool"),
                                            |ui: &mut UiState, _| ui.stage.shift_path(12),
                                        )
                                    }),
                                    clickable(
                                        el("div", text("Clear")).attr("class", "draw-tool"),
                                        |ui: &mut UiState, _| ui.stage.clear_path(),
                                    ),
                                    // Save closes the loop: the drawn path
                                    // becomes a card you can rehearse.
                                    clickable(
                                        el("div", text("Save")).attr("class", "draw-tool save"),
                                        |ui: &mut UiState, _| ui.save_drawn_path(),
                                    ),
                                ),
                            )
                            .attr("class", "draw-tools")
                        }),
                        el(
                            "div",
                            text(format!(
                                "{} — {} positions",
                                state.material_name(),
                                dot_list.len()
                            )),
                        )
                        .attr("class", "scale-name"),
                        (!ui.pinned_markers.is_empty()).then(|| {
                            clickable(
                                el(
                                    "div",
                                    text(format!("Close {} cards", ui.pinned_markers.len())),
                                )
                                .attr("class", "clear-pins"),
                                |ui: &mut UiState, _| ui.clear_pins(),
                            )
                        }),
                    ),
                )
                .attr("class", "board-caption"),
            ),
        )
        .attr("class", "board"),
    )
}

/// Expanding an occurrence reveals its retained realization on the Stage board;
/// collapsing it returns to catalog exploration without modifying either owner.
fn stage_board(ui: &UiState) -> UiChild {
    if ui.selected_card_board_visible() {
        rehearsal::card_board(ui)
    } else {
        board(ui)
    }
}

/// Read-only material context for a Card scope visit. The Card is resolved by
/// its owner and stable occurrence id; the live Stage catalog remains separate.
fn card_context_view(ui: &UiState) -> Option<UiChild> {
    let visit = ui.current_scope_visit()?;
    let contextual_navigation::WoodshedScopePlace::CardOccurrence { owner, card: id } = visit.place
    else {
        return None;
    };
    let set = ui.working_sets.get(owner, &ui.set)?;
    let card = set.cards.iter().find(|card| card.id == id)?;
    let owner_name = ui
        .working_sets
        .summaries(&ui.set)
        .into_iter()
        .find(|summary| summary.id == owner)?
        .name;
    Some(context_card::view(owner, &owner_name, card))
}

fn stage_screen(ui: &UiState) -> UiChild {
    if ui.editing_pair().is_some() {
        return Box::new(
            el("div", passages::panel(ui)).attr("class", "stage-screen join-workbench"),
        );
    }
    if ui.stage_page == StagePage::Templates {
        return Box::new(
            el(
                "div",
                (
                    header(ui),
                    card_context_view(ui),
                    lens_strip(ui),
                    templates::screen(ui),
                    set_tray::view(ui),
                ),
            )
            .attr("class", "stage-screen stage-screen-flow"),
        );
    }
    let controls = el(
        "div",
        (header(ui), transport(ui), instances::staging_targets(ui)),
    )
    .attr("class", "join-bar");
    let body: UiChild = if rail_layout(ui) {
        let catalog = el("div", (lens_strip(ui), sidebar(ui))).attr("class", "join-catalog");
        let center = el(
            "div",
            (
                stage_board(ui),
                comparison::positions(ui),
                comparison::readout(ui),
                passages::panel(ui),
            ),
        )
        .attr("class", "join-center");
        let rail = el(
            "div",
            (
                el(
                    "div",
                    (
                        el("div", text(format!("Set  ·  {} cards", ui.set.cards.len())))
                            .attr("class", "join-title"),
                        passages::button("Rehearse", |u| {
                            if !u.set.cards.is_empty() {
                                u.select_app_section(AppSection::Rehearsal);
                            }
                        }),
                    ),
                )
                .attr("class", "join-rail-head"),
                set_tray::sequence(ui),
            ),
        )
        .attr("class", "join-rail");
        let clock = ui
            .app_settings
            .stage
            .related
            .show_neighborhood
            .then(|| note_clock::note_clock_face(ui))
            .flatten()
            .map(|face| el("div", note_clock::view(&face)).attr("class", "join-clock"));
        let next = el("div", (clock, comparison::panel(ui), related::panel(ui)))
            .attr("class", "join-next");
        Box::new(el("div", (catalog, center, rail, next)).attr("class", "join-body"))
    } else {
        let extras = ui.board_layout() != BoardLayout::FullCanvas;
        Box::new(
            el(
                "div",
                (
                    lens_strip(ui),
                    stage_board(ui),
                    comparison::positions(ui),
                    comparison::readout(ui),
                    set_tray::sequence(ui),
                    passages::panel(ui),
                    comparison::panel(ui),
                    extras.then(|| el("div", sidebar(ui)).attr("class", "side-strip")),
                    extras.then(|| related::panel(ui)),
                ),
            )
            .attr("class", "join-stack"),
        )
    };
    Box::new(
        el(
            "div",
            (controls, card_context_view(ui), body, set_tray::view(ui)),
        )
        .attr("class", "stage-screen"),
    )
}

fn rail_layout(ui: &UiState) -> bool {
    ui.stage_page != StagePage::Templates
        && matches!(
            (ui.board_layout(), ui.viewport),
            (BoardLayout::TwoPane, ViewportClass::Wide)
        )
}

fn tab_content(ui: &UiState) -> UiChild {
    let content = match ui.section {
        AppSection::Stage => match ui.workspace.active_panel() {
            Some(WorkspacePanel::Overview) if ui.relationship_open => relationship::screen(ui),
            Some(WorkspacePanel::Overview) => overview::screen(ui),
            Some(WorkspacePanel::Arrangement) => music_editor::screen(ui),
            Some(WorkspacePanel::Related) => {
                Box::new(el("div", related::panel(ui)).attr("class", "related-workspace"))
            },
            _ => return stage_screen(ui),
        },
        AppSection::Rehearsal => rehearsal::screen(ui),
        AppSection::Looper => looper::screen(ui),
        AppSection::Guitar => guitar::screen(ui),
        AppSection::Tools => tools::screen(ui),
        AppSection::Settings => settings::screen(ui),
    };
    // Flowing screens share a bounded page viewport. Their local components
    // own only their internal layout, not window-height or page-scroll policy.
    Box::new(el("div", content).attr("class", "workspace-screen"))
}

/// The corpus search field + its results dropdown — a small always-on
/// field in the nav row (no toolbar reorganization). Typing recomputes
/// the results; clicking one jumps to its lens/tab.
fn search_view(ui: &UiState) -> UiChild {
    let open = ui.search_open.clone();
    let field = map_state(
        on_focus(
            text_field_typed(&ui.search),
            move |_: &mut TextInput, event: FocusEvent| {
                if event.phase == FocusPhase::Gained {
                    open.set(true);
                }
            },
        ),
        |ui: &mut UiState| &mut ui.search,
    );
    let query = ui.search.text().to_string();
    let (root, needle) = woodshed_core::search::keyed_query(&query);
    let results = search_corpus(needle, 8);
    let list = (ui.search_open.get() && !results.is_empty()).then(|| {
        let items: Vec<UiChild> = results
            .into_iter()
            .map(|r| {
                let hit = r.hit;
                let root = root.filter(|_| {
                    matches!(
                        hit,
                        SearchHit::Scale(_) | SearchHit::Chord(_) | SearchHit::Arpeggio(_)
                    )
                });
                let label = if let Some(i) = root {
                    format!("{} {}", ROOT_NAMES[i], r.label)
                } else {
                    r.label
                };
                Box::new(clickable(
                    el(
                        "div",
                        (
                            el("span", text(label)).attr("class", "search-label"),
                            el("span", text(r.kind)).attr("class", "search-kind"),
                        ),
                    )
                    .attr("class", "search-item"),
                    move |ui: &mut UiState, _| {
                        if let Some(i) = root {
                            ui.root_dd.selected = i;
                            ui.stage.set_root(i)
                        }
                        ui.apply_search_hit(hit)
                    },
                )) as UiChild
            })
            .collect();
        el("div", items)
            .attr("class", "search-list")
            .attr("style", "position: absolute; top: 100%; right: 0;")
    });
    // The field renders its buffer as element content, so it has no native
    // placeholder; overlay a hint while the query is empty. It is pointer-transparent
    // (see `.search-hint`), so clicking the hint still focuses the field.
    let hint = query
        .is_empty()
        .then(|| el("div", text("Search catalog")).attr("class", "search-hint"));
    Box::new(
        el("div", (field, hint, list))
            .attr("class", "search-wrap")
            .attr("style", "position: relative;"),
    )
}

/// Shared product root. Desktop hosts add CSD chrome and resize affordances;
/// browser hosts supply neither. Boxed so hosts can name the runner view type.
pub fn stage_root(ui: &UiState) -> UiChild {
    // The persona gate stands in front of everything, because everything behind
    // it is unread: the practice session is sealed to a persona nobody has
    // named yet. See `crate::persona`.
    if let Some(pick) = &ui.persona {
        return crate::persona::persona_gate(pick);
    }
    if ui.appearance.workshop_open {
        return crate::appearance::workshop_screen(ui);
    }
    let music_context =
        ui.workspace.active_panel() == Some(WorkspacePanel::Arrangement) && !ui.music_editor.legacy;
    let mut nav: Vec<UiChild> = AppSection::ALL
        .iter()
        .map(|&section| {
            pill(
                section,
                section == ui.section
                    && !(ui.workspace.active_panel() == Some(WorkspacePanel::Overview)
                        && ui.section == AppSection::Stage),
            )
        })
        .collect();
    nav.push(Box::new(el("div", ()).attr("class", "nav-spacer")));
    nav.extend(crate::persona::unsaved_notice(ui));
    nav.push(search_view(ui));
    Box::new(
        el(
            "div",
            (
                workspace_strip(ui),
                (!music_context).then(|| el("div", nav).attr("class", "pills")),
                ui.practice_save_notice
                    .as_ref()
                    .filter(|_| !ui.practice_close_pending)
                    .map(|notice| {
                        el("div", text(notice.clone()))
                            .attr("class", "practice-save-notice")
                            .attr("role", "alert")
                    }),
                ui.card_timing_notice.as_ref().map(|notice| {
                    el("div", text(format!("Card audio unavailable: {notice}")))
                        .attr("class", "card-timing-notice")
                        .attr("role", "status")
                }),
                ui.audition_notice.as_ref().map(|notice| {
                    el("div", text(format!("Audition unavailable: {notice}")))
                        .attr("class", "audition-notice")
                        .attr("role", "status")
                }),
                tab_content(ui),
            ),
        )
        .attr(
            "class",
            format!("root {} {}", ui.board_layout().class(), ui.viewport.class()),
        ),
    )
}

#[cfg(test)]
mod evidence_tests {
    use super::*;
    use workbench::{DropTarget, Edge, TileEvent};

    fn staged_set() -> UiState {
        let mut ui = UiState::new();
        ui.stage_current(None);
        ui
    }

    #[test]
    fn related_workspace_uses_page_width_instead_of_sidebar_width() {
        let mut ui = UiState::new();
        ui.activate_workspace_panel(WorkspacePanel::Related);
        let mut host = cambium_genet_winit_host::Harness::new(
            crate::theme::slate_stage_css(),
            ui,
            stage_root as fn(&UiState) -> UiChild,
        );
        host.layout_at(1180.0, 900.0);
        let panel = host.with_dom(|dom| {
            taproot::matching_classes(dom, &taproot::Selector::class("related-panel"))[0]
        });
        let (_, _, width, _) = host.painted_rect(panel).unwrap();
        assert!(width > 1000.0, "full Related workspace width: {width}");
    }

    #[test]
    fn expanded_card_hear_freezes_selected_realization_without_changing_set_truth() {
        let mut ui = UiState::new();
        ui.stage.set_lens(Lens::Chords);
        ui.stage_current(None);
        ui.step_card_shape(1);
        let before = serde_json::to_value(&ui.set).unwrap();
        let expected = ui
            .stage
            .card_sounding_pitches_at_tempo(&ui.set.cards[0], ui.transport.bpm)
            .unwrap();
        ui.stage.set_root(3);
        assert_ne!(
            ui.stage.voicing_preview().0,
            expected.0,
            "live catalog focus differs from retained Card"
        );
        assert_eq!(ui.section, AppSection::Stage);
        ui.request_card_preview();
        assert_eq!(serde_json::to_value(&ui.set).unwrap(), before);
        let Some(AudioRequest::CardPreview(request)) = ui.audio_requests.last() else {
            panic!("frozen source-bound Card preview");
        };
        assert_eq!(request.preview, expected);
        assert!(ui.card_preview_is_current(request));
    }

    #[test]
    fn expanded_stage_board_keeps_catalog_and_marks_selected_shape() {
        let mut ui = UiState::new();
        ui.stage.set_lens(Lens::Chords);
        ui.stage_current(None);
        ui.step_card_shape(1);
        ui.set_tray_expanded = true;
        ui.set_graph_card_expanded = true;
        let card = &ui.set.cards[0];
        let count = ui.stage.dots_for_card(card).len();
        assert!(count > 0 && count < ui.stage.dots().len());
        let label = format!("{} fretboard, {} notes", card.label, count);
        let before = serde_json::to_value(&ui.set).unwrap();
        ui.stage.set_root(3);
        let catalog = ui.stage.catalog_id();
        let mut host =
            cambium_genet_winit_host::Harness::new("", ui, stage_board as fn(&UiState) -> UiChild);
        host.layout_at(1000.0, 700.0);
        let selector = taproot::Selector::class("fretboard-stack").with_attr("aria-label", &label);
        assert!(host.resolve(&selector).is_none());
        assert_eq!(host.state().layers()[0].len(), count);
        host.update(|ui| ui.set_graph_card_expanded = false);
        assert!(host.resolve(&selector).is_none());
        assert_eq!(host.state().stage.catalog_id(), catalog);
        assert_eq!(serde_json::to_value(&host.state().set).unwrap(), before);
    }

    #[test]
    fn search_reveals_practice_from_every_other_workspace() {
        for panel in [
            WorkspacePanel::Overview,
            WorkspacePanel::Related,
            WorkspacePanel::Set,
        ] {
            let mut ui = UiState::new();
            ui.activate_workspace_panel(panel);
            ui.apply_search_hit(SearchHit::Chord(0));
            assert_eq!(ui.workspace.active_panel(), Some(WorkspacePanel::Practice));
            assert_eq!(ui.section, AppSection::Stage);
            assert_eq!(ui.stage.lens, Lens::Chords);
        }
    }

    #[test]
    fn recipe_search_reveals_and_reopens_the_numbered_set_workspace() {
        let mut ui = UiState::new();
        ui.activate_workspace_panel(WorkspacePanel::Overview);
        ui.apply_search_hit(SearchHit::Recipe(0));
        assert!(!ui.set.cards.is_empty());
        assert_eq!(ui.workspace.active_panel(), Some(WorkspacePanel::Set));
        assert_eq!(ui.section, AppSection::Rehearsal);
        let saved = ui.to_persisted();
        let mut reopened = UiState::new();
        assert!(
            reopened
                .apply_persisted(&saved, ui.app_settings.clone())
                .is_none()
        );
        assert_eq!(reopened.workspace.active_panel(), Some(WorkspacePanel::Set));
        assert_eq!(reopened.section, AppSection::Rehearsal);
        assert_eq!(
            serde_json::to_value(&reopened.set).unwrap(),
            serde_json::to_value(&ui.set).unwrap()
        );
    }

    #[test]
    fn cancelled_and_stale_terminal_drags_release_the_host_tail() {
        let mut ui = staged_set();
        let snapshot = set_graph_snapshot(&ui);
        let instance = snapshot.items()[0].0;
        let event = |phase| {
            GraphCanvasEvent::Drag(cambium::GraphCanvasNodeDrag {
                id: instance,
                phase,
                position: (0.3, 0.7),
            })
        };
        ui.handle_set_graph_event(&snapshot, event(cambium::PointerPhase::Move));
        assert!(ui.set_graph_drag_active);
        ui.handle_set_graph_event(&snapshot, event(cambium::PointerPhase::Cancel));
        assert!(!ui.set_graph_drag_active);
        ui.handle_set_graph_event(&snapshot, event(cambium::PointerPhase::Move));
        assert!(ui.set_graph_drag_active);
        ui.stage_current(None);
        ui.handle_set_graph_event(&snapshot, event(cambium::PointerPhase::Up));
        assert!(
            !ui.set_graph_drag_active,
            "stale scene still releases terminal gesture"
        );
    }

    #[test]
    fn context_focus_is_separate_from_audition_and_set_add() {
        let mut ui = UiState::new();
        ui.stage.set_lens(Lens::Chords);
        let target = woodshed_core::harmony::KeyedCatalogRef::from_material(
            &woodshedding::rehearsal::Material::Chord {
                name: "Major".into(),
                root: woodshedding::pitch::PitchClass::new(0),
            },
        )
        .expect("catalog chord");
        let before = ui.set.cards.len();

        assert!(ui.focus_context_catalog(target.clone()));
        assert_eq!(ui.context_focus.as_ref(), Some(&target));
        assert_eq!(ui.set.cards.len(), before);

        ui.audition_context_focus();
        assert!(matches!(
            ui.audio_requests.first(),
            Some(AudioRequest::Audition(_))
        ));
        assert_eq!(ui.set.cards.len(), before);

        // A later board change cannot redirect the focused audition.
        ui.stage.select_chord(
            ui.stage
                .chords()
                .iter()
                .position(|chord| chord.name == "Minor")
                .expect("minor chord"),
        );
        ui.audition_context_focus();
        assert_eq!(ui.stage.catalog_id().as_deref(), Some("chord:Major"));

        ui.add_context_focus_to_set();
        assert_eq!(ui.set.cards.len(), before + 1);
    }

    #[test]
    fn stale_context_activation_cannot_change_focus_or_positions() {
        let mut ui = staged_set();
        ui.app_settings.stage.set_graph_reading = StageGraphReading::CircleOfFifths;
        let snapshot = set_graph_snapshot(&ui);
        let context = snapshot
            .nodes
            .iter()
            .find_map(|node| match &node.id {
                StageNodeId::Catalog(keyed) => Some(keyed.clone()),
                StageNodeId::Card(_) => None,
            })
            .expect("context node");
        let mut stale_epoch = snapshot.epoch();
        stale_epoch.0 = stale_epoch.0.saturating_add(1);
        let stale = StageInstanceRef {
            epoch: stale_epoch,
            instance: snapshot
                .instance_of_node(&StageNodeId::Catalog(context))
                .unwrap(),
        };
        ui.handle_set_graph_event(&snapshot, GraphCanvasEvent::Activate(stale));
        assert!(ui.context_focus.is_none());
        assert!(ui.context_positions.is_empty());
    }

    #[test]
    fn changing_reading_releases_context_and_card_positions() {
        let mut ui = staged_set();
        ui.set_graph_positions
            .insert(ui.set.cards[0].id, (0.2, 0.8));
        ui.context_positions
            .insert("chord:Major@pc:0".into(), (0.8, 0.2));
        ui.context_focus = Some(KeyedCatalogRef {
            formula_id: "chord:Major".into(),
            root: woodshedding::pitch::PitchClass::new(0),
        });
        ui.set_graph_reading(StageGraphReading::CircleOfFifths);
        assert!(ui.set_graph_positions.is_empty());
        assert!(ui.context_positions.is_empty());
        assert!(ui.context_focus.is_none());
    }

    #[test]
    fn context_activation_retains_the_disclosed_neighborhood() {
        let mut ui = staged_set();
        ui.app_settings.stage.set_graph_reading = StageGraphReading::CircleOfFifths;
        let first = set_graph_snapshot(&ui);
        let target = first
            .nodes
            .iter()
            .find_map(|node| match &node.id {
                StageNodeId::Catalog(keyed) => Some(keyed.clone()),
                StageNodeId::Card(_) => None,
            })
            .expect("context node");
        let instance = first
            .instance_of_node(&StageNodeId::Catalog(target.clone()))
            .unwrap();
        let first_swatch = set_graph_swatch_from_snapshot(&first, &ui, true);
        let old_context = first
            .nodes
            .iter()
            .filter_map(|node| match &node.id {
                StageNodeId::Catalog(keyed) => {
                    let instance = first.instance_of_node(&node.id)?;
                    let reference = StageInstanceRef {
                        epoch: first.epoch(),
                        instance,
                    };
                    let position = first_swatch
                        .graph
                        .nodes
                        .iter()
                        .find(|item| item.id == reference)?
                        .position;
                    Some((keyed.clone(), position))
                },
                StageNodeId::Card(_) => None,
            })
            .collect::<Vec<_>>();
        for (keyed, position) in &old_context {
            ui.context_positions.insert(keyed.wire_key(), *position);
        }
        ui.handle_set_graph_event(
            &first,
            GraphCanvasEvent::Activate(StageInstanceRef {
                epoch: first.epoch(),
                instance,
            }),
        );
        let second = set_graph_snapshot(&ui);
        assert!(
            second
                .nodes
                .iter()
                .any(|node| node.id == StageNodeId::Catalog(target.clone()))
        );
        assert!(second.nodes.len() > first.nodes.len());
        let second_swatch = set_graph_swatch_from_snapshot(&second, &ui, true);
        for (keyed, position) in old_context {
            let instance = second
                .instance_of_node(&StageNodeId::Catalog(keyed.clone()))
                .unwrap();
            let reference = StageInstanceRef {
                epoch: second.epoch(),
                instance,
            };
            assert_eq!(
                second_swatch
                    .graph
                    .nodes
                    .iter()
                    .find(|item| item.id == reference)
                    .unwrap()
                    .position,
                position
            );
        }
        assert!(!ui.context_disclosed.is_empty());
    }

    #[test]
    fn workspace_panels_route_to_existing_product_surfaces() {
        let mut ui = UiState::new();
        ui.activate_workspace_panel(WorkspacePanel::Set);
        assert_eq!(ui.section, AppSection::Rehearsal);

        ui.activate_workspace_panel(WorkspacePanel::Related);
        assert_eq!(ui.section, AppSection::Stage);
        assert!(ui.related_expanded);

        ui.activate_workspace_panel(WorkspacePanel::Settings);
        assert_eq!(ui.section, AppSection::Settings);
    }

    #[test]
    fn workspace_split_activation_routes_the_selected_panel() {
        let mut ui = UiState::new();
        assert_eq!(
            ui.apply_workspace_event(WorkspaceEvent::Tile(TileEvent::Dragged {
                tile: WorkspacePanel::Settings.tile_id(),
                to: DropTarget::Edge {
                    tile: WorkspacePanel::Practice.tile_id(),
                    edge: Edge::Right,
                },
            })),
            WorkspaceOutcome::Changed
        );
        ui.activate_workspace_panel(WorkspacePanel::Settings);
        assert_eq!(ui.workspace.active_panel(), Some(WorkspacePanel::Settings));
        assert_eq!(ui.section, AppSection::Settings);
    }

    #[test]
    fn section_pills_keep_represented_workspace_panels_in_sync() {
        let mut ui = UiState::new();
        ui.select_app_section(AppSection::Rehearsal);
        assert_eq!(ui.workspace.active_panel(), Some(WorkspacePanel::Set));
        assert_eq!(ui.section, AppSection::Rehearsal);

        ui.select_app_section(AppSection::Settings);
        assert_eq!(ui.workspace.active_panel(), Some(WorkspacePanel::Settings));
        assert_eq!(ui.section, AppSection::Settings);

        ui.select_app_section(AppSection::Looper);
        assert_eq!(ui.section, AppSection::Looper);
        assert_eq!(ui.workspace.active_panel(), Some(WorkspacePanel::Settings));

        ui.select_app_section(AppSection::Settings);
        assert_eq!(ui.section, AppSection::Settings);
    }

    #[test]
    fn one_stage_snapshot_drives_compact_and_expanded_views() {
        let mut ui = staged_set();
        ui.stage_current(None);
        let snapshot = set_graph_snapshot(&ui);
        let compact = set_graph_swatch_from_snapshot(&snapshot, &ui, false);
        let expanded = set_graph_swatch_from_snapshot(&snapshot, &ui, true);

        assert_eq!(
            compact
                .graph
                .nodes
                .iter()
                .map(|node| node.id)
                .collect::<Vec<_>>(),
            expanded
                .graph
                .nodes
                .iter()
                .map(|node| node.id)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            compact
                .relations
                .iter()
                .map(|relation| relation.id.as_str())
                .collect::<Vec<_>>(),
            expanded
                .relations
                .iter()
                .map(|relation| relation.id.as_str())
                .collect::<Vec<_>>()
        );
        assert!(
            compact
                .graph
                .nodes
                .iter()
                .all(|node| node.id.epoch == snapshot.epoch())
        );
        assert_ne!(
            (compact.width, compact.height),
            (expanded.width, expanded.height)
        );
        assert_eq!(
            (expanded.width, expanded.height),
            ui.app_settings.stage.set_graph_size()
        );

        ui.app_settings.stage.resize_set_graph(700, 420);
        let resized = set_graph_swatch_from_snapshot(&snapshot, &ui, true);
        assert_eq!((resized.width, resized.height), (700, 420));
    }

    #[test]
    fn the_set_arrangement_picker_changes_projection_and_releases_manual_pins() {
        let mut ui = staged_set();
        ui.stage_current(None);
        let card = ui.set.cards[0].id;
        ui.set_graph_positions.insert(card, (0.2, 0.8));
        ui.set_graph_relation = set_graph_snapshot(&ui)
            .relations()
            .first()
            .map(|item| item.0);

        ui.set_arrangement_dd.selected = GraphArrangement::Circle.index();
        ui.sync();

        assert_eq!(
            ui.app_settings.stage.set_arrangement,
            GraphArrangement::Circle
        );
        assert!(ui.set_graph_positions.is_empty());
        assert_eq!(ui.set_graph_relation, None);
        let circle = set_graph_swatch(&ui)
            .graph
            .nodes
            .iter()
            .map(|node| node.position)
            .collect::<Vec<_>>();

        ui.set_graph_arrangement(GraphArrangement::Snake);
        let snake = set_graph_swatch(&ui)
            .graph
            .nodes
            .iter()
            .map(|node| node.position)
            .collect::<Vec<_>>();
        assert_ne!(
            circle, snake,
            "layout changes placement, not graph identity"
        );
    }

    #[test]
    fn stage_relation_activation_and_drag_stay_epoch_and_view_local() {
        let mut ui = staged_set();
        ui.stage_current(None);
        let snapshot = set_graph_snapshot(&ui);
        let instance = snapshot.items()[0].0;
        let card = snapshot.card_of_ref(instance).unwrap();
        let relation = snapshot.relations()[0].0;
        let order = ui.set.cards.iter().map(|card| card.id).collect::<Vec<_>>();

        ui.handle_set_graph_event(
            &snapshot,
            GraphCanvasEvent::RelationActivate(relation.key()),
        );
        assert_eq!(ui.set_graph_relation, Some(relation));

        ui.handle_set_graph_event(
            &snapshot,
            GraphCanvasEvent::Drag(cambium::GraphCanvasNodeDrag {
                id: instance,
                phase: cambium::PointerPhase::Move,
                position: (0.22, 0.78),
            }),
        );
        assert!(
            ui.set_graph_drag_active,
            "captured motion stays on the view-only dispatch path"
        );
        assert_eq!(ui.set_graph_positions.get(&card), Some(&(0.22, 0.78)));
        assert_eq!(
            ui.set.cards.iter().map(|card| card.id).collect::<Vec<_>>(),
            order,
            "view-local motion cannot reorder Set truth"
        );
        let swatch = set_graph_swatch_from_snapshot(&snapshot, &ui, true);
        assert_eq!(
            swatch
                .graph
                .nodes
                .iter()
                .find(|node| node.id == instance)
                .unwrap()
                .position,
            (0.22, 0.78)
        );

        ui.handle_set_graph_event(
            &snapshot,
            GraphCanvasEvent::Drag(cambium::GraphCanvasNodeDrag {
                id: instance,
                phase: cambium::PointerPhase::Up,
                position: (0.22, 0.78),
            }),
        );
        assert!(
            !ui.set_graph_drag_active,
            "release restores the ordinary backend and persistence tail"
        );
    }

    #[test]
    fn selecting_set_generated_relation_opens_its_original_claim_pair() {
        let mut ui = UiState::new();
        ui.stage.set_lens(Lens::Chords);
        let major = ui
            .stage
            .chords()
            .iter()
            .position(|chord| chord.name == "Major")
            .unwrap();
        ui.stage.select_chord(major);
        ui.stage_current(None);
        let major_seven = ui
            .stage
            .chords()
            .iter()
            .position(|chord| chord.name == "Major 7")
            .unwrap();
        ui.stage.select_chord(major_seven);
        ui.stage_current(None);

        let snapshot = set_graph_snapshot(&ui);
        let (_reference, relation) = snapshot
            .relations()
            .into_iter()
            .find_map(
                |(reference, _)| match snapshot.relation_source(reference)? {
                    StageRelationSource::Generated { relation, .. } => Some((reference, relation)),
                    StageRelationSource::SetSequence { .. }
                    | StageRelationSource::Context { .. } => None,
                },
            )
            .expect("the two catalog chords have a generated claim");
        let expected_pair = (
            relation.provenance.original_from.clone(),
            relation.provenance.original_to.clone(),
        );
        let expected_link = scenograph::link::LinkKey::new(
            scenograph::link::LinkStratum::Surface,
            expected_pair.0.clone(),
            expected_pair.1.clone(),
        );
        let swatch = set_graph_swatch_from_snapshot(&snapshot, &ui, true);
        let source_strokes = swatch
            .relations
            .iter()
            .filter(|candidate| candidate.link_key.is_some())
            .collect::<Vec<_>>();
        assert_eq!(source_strokes.len(), 1);
        assert_eq!(source_strokes[0].link_key.as_ref(), Some(&expected_link));
        assert!(source_strokes[0].strength > 1.0);
        let set_before = serde_json::to_value(&ui.set).unwrap();

        ui.handle_set_graph_event(
            &snapshot,
            GraphCanvasEvent::RelationActivate(expected_link.stable_id()),
        );

        assert_eq!(ui.personal_link_pair, Some(expected_pair));
        assert_eq!(ui.set_graph_opened_link, Some(expected_link));
        assert_eq!(serde_json::to_value(&ui.set).unwrap(), set_before);
    }

    #[test]
    fn stage_graph_pan_and_zoom_stay_view_local_and_bounded() {
        let mut ui = staged_set();
        let snapshot = set_graph_snapshot(&ui);
        let order = ui.set.cards.iter().map(|card| card.id).collect::<Vec<_>>();

        ui.handle_set_graph_event(
            &snapshot,
            GraphCanvasEvent::Pan {
                delta: (0.12, -0.08),
            },
        );
        ui.handle_set_graph_event(&snapshot, GraphCanvasEvent::Zoom { factor: 2.0 });
        assert_eq!(ui.set_graph_viewport.pan, (0.12, -0.08));
        assert_eq!(ui.set_graph_viewport.zoom, 2.0);
        assert_eq!(
            ui.set.cards.iter().map(|card| card.id).collect::<Vec<_>>(),
            order,
            "camera gestures cannot reorder Set truth"
        );

        ui.handle_set_graph_event(&snapshot, GraphCanvasEvent::Zoom { factor: 100.0 });
        assert_eq!(ui.set_graph_viewport.zoom, 8.0);
        ui.handle_set_graph_event(&snapshot, GraphCanvasEvent::Zoom { factor: 0.001 });
        assert_eq!(ui.set_graph_viewport.zoom, 0.25);
    }

    #[test]
    fn selected_node_activation_expands_and_collapses_the_same_card_editor() {
        let mut ui = staged_set();
        let snapshot = set_graph_snapshot(&ui);
        let card = ui.set.cursor_id().expect("selected card");
        let instance = snapshot.instance_ref_of(card).expect("instance");
        assert!(!ui.set_graph_card_expanded);

        ui.handle_set_graph_event(&snapshot, GraphCanvasEvent::Activate(instance));
        assert!(ui.set_graph_card_expanded);
        let swatch = set_graph_swatch_from_snapshot(&snapshot, &ui, true);
        assert_eq!(swatch.selected, Some(instance));
        assert!(swatch.projected_node_footprint(&instance).is_none());

        ui.handle_set_graph_event(&snapshot, GraphCanvasEvent::Activate(instance));
        assert!(!ui.set_graph_card_expanded);
        assert_eq!(
            ui.set.cursor_id(),
            Some(card),
            "collapse preserves identity"
        );
    }

    #[test]
    fn relation_inventory_withholds_edges_without_editing_scene_truth() {
        let mut ui = UiState::new();
        ui.stage.set_lens(Lens::Chords);
        let major = ui
            .stage
            .chords()
            .iter()
            .position(|chord| chord.name == "Major")
            .unwrap();
        ui.stage.select_chord(major);
        ui.stage_current(None);
        let major_seven = ui
            .stage
            .chords()
            .iter()
            .position(|chord| chord.name == "Major 7")
            .unwrap();
        ui.stage.select_chord(major_seven);
        ui.stage_current(None);

        let snapshot = set_graph_snapshot(&ui);
        let choices = set_graph_relation_choices(&snapshot, &ui);
        assert!(choices.len() > 2, "sequence plus catalog relations");
        assert!(choices.iter().all(|choice| choice.visible));
        let identities = choices
            .iter()
            .map(|choice| choice.identity.clone())
            .collect::<BTreeSet<_>>();
        assert_eq!(identities.len(), choices.len());
        assert!(choices.iter().any(|choice| matches!(
            (&choice.identity, &choice.source),
            (
                StageRelationIdentity::SetSequence { from, to },
                StageRelationSource::SetSequence { from: source_from, to: source_to }
            ) if from == source_from && to == source_to
        )));
        assert!(choices.iter().filter(|choice| matches!(
            (&choice.identity, &choice.source),
            (
                StageRelationIdentity::Generated { claim_id, from_occurrence, to_occurrence },
                StageRelationSource::Generated { relation, from_occurrence: source_from, to_occurrence: source_to }
            ) if claim_id == &relation.claim_id && from_occurrence == source_from && to_occurrence == source_to
        )).count() > 0);
        assert!(choices.iter().all(|choice| {
            !choice.pair.is_empty()
                && !choice.relation.is_empty()
                && !choice.explanation.is_empty()
                && !choice.authority.is_empty()
        }));

        let before = set_graph_swatch_from_snapshot(&snapshot, &ui, true);
        let before_strength = before
            .relations
            .iter()
            .find(|relation| relation.link_key.is_some())
            .unwrap()
            .strength;
        let hidden = choices
            .iter()
            .find(|choice| matches!(choice.identity, StageRelationIdentity::Generated { .. }))
            .unwrap()
            .clone();
        ui.set_graph_relation = Some(hidden.reference);
        ui.toggle_set_graph_relation(&snapshot, hidden.identity.clone());
        assert_eq!(
            snapshot.relations().len(),
            choices.len(),
            "visibility never removes source relations"
        );
        assert_eq!(
            ui.set_graph_relation, None,
            "a hidden hit target is deselected"
        );
        assert_eq!(
            set_graph_relation_choices(&snapshot, &ui)
                .iter()
                .filter(|choice| choice.visible)
                .count(),
            choices.len() - 1
        );
        let swatch = set_graph_swatch_from_snapshot(&snapshot, &ui, true);
        assert_eq!(
            swatch
                .relations
                .iter()
                .filter(|relation| relation.visible)
                .count(),
            2,
            "one operational sequence and one canonical generated link remain"
        );
        let remaining = swatch
            .relations
            .iter()
            .find(|relation| relation.link_key.is_some())
            .unwrap();
        assert_eq!(
            remaining.strength,
            before_strength - 1.0,
            "an exact member hide removes only its own resting contribution"
        );

        ui.show_all_set_graph_relations();
        assert!(
            set_graph_relation_choices(&snapshot, &ui)
                .iter()
                .all(|choice| choice.visible)
        );
        ui.hide_all_set_graph_relations(&snapshot);
        assert!(
            set_graph_relation_choices(&snapshot, &ui)
                .iter()
                .all(|choice| !choice.visible)
        );
    }

    #[test]
    fn stage_scene_parallel_claims_share_one_source_link_stroke() {
        let mut ui = UiState::new();
        ui.stage.set_lens(Lens::Chords);
        let major = ui
            .stage
            .chords()
            .iter()
            .position(|chord| chord.name == "Major")
            .unwrap();
        ui.stage.select_chord(major);
        ui.stage_current(None);
        let major_seven = ui
            .stage
            .chords()
            .iter()
            .position(|chord| chord.name == "Major 7")
            .unwrap();
        ui.stage.select_chord(major_seven);
        ui.stage_current(None);

        ui.set_graph_card_expanded = true;
        let snapshot = set_graph_snapshot(&ui);
        let swatch = set_graph_swatch_from_snapshot(&snapshot, &ui, true);
        let source_strokes = swatch
            .relations
            .iter()
            .filter(|relation| relation.link_key.is_some())
            .collect::<Vec<_>>();
        assert_eq!(source_strokes.len(), 1);
        let stroke = source_strokes[0];
        let expected_link = scenograph::link::LinkKey::new(
            scenograph::link::LinkStratum::Surface,
            catalog_id_for_card(&ui.set.cards[0]).unwrap(),
            catalog_id_for_card(&ui.set.cards[1]).unwrap(),
        );
        assert_eq!(stroke.link_key.as_ref(), Some(&expected_link));
        let display_from = snapshot
            .card_of_ref(stroke.from)
            .and_then(|card| ui.set.cards.iter().find(|item| item.id == card))
            .and_then(catalog_id_for_card)
            .expect("displayed source card has catalog identity");
        let display_to = snapshot
            .card_of_ref(stroke.to)
            .and_then(|card| ui.set.cards.iter().find(|item| item.id == card))
            .and_then(catalog_id_for_card)
            .expect("displayed target card has catalog identity");
        let expected_summary =
            related::claims_link_reading_for_pair(&ui, &expected_link.first, &expected_link.second)
                .and_then(|reading| {
                    reading
                        .links
                        .into_iter()
                        .find(|link| link.key == expected_link)
                })
                .map(|link| link.rest_summary(&display_from, &display_to))
                .expect("the complete source pair has a summary");
        assert_eq!(stroke.strength, expected_summary.strength);
        assert_eq!(stroke.marks, expected_summary.marks);
        assert_eq!(
            source_strokes[0].id,
            source_strokes[0].link_key.as_ref().unwrap().stable_id()
        );
        let selected = swatch.selected.expect("selected occurrence");
        assert!(
            swatch.projected_node_footprint(&selected).is_none(),
            "the editor beside the graph must not reserve an in-canvas footprint"
        );
    }

    #[test]
    fn related_swatch_discloses_a_bounded_spanning_neighborhood() {
        let mut ui = UiState::new();
        ui.app_settings.stage.related.reading = woodshed_core::settings::RelatedReading::Graph;
        ui.stage.set_lens(Lens::Chords);
        let snapshot = related_mere_snapshot(&ui);
        let compact = related_swatch_from_snapshot(&snapshot, &ui, false);
        let expanded = related_swatch_from_snapshot(&snapshot, &ui, true);

        assert!(snapshot.nodes.len() > compact.graph.nodes.len());
        assert!(compact.graph.nodes.len() <= 7);
        for swatch in [&compact, &expanded] {
            let ids = swatch
                .relations
                .iter()
                .map(|relation| relation.id.as_str())
                .collect::<BTreeSet<_>>();
            assert_eq!(
                ids.len(),
                swatch.relations.len(),
                "each source link has one closed canvas target"
            );
            assert!(swatch.relations.iter().all(|relation| {
                let Some(key) = relation.link_key.as_ref() else {
                    return false;
                };
                relation.id == key.stable_id()
                    && snapshot.relations.iter().any(|claim| {
                        scenograph::link::LinkKey::new(
                            scenograph::link::LinkStratum::Surface,
                            claim.provenance.original_from.clone(),
                            claim.provenance.original_to.clone(),
                        ) == *key
                    })
                    && relation.strength > 0.0
            }));
        }
        assert!(expanded.graph.nodes.len() <= 12);
        assert!(expanded.graph.nodes.len() >= compact.graph.nodes.len());
        for swatch in [&compact, &expanded] {
            let ids = swatch
                .graph
                .nodes
                .iter()
                .map(|node| node.id.as_str())
                .collect::<BTreeSet<_>>();
            assert!(
                swatch
                    .relations
                    .iter()
                    .all(|relation| ids.contains(relation.from.as_str())
                        && ids.contains(relation.to.as_str()))
            );
        }
    }

    #[test]
    fn a_rehearsed_card_records_the_span_it_was_actually_played_for() {
        let mut ui = staged_set();
        ui.now_ms = Some(1_000);
        ui.toggle_rehearsal();
        ui.admit_previews_for_test();
        // Nine seconds of playing, per the host's clock.
        ui.now_ms = Some(10_000);
        ui.complete_rehearsal_cursor();

        let subject = catalog_id_for_card(&ui.set.cards[0]).expect("catalog subject");
        assert_eq!(
            ui.practice_history.total_practiced_ms(&subject),
            9_000,
            "the measurement is the span between becoming active and completing"
        );
        assert_eq!(ui.practice_history.last_seen_ms(&subject), Some(10_000));
    }

    #[test]
    fn a_host_with_no_clock_measures_nothing_rather_than_guessing() {
        let mut ui = staged_set();
        ui.now_ms = None;
        ui.toggle_rehearsal();
        ui.admit_previews_for_test();
        ui.complete_rehearsal_cursor();

        let subject = catalog_id_for_card(&ui.set.cards[0]).expect("catalog subject");
        assert_eq!(ui.practice_history.total_practiced_ms(&subject), 0);
        assert!(
            !ui.practice_history.has_times(),
            "undated events must not read as practised at epoch zero"
        );
    }

    #[test]
    fn a_backwards_clock_yields_no_measurement() {
        // A system time change mid-session must not produce a wrapped span.
        let mut ui = staged_set();
        ui.now_ms = Some(10_000);
        ui.toggle_rehearsal();
        ui.admit_previews_for_test();
        ui.now_ms = Some(1_000);
        ui.complete_rehearsal_cursor();

        let subject = catalog_id_for_card(&ui.set.cards[0]).expect("catalog subject");
        assert_eq!(ui.practice_history.total_practiced_ms(&subject), 0);
    }

    #[test]
    fn completion_consumes_the_observed_span() {
        // The host explicitly starts the next card after completion. A second
        // completion without a new start cannot manufacture another span.
        let mut ui = staged_set();
        ui.now_ms = Some(1_000);
        ui.toggle_rehearsal();
        ui.admit_previews_for_test();
        ui.now_ms = Some(5_000);
        ui.complete_rehearsal_cursor();
        assert_eq!(ui.card_started_ms, None);
        ui.now_ms = Some(6_500);
        ui.complete_rehearsal_cursor();

        let subject = catalog_id_for_card(&ui.set.cards[0]).expect("catalog subject");
        assert_eq!(
            ui.practice_history.total_practiced_ms(&subject),
            4_000,
            "completion consumes the span; another completion cannot invent practice"
        );
    }
}

/// The audio-request queue's semantics, which a boolean flag per request
/// could not provide.
#[cfg(test)]
mod audio_request_tests {
    use super::*;

    #[test]
    fn repeated_requests_all_survive_in_the_order_they_were_asked() {
        let mut ui = UiState::new();
        ui.request(AudioRequest::PreviewNote(440.0));
        ui.request(AudioRequest::SongRewind);
        ui.request(AudioRequest::PreviewNote(880.0));

        // A flag would have kept one note and lost the other, and would have
        // had no way to say the rewind happened between them.
        assert_eq!(
            ui.audio_requests,
            [
                AudioRequest::PreviewNote(440.0),
                AudioRequest::SongRewind,
                AudioRequest::PreviewNote(880.0),
            ]
        );
    }

    #[test]
    fn draining_leaves_nothing_behind_to_repeat() {
        let mut ui = UiState::new();
        ui.request(AudioRequest::PreviewVoicing);
        let drained: Vec<_> = std::mem::take(&mut ui.audio_requests);
        assert_eq!(drained, [AudioRequest::PreviewVoicing]);
        assert!(
            ui.audio_requests.is_empty(),
            "one drain site owns consumption; a missed clear cannot repeat a command"
        );
    }

    #[test]
    fn shared_transport_tempo_endpoints_survive_settings_restore() {
        let mut ui = UiState::new();
        ui.set_bpm(woodshed_core::audio::TRANSPORT_MIN_BPM);
        assert_eq!(ui.transport.bpm, 1.0);
        ui.nudge_bpm(-5.0);
        assert_eq!(ui.transport.bpm, 1.0);

        ui.set_bpm(woodshed_core::audio::TRANSPORT_MAX_BPM);
        assert_eq!(ui.transport.bpm, 400.0);
        ui.nudge_bpm(5.0);
        assert_eq!(ui.transport.bpm, 400.0);

        let persisted = ui.to_persisted();
        for bpm in [1.0, 400.0] {
            let mut settings = ui.app_settings.clone();
            settings.metronome.bpm = bpm;
            let mut restored = UiState::new();
            restored.apply_persisted(&persisted, settings);
            assert_eq!(restored.transport.bpm, bpm);
            assert_eq!(restored.app_settings.metronome.bpm, bpm);
        }
    }
}
