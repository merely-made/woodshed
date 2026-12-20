#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelatedTarget {
    Scale(usize),
    Chord(usize),
    Arpeggio(usize),
    Progression(usize),
    Exercise(usize),
}

pub(super) fn diversify(
    suggestions: Vec<RelatedSuggestion>,
    limit: usize,
) -> Vec<RelatedSuggestion> {
    use std::collections::BTreeMap;

    if suggestions.len() <= limit {
        return suggestions;
    }
    let mut families: Vec<Vec<RelatedSuggestion>> = Vec::new();
    let mut seen: BTreeMap<woodshed_graph::RelationKind, usize> = BTreeMap::new();
    for suggestion in suggestions {
        let kind = suggestion
            .relations
            .first()
            .map(|relation| relation.kind)
            .unwrap_or(woodshed_graph::RelationKind::SharesTones);
        match seen.get(&kind) {
            Some(&index) => families[index].push(suggestion),
            None => {
                seen.insert(kind, families.len());
                families.push(vec![suggestion]);
            },
        }
    }
    let mut out = Vec::with_capacity(limit);
    let mut round = 0;
    while out.len() < limit {
        let mut placed = false;
        for family in &mut families {
            if round < family.len() {
                out.push(family[round].clone());
                placed = true;
                if out.len() == limit {
                    break;
                }
            }
        }
        if !placed {
            break;
        }
        round += 1;
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct RelatedSuggestion {
    pub title: String,
    pub kind: &'static str,
    pub relations: Vec<woodshed_graph::MaterialRelation>,
    pub score: u16,
    pub target: RelatedTarget,
}

impl RelatedSuggestion {
    pub fn reason(&self) -> &str {
        self.relations
            .first()
            .map(|relation| relation.explanation.as_str())
            .unwrap_or_default()
    }

    pub fn reasons(&self) -> Vec<&str> {
        self.relations
            .iter()
            .map(|relation| relation.explanation.as_str())
            .collect()
    }

    pub fn relation_count(&self) -> usize {
        self.relations.len()
    }

    pub fn has_evidence(&self) -> bool {
        self.relations
            .iter()
            .any(|relation| relation.authority == woodshed_graph::RelationAuthority::Evidence)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NeighborhoodNode {
    pub id: String,
    pub title: String,
    pub kind: &'static str,
    pub score: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NeighborhoodSnapshot {
    pub nodes: Vec<NeighborhoodNode>,
    pub edges: Vec<(u16, u16)>,
}
