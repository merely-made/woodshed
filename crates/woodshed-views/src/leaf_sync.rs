use std::hash::{Hash, Hasher};

use crate::fretboard_leaf::{
    Dot, FRETBOARD_LEAF_KEY, FretboardLeaf, MarkerStyle, Orientation, REHEARSAL_FRETBOARD_LEAF_KEY,
};
use crate::stage::{NEIGHBORHOOD_LEAF_KEY, SET_GRAPH_LEAF_KEY, UiState};
use sprigging::{LeafRegistry, Size};

pub struct LeafSync {
    pub music_leaf_sig: Option<String>,
    hocket_mounted: bool,
    pub hocket_leaves: hocket_views::RecorderLeaves,
    pub recorder_leaves: hocket_views::RecorderLeaves,
    pub neighborhood_sig: u64,
    pub set_graph_sig: u64,
    pub overview_sig: u64,
    pub relationship_sig: u64,
    pub painted_cameras: [(f32, f32, f32); 3],
    pub fretboard_sig: u64,
    pub rehearsal_fretboard_sig: u64,
}

impl Default for LeafSync {
    fn default() -> Self {
        Self {
            music_leaf_sig: None,
            hocket_mounted: false,
            hocket_leaves: hocket_views::RecorderLeaves::new(crate::stage::hocket::MOUNT),
            recorder_leaves: hocket_views::RecorderLeaves::new(crate::stage::RECORDER_MOUNT),
            neighborhood_sig: 0,
            set_graph_sig: 0,
            overview_sig: 0,
            relationship_sig: 0,
            painted_cameras: [(0.0, 0.0, 0.0); 3],
            fretboard_sig: 0,
            rehearsal_fretboard_sig: 0,
        }
    }
}

fn hasher() -> std::collections::hash_map::DefaultHasher {
    std::collections::hash_map::DefaultHasher::new()
}

pub fn sync_all(cache: &mut LeafSync, ui: &UiState, leaves: &mut LeafRegistry<u64>) {
    if let Some(draft) = ui.music_draft() {
        let signature = format!(
            "{:?}{:?}{:?}{}{:?}",
            draft.score,
            draft.view,
            draft.selected,
            ui.viewport_width,
            (
                ui.app_settings.appearance.clone(),
                ui.music_presentation_key(),
                ui.appearance.resolve(&ui.app_settings.appearance).palette
            )
        );
        if cache.music_leaf_sig.as_ref() != Some(&signature) {
            if let Some(leaf) = crate::stage::music_editor::notation_leaf(ui) {
                leaves.insert(crate::notation_leaf::NOTATION_LEAF_KEY, Box::new(leaf));
                cache.music_leaf_sig = Some(signature);
            }
        }
    }

    let recorder = crate::stage::recorder_projection(ui);
    cache
        .recorder_leaves
        .reconcile_projection(leaves, &recorder);
    if let Some(app) = ui.hocket.as_ref().filter(|_| ui.hocket_visible()) {
        cache.hocket_leaves.reconcile(leaves, &app.recorder);
        cache.hocket_mounted = true;
    } else if std::mem::take(&mut cache.hocket_mounted) {
        cache.hocket_leaves.unmount(leaves);
    }
    sync_overview(cache, ui, leaves);
    let mut h = hasher();
    ui.relationship_open.hash(&mut h);
    ui.relationship_reading_json.hash(&mut h);
    ui.viewport_width.to_bits().hash(&mut h);
    ui.relationship_viewport.pan.0.to_bits().hash(&mut h);
    ui.relationship_viewport.pan.1.to_bits().hash(&mut h);
    ui.relationship_viewport.zoom.to_bits().hash(&mut h);
    let sig = h.finish();
    if ui.relationship_open && sig != cache.relationship_sig {
        cache.relationship_sig = sig;
        if let Some(swatch) = crate::stage::relationship_swatch(ui) {
            let leaf = swatch.paint_leaf(|_: &&str| sprigging::ColorF {
                r: 0.93,
                g: 0.70,
                b: 0.28,
                a: 1.0,
            });
            cache.painted_cameras[2] = painted_camera(leaf.viewport());
            leaves.insert(crate::stage::RELATIONSHIP_GRAPH_LEAF_KEY, Box::new(leaf));
        }
    }
    sync_related_swatch(cache, ui, leaves);
    sync_set_graph_swatch(cache, ui, leaves);
    sync_fretboard(cache, ui, leaves);
    sync_fretboard_active(ui, leaves);
    sync_rehearsal_fretboard(cache, ui, leaves);
}

