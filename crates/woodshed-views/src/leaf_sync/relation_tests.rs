use super::*;
use cambium::GraphCanvasRelation;
use woodshed_core::Lens;
use woodshed_core::personal_relations::{
    AssertionBasis, Author, PersonalRelationSource, PersonalRelationSourceId, Relation,
    RelationClass,
};
use woodshed_core::settings::RelatedReading;

fn weighting<N>(relation: &GraphCanvasRelation<N>) -> String {
    format!("{:?} {}", relation.marks, relation.strength)
}

fn same_outside_weighting<N>(a: &GraphCanvasRelation<N>, b: &GraphCanvasRelation<N>) -> bool {
    a.id == b.id && a.visible == b.visible && a.emphasized == b.emphasized && a.route == b.route
}

fn major_and_minor() -> UiState {
    let mut ui = UiState::new();
    ui.stage.set_lens(Lens::Chords);
    for chord in [1, 0] {
        ui.stage.select_chord(chord);
        ui.stage_current(None);
    }
    ui
}

#[test]
fn related_strength_or_mark_change_alone_repaints() {
    let mut ui = major_and_minor();
    ui.app_settings.stage.related.reading = RelatedReading::Graph;
    let before = crate::stage::related_swatch(&ui);
    let key = before.relations[0].link_key.clone().unwrap();
    let mut cache = LeafSync::default();
    let mut leaves = LeafRegistry::new();
    sync_related_swatch(&mut cache, &ui, &mut leaves);
    let first = cache.neighborhood_sig;

    let mut source =
        PersonalRelationSource::empty(PersonalRelationSourceId::from_random_uuid_bytes([9; 16]));
    source
        .assert_relation(
            &Author::new("personae:alice"),
            0,
            &key.second,
            &key.first,
            Relation::new(RelationClass::app("woodshed", 3)).with_label("related"),
            Some(100),
            AssertionBasis::default(),
        )
        .unwrap();
    ui.personal_relations = Some(source);
    let after = crate::stage::related_swatch(&ui);
    assert_eq!(before.relations.len(), after.relations.len());
    assert!(
        before
            .relations
            .iter()
            .zip(&after.relations)
            .all(|(a, b)| same_outside_weighting(a, b))
    );
    assert_ne!(
        weighting(&before.relations[0]),
        weighting(&after.relations[0])
    );

    sync_related_swatch(&mut cache, &ui, &mut leaves);
    assert_ne!(cache.neighborhood_sig, first);
}

#[test]
fn set_graph_strength_or_mark_change_alone_repaints() {
    let mut ui = major_and_minor();
    let snapshot = crate::stage::set_graph_snapshot(&ui);
    let before = crate::stage::set_graph_swatch(&ui);
    let hidden = crate::stage::set_graph_relation_choices(&snapshot, &ui)
        .into_iter()
        .find_map(|choice| {
            ui.set_graph_hidden_relations
                .insert(choice.identity.clone());
            let after = crate::stage::set_graph_swatch(&ui);
            ui.set_graph_hidden_relations.clear();
            let same = before.relations.len() == after.relations.len()
                && before
                    .relations
                    .iter()
                    .zip(&after.relations)
                    .all(|(a, b)| same_outside_weighting(a, b));
            let reweighted = before
                .relations
                .iter()
                .zip(&after.relations)
                .any(|(a, b)| weighting(a) != weighting(b));
            (same && reweighted).then_some(choice.identity)
        })
        .expect("a hidden claim that only reweights its link");

    let mut cache = LeafSync::default();
    let mut leaves = LeafRegistry::new();
    sync_set_graph(&mut cache, &ui, &mut leaves);
    let first = cache.set_graph_sig;
    ui.set_graph_hidden_relations.insert(hidden);
    sync_set_graph(&mut cache, &ui, &mut leaves);
    assert_ne!(cache.set_graph_sig, first);
}
