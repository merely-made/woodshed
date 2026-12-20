use super::*;

pub fn related_neighbors(selected_id: &str, limit: usize) -> Vec<RelatedNeighbor> {
    relation_index()
        .get(selected_id)
        .into_iter()
        .flatten()
        .take(limit)
        .cloned()
        .collect()
}

pub fn relations_between(source_id: &str, target_id: &str) -> Vec<MaterialRelation> {
    relation_index()
        .get(source_id)
        .into_iter()
        .flatten()
        .find(|neighbor| neighbor.id == target_id)
        .map(|neighbor| neighbor.relations.clone())
        .unwrap_or_default()
}