fn hash_weighting<N>(relation: &cambium::GraphCanvasRelation<N>, h: &mut impl Hasher) {
    relation.marks.forward.hash(h);
    relation.marks.reverse.hash(h);
    relation.marks.opposed.hash(h);
    relation.strength.to_bits().hash(h);
}

fn painted_camera(viewport: sprigging::GraphViewport) -> (f32, f32, f32) {
    (viewport.pan.0, viewport.pan.1, viewport.zoom)
}

fn sync_overview(cache: &mut LeafSync, ui: &UiState, leaves: &mut LeafRegistry<u64>) {
    if !ui.overview_visible() {
        return;
    }
    let swatch = crate::stage::overview_swatch(ui);
    let mut h = hasher();
    swatch.width.hash(&mut h);
    swatch.height.hash(&mut h);
    swatch.viewport.pan.0.to_bits().hash(&mut h);
    swatch.viewport.pan.1.to_bits().hash(&mut h);
    swatch.viewport.zoom.to_bits().hash(&mut h);
    for node in &swatch.graph.nodes {
        node.id.hash(&mut h);
        node.position.0.to_bits().hash(&mut h);
        node.position.1.to_bits().hash(&mut h);
        node.kind.hash(&mut h);
    }
    for relation in &swatch.relations {
        relation.id.hash(&mut h);
        relation.visible.hash(&mut h);
        relation.emphasized.hash(&mut h);
        for point in &relation.route {
            point.0.to_bits().hash(&mut h);
            point.1.to_bits().hash(&mut h);
        }
    }
    swatch.selected.hash(&mut h);
    swatch.hovered.hash(&mut h);
    ui.overview_atmosphere.hash(&mut h);
    ui.overview_ambient.revision().hash(&mut h);
    let sig = h.finish();
    if sig == cache.overview_sig {
        return;
    }
    cache.overview_sig = sig;
    let leaf = swatch.paint_leaf(|kind: &&str| {
        let (r, g, b) = match *kind {
            "background" => (0.35, 0.39, 0.43),
            "artifact" => (0.93, 0.70, 0.28),
            "view" => (0.47, 0.63, 0.82),
            "process" => (0.85, 0.40, 0.32),
            _ => (0.30, 0.67, 0.70),
        };
        sprigging::ColorF { r, g, b, a: 1.0 }
    });
    cache.painted_cameras[0] = painted_camera(leaf.viewport());
    let source_size = Size {
        width: swatch.width as f32,
        height: swatch.height as f32,
    };
    let ambient = ui
        .overview_ambient
        .paint(source_size.width, source_size.height);
    leaves.insert(
        crate::stage::OVERVIEW_GRAPH_LEAF_KEY,
        Box::new(OverviewAmbientLeaf {
            graph: leaf,
            ambient,
            source_size,
        }),
    );
}

pub fn sync_set_graph(cache: &mut LeafSync, ui: &UiState, leaves: &mut LeafRegistry<u64>) {
    sync_set_graph_swatch(cache, ui, leaves);
}

fn sync_related_swatch(cache: &mut LeafSync, ui: &UiState, leaves: &mut LeafRegistry<u64>) {
    if let Some(face) = crate::stage::note_clock::note_clock_face(ui) {
        let leaf = NoteClockLeaf::new(&face, ui);
        let mut h = hasher();
        "note-clock".hash(&mut h);
        leaf.hash_into(&mut h);
        let sig = h.finish();
        if sig != cache.neighborhood_sig {
            cache.neighborhood_sig = sig;
            leaves.insert(NEIGHBORHOOD_LEAF_KEY, Box::new(leaf));
        }
        return;
    }
    let swatch = crate::stage::related_swatch(ui);
    let mut h = hasher();
    swatch.width.hash(&mut h);
    swatch.height.hash(&mut h);
    for node in &swatch.graph.nodes {
        node.id.hash(&mut h);
        node.position.0.to_bits().hash(&mut h);
        node.position.1.to_bits().hash(&mut h);
        node.kind.hash(&mut h);
    }
    for relation in &swatch.relations {
        relation.id.hash(&mut h);
        relation.visible.hash(&mut h);
        relation.emphasized.hash(&mut h);
        hash_weighting(relation, &mut h);
        for point in &relation.route {
            point.0.to_bits().hash(&mut h);
            point.1.to_bits().hash(&mut h);
        }
    }
    swatch.selected.hash(&mut h);
    let hovered_idx = swatch
        .hovered
        .as_ref()
        .and_then(|hovered| swatch.graph.nodes.iter().position(|n| &n.id == hovered));
    hovered_idx.hash(&mut h);
    swatch.viewport.pan.0.to_bits().hash(&mut h);
    swatch.viewport.pan.1.to_bits().hash(&mut h);
    swatch.viewport.zoom.to_bits().hash(&mut h);
    let sig = h.finish();
    if sig == cache.neighborhood_sig {
        return;
    }
    cache.neighborhood_sig = sig;
    let leaf = swatch.paint_leaf(|kind: &&str| related_kind_color(kind));
    cache.painted_cameras[1] = painted_camera(leaf.viewport());
    leaves.insert(NEIGHBORHOOD_LEAF_KEY, Box::new(leaf));
}

