use super::*;
use sceno::SourceIx;

/// Instance and relation slots belong to one live Overview. Deleted slots stay
/// vacant until a new epoch begins, so an old selection cannot hit another Card.
pub struct OverviewProjection {
    epoch: SceneEpoch,
    nodes: Slots<OverviewNodeId>,
    relations: Slots<OverviewRelation>,
    previous: Option<(OverviewSnapshot, SceneSnapshot)>,
}

struct Slots<K> {
    live: BTreeMap<K, usize>,
    len: usize,
}

impl<K: Ord + Clone> Slots<K> {
    fn new() -> Self {
        Self {
            live: BTreeMap::new(),
            len: 0,
        }
    }

    fn assign<'a>(&mut self, keys: impl Iterator<Item = &'a K>)
    where
        K: 'a,
    {
        let mut live = BTreeMap::new();
        for key in keys {
            let index = self.live.get(key).copied().unwrap_or_else(|| {
                let next = self.len;
                self.len += 1;
                next
            });
            live.insert(key.clone(), index);
        }
        self.live = live;
    }
}

impl Default for OverviewProjection {
    fn default() -> Self {
        let (hi, lo) = uuid::Uuid::new_v4().as_u64_pair();
        Self::new(SceneEpoch(hi ^ lo))
    }
}

impl OverviewProjection {
    fn new(epoch: SceneEpoch) -> Self {
        Self {
            epoch,
            nodes: Slots::new(),
            relations: Slots::new(),
            previous: None,
        }
    }

    /// Revisions advance only when the projected facts or display order change.
    /// A cold start or compaction establishes a fresh identity for the slot table.
    pub fn project(&mut self, overview: &OverviewSnapshot) -> &SceneSnapshot {
        if self
            .previous
            .as_ref()
            .is_none_or(|(old, _)| old != overview)
        {
            if self.nodes.len > 1024 + 4 * overview.nodes.len()
                || self.relations.len > 1024 + 4 * overview.relations.len()
            {
                *self = Self::default();
            }
            let revision = self
                .previous
                .as_ref()
                .map_or(1, |(_, old)| old.revision.0 + 1);
            self.nodes
                .assign(overview.nodes.iter().map(|node| &node.id));
            self.relations.assign(overview.relations.iter());
            let scene = self.build(overview, Revision(revision));
            self.previous = Some((overview.clone(), scene));
        }
        &self
            .previous
            .as_ref()
            .expect("Overview has been projected")
            .1
    }

    pub fn instance(&self, node: &OverviewNodeId) -> Option<InstanceId> {
        self.nodes
            .live
            .get(node)
            .map(|&slot| InstanceId(slot as u32))
    }

    pub fn relation(&self, relation: &OverviewRelation) -> Option<scenotime::RelationId> {
        self.relations
            .live
            .get(relation)
            .map(|&slot| scenotime::RelationId(slot as u32))
    }

    fn build(&self, overview: &OverviewSnapshot, revision: Revision) -> SceneSnapshot {
        let mut snapshot = SceneSnapshot::from_dense(self.epoch, revision, Scene::new())
            .expect("empty Overview scene");
        let tables = &mut snapshot.tables;
        tables.items.resize(self.nodes.len, None);
        tables.sources.resize(self.nodes.len, None);
        tables.item_order.resize(self.nodes.len, None);
        tables.relations.resize(self.relations.len, None);
        let mut row_counts = [0usize; 4];
        for (order, node) in overview.nodes.iter().enumerate() {
            let row = match node.id {
                OverviewNodeId::Artifact(_) => 0,
                OverviewNodeId::View(_) => 1,
                OverviewNodeId::Process(_) => 2,
                OverviewNodeId::Catalog(_) => 3,
            };
            let slot = self.nodes.live[&node.id];
            let point = Vec2::new(row_counts[row] as f32 * 220.0, row as f32 * 180.0);
            row_counts[row] += 1;
            tables.sources[slot] = Some(node.id.source_ref());
            tables.item_order[slot] = Some(order as i32);
            tables.items[slot] = Some(ProjectedItem {
                source: SourceIx(slot as u32),
                space: Scene::WORLD,
                transform: Transform2::translation(point.x, point.y),
                footprint: Footprint::Rect {
                    size: Size2::new(180.0, 100.0),
                },
                representation: Representation::Card,
                layer: 0,
                visible: true,
                hit: None,
                channels: Vec::new(),
            });
        }
        for relation in &overview.relations {
            let (Some(from), Some(to)) =
                (self.instance(&relation.from), self.instance(&relation.to))
            else {
                continue;
            };
            let point = |id: InstanceId| {
                tables.items[id.0 as usize]
                    .as_ref()
                    .unwrap()
                    .transform
                    .translate
            };
            tables.relations[self.relations.live[relation]] = Some(RoutedRelation {
                form: Default::default(),
                link_key: None,
                marks: Default::default(),
                strength: None,
                from,
                to,
                space: Scene::WORLD,
                points: vec![point(from), point(to)],
                kind: Some(relation.kind.stable_id().into()),
                weight: None,
            });
        }
        tables.bounds = Rect::new(
            Vec2::new(-120.0, -80.0),
            Size2::new(
                row_counts.into_iter().max().unwrap_or(1).max(1) as f32 * 220.0 + 20.0,
                720.0,
            ),
        );
        snapshot.validate().expect("valid Overview scene");
        snapshot
    }
}

/// One-shot export. Repeated live projections should retain an OverviewProjection.
pub fn overview_scene(overview: &OverviewSnapshot) -> SceneSnapshot {
    let digest = blake3::hash(&serde_json::to_vec(overview).expect("serializable Overview"));
    let epoch = SceneEpoch(u64::from_le_bytes(
        digest.as_bytes()[..8].try_into().unwrap(),
    ));
    let mut projection = OverviewProjection::new(epoch);
    projection.project(overview);
    projection.previous.unwrap().1
}