fn sync_set_graph_swatch(cache: &mut LeafSync, ui: &UiState, leaves: &mut LeafRegistry<u64>) {
    let swatch = crate::stage::set_graph_swatch(ui);
    let mut h = hasher();
    swatch.width.hash(&mut h);
    swatch.height.hash(&mut h);
    swatch.viewport.pan.0.to_bits().hash(&mut h);
    swatch.viewport.pan.1.to_bits().hash(&mut h);
    swatch.viewport.zoom.to_bits().hash(&mut h);
    for node in &swatch.graph.nodes {
        node.id.hash(&mut h);
        node.position.0.to_bits().hash(&mut h);
        node.position.1.to_bits().hash(&mut h);
        node.kind.hash(&mut h);
    }
    for relation in &swatch.relations {
        relation.id.hash(&mut h);
        relation.visible.hash(&mut h);
        relation.emphasized.hash(&mut h);
        hash_weighting(relation, &mut h);
        for point in &relation.route {
            point.0.to_bits().hash(&mut h);
            point.1.to_bits().hash(&mut h);
        }
    }
    for footprint in &swatch.node_footprints {
        footprint.id.hash(&mut h);
        footprint.width.to_bits().hash(&mut h);
        footprint.height.to_bits().hash(&mut h);
    }
    swatch.selected.hash(&mut h);
    swatch.hovered.hash(&mut h);
    let segments = tonnetz_segments(ui);
    segments.len().hash(&mut h);
    for segment in &segments {
        segment.a.0.to_bits().hash(&mut h);
        segment.a.1.to_bits().hash(&mut h);
        segment.b.0.to_bits().hash(&mut h);
        segment.b.1.to_bits().hash(&mut h);
        segment.active.hash(&mut h);
    }
    let sig = h.finish();
    if sig == cache.set_graph_sig {
        return;
    }
    cache.set_graph_sig = sig;
    let graph = swatch.paint_leaf(|kind: &&str| related_kind_color(kind));
    let leaf = StageGuidesLeaf {
        graph,
        segments,
        viewport: swatch.viewport,
        inset: swatch.node_radius + swatch.edge_width,
    };
    leaves.insert(SET_GRAPH_LEAF_KEY, Box::new(leaf));
}

fn sync_fretboard(cache: &mut LeafSync, ui: &UiState, leaves: &mut LeafRegistry<u64>) {
    let st = &ui.stage;
    let marker_style = ui.app_settings.fretboard.marker_style.clone();
    let orientation = Orientation::from_name(&ui.app_settings.fretboard.orientation);
    let distinguish_root = ui.app_settings.accessibility.distinguish_root;
    let dots: Vec<Dot> = match st.lens {
        woodshed_core::Lens::Scales | woodshed_core::Lens::Chords => ui
            .comparison_dots()
            .into_iter()
            .map(|d| Dot {
                string_index: d.string_index,
                fret: d.fret,
                is_root: d.is_root,
                marked: false,
                excluded: false,
            })
            .collect(),
        _ => st
            .lens_markers()
            .0
            .into_iter()
            .map(|m| Dot {
                string_index: m.string_index,
                fret: m.fret,
                is_root: m.is_root,
                marked: false,
                excluded: m.is_trail,
            })
            .collect(),
    };
    let mut h = hasher();
    (st.lens as usize).hash(&mut h);
    st.string_count().hash(&mut h);
    st.fret_start.hash(&mut h);
    st.fret_count.hash(&mut h);
    marker_style.hash(&mut h);
    matches!(orientation, Orientation::Vertical).hash(&mut h);
    distinguish_root.hash(&mut h);
    let palette = ui.appearance.resolve(&ui.app_settings.appearance).palette;
    for c in [palette.primary, palette.tertiary] {
        [c.r, c.g, c.b].hash(&mut h);
    }
    for d in &dots {
        d.string_index.hash(&mut h);
        d.fret.hash(&mut h);
        d.is_root.hash(&mut h);
    }
    let sig = h.finish();
    if sig == cache.fretboard_sig {
        return;
    }
    cache.fretboard_sig = sig;
    leaves.insert(
        FRETBOARD_LEAF_KEY,
        Box::new(
            FretboardLeaf::new(
                st.string_count(),
                st.fret_start,
                st.fret_count,
                orientation,
                distinguish_root,
                dots,
                MarkerStyle::from_name(&marker_style),
            )
            .themed(&palette),
        ),
    );
}

fn sync_fretboard_active(ui: &UiState, leaves: &mut LeafRegistry<u64>) {
    let st = &ui.stage;
    let active = match st.lens {
        woodshed_core::Lens::Scales | woodshed_core::Lens::Chords => st
            .scale_run_playing
            .then_some(st.scale_run_active)
            .flatten(),
        _ => st.lens_markers().1,
    };
    let show_path = st.path_shown || st.draw_mode;
    let path = if show_path {
        st.run_positions()
    } else {
        Vec::new()
    };
    if let Some(leaf) = leaves.get_mut_as::<FretboardLeaf>(&FRETBOARD_LEAF_KEY) {
        if ui.practice_clock_managed && ui.stage_clock_event.is_some() {
            leaf.set_active_contacts(&ui.stage_clock_contacts);
        } else {
            leaf.set_active(active);
        }
        leaf.set_path(path, show_path);
    }
}

fn sync_rehearsal_fretboard(cache: &mut LeafSync, ui: &UiState, leaves: &mut LeafRegistry<u64>) {
    if !ui.selected_card_board_visible() {
        return;
    }
    let cursor = ui.set.cursor.min(ui.set.cards.len() - 1);
    let card = &ui.set.cards[cursor];
    let st = ui.current_card_stage();
    let geom = ui.rehearsal_board_geometry();
    let marker_style = ui.app_settings.fretboard.marker_style.clone();
    let orientation = Orientation::from_name(&ui.app_settings.fretboard.orientation);
    let distinguish_root = ui.app_settings.accessibility.distinguish_root;
    let dots: Vec<Dot> = st
        .dots_for_card(card)
        .into_iter()
        .map(|d| Dot {
            string_index: d.string_index,
            fret: d.fret,
            is_root: d.is_root,
            marked: ui.card_marked(d.string_index, d.fret),
            excluded: ui.card_excluded(d.string_index, d.fret),
        })
        .collect();
    let mut h = hasher();
    cursor.hash(&mut h);
    geom.string_count.hash(&mut h);
    geom.fret_start.hash(&mut h);
    geom.fret_count.hash(&mut h);
    marker_style.hash(&mut h);
    matches!(orientation, Orientation::Vertical).hash(&mut h);
    distinguish_root.hash(&mut h);
    let palette = ui.appearance.resolve(&ui.app_settings.appearance).palette;
    for c in [palette.primary, palette.tertiary] {
        [c.r, c.g, c.b].hash(&mut h);
    }
    for d in &dots {
        d.string_index.hash(&mut h);
        d.fret.hash(&mut h);
        d.is_root.hash(&mut h);
        d.marked.hash(&mut h);
        d.excluded.hash(&mut h);
    }
    let sig = h.finish();
    if sig == cache.rehearsal_fretboard_sig {
        sync_rehearsal_active(ui, leaves);
        return;
    }
    cache.rehearsal_fretboard_sig = sig;
    leaves.insert(
        REHEARSAL_FRETBOARD_LEAF_KEY,
        Box::new(
            FretboardLeaf::new(
                geom.string_count,
                geom.fret_start,
                geom.fret_count,
                orientation,
                distinguish_root,
                dots,
                MarkerStyle::from_name(&marker_style),
            )
            .themed(&palette),
        ),
    );
    sync_rehearsal_active(ui, leaves);
}

fn sync_rehearsal_active(ui: &UiState, leaves: &mut LeafRegistry<u64>) {
    let contacts = ui
        .practice_clock_projection
        .as_ref()
        .filter(|position| {
            position.owner == ui.working_sets.active_id
                && ui
                    .set
                    .cards
                    .get(ui.set.cursor)
                    .is_some_and(|card| card.id == position.card_id)
        })
        .map(|position| position.contacts.as_slice())
        .unwrap_or_default();
    if let Some(leaf) = leaves.get_mut_as::<FretboardLeaf>(&REHEARSAL_FRETBOARD_LEAF_KEY) {
        leaf.set_active_contacts(contacts);
    }
}

#[cfg(test)]
mod atmosphere_tests;

mod tonnetz;

use tonnetz::tonnetz_segments;

mod note_clock;

use note_clock::NoteClockLeaf;

mod layers;

use layers::{OverviewAmbientLeaf, StageGuideSegment, StageGuidesLeaf, related_kind_color};

#[cfg(test)]
mod overview_tests;
#[cfg(test)]
mod relation_tests;
