use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use workbench::{
    ContentSource, SplitAxis, TabStack, Tile, TileBranch, TileEvent, TileId, TileTree, Workbench,
    WorkbenchEffect, WorkbenchOutcome,
};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspacePanel {
    Overview,
    Practice,
    Set,
    Related,
    Arrangement,
    Hocket,
    Settings,
}

impl WorkspacePanel {
    pub const ALL: [Self; 7] = [
        Self::Overview,
        Self::Practice,
        Self::Set,
        Self::Related,
        Self::Arrangement,
        Self::Hocket,
        Self::Settings,
    ];

    pub const fn tile_id(self) -> TileId {
        match self {
            Self::Overview => TileId(0x574f_4d45),
            Self::Practice => TileId(0x574f_5052),
            Self::Set => TileId(0x574f_5345),
            Self::Related => TileId(0x574f_5245),
            Self::Arrangement => TileId(0x574f_4152),
            Self::Hocket => TileId(0x574f_484b),
            Self::Settings => TileId(0x574f_5347),
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Practice => "Practice",
            Self::Set => "Set",
            Self::Related => "Related",
            Self::Arrangement => "Arrangement",
            Self::Hocket => "Hocket",
            Self::Settings => "Settings",
        }
    }

    fn lane(self) -> (&'static str, &'static str) {
        match self {
            Self::Overview => ("woodshed.overview", "overview"),
            Self::Practice => ("woodshed.practice", "stage"),
            Self::Set => ("woodshed.set", "rehearsal"),
            Self::Related => ("woodshed.related", "stage"),
            Self::Arrangement => ("woodshed.arrangement", "stage"),
            Self::Hocket => ("woodshed.hocket", "recorder"),
            Self::Settings => ("woodshed.settings", "settings"),
        }
    }

    fn tile(self) -> Tile {
        let (kind, id) = self.lane();
        Tile {
            id: self.tile_id(),
            title: self.label().to_string(),
            content: ContentSource::Open {
                kind: kind.to_string(),
                id: id.to_string(),
            },
            accent: None,
        }
    }

    fn from_tile(tile: &Tile) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|panel| panel.tile_id() == tile.id)
    }

    const fn former_label(self) -> Option<&'static str> {
        match self {
            Self::Overview => Some("Mere"),
            _ => None,
        }
    }

    fn validates_tile(self, tile: &Tile) -> bool {
        let expected = self.tile();
        tile.id == expected.id
            && (tile.title == expected.title || self.former_label() == Some(tile.title.as_str()))
            && tile.content == expected.content
            && tile.accent.is_none()
    }
}

fn relabel_panels(tree: &mut TileTree) {
    match tree {
        TileTree::Stack(stack) => {
            for tile in &mut stack.tabs {
                if let Some(panel) = WorkspacePanel::from_tile(tile) {
                    tile.title = panel.label().to_string();
                }
            }
        },
        TileTree::Split { children, .. } => {
            for child in children {
                relabel_panels(&mut child.tree);
            }
        },
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum WorkspaceEvent {
    Tile(TileEvent),
}

impl WorkspaceEvent {
    pub fn activate(panel: WorkspacePanel) -> Self {
        Self::Tile(TileEvent::Activated(panel.tile_id()))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkspaceEffect {
    TearOut { panel: WorkspacePanel },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkspaceOutcome {
    Activated(WorkspacePanel),
    Changed,
    Unchanged,
    Effect(WorkspaceEffect),
}

#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceSnapshot {
    tree: TileTree,
    active_panel: Option<WorkspacePanel>,
}

#[derive(Debug)]
pub enum WorkspaceSnapshotError {
    Encode(serde_json::Error),
    Decode(serde_json::Error),
    Invalid(String),
}

impl std::fmt::Display for WorkspaceSnapshotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Encode(error) => write!(f, "could not encode Woodshed workspace: {error}"),
            Self::Decode(error) => write!(f, "could not decode Woodshed workspace: {error}"),
            Self::Invalid(reason) => write!(f, "invalid Woodshed workspace: {reason}"),
        }
    }
}

impl std::error::Error for WorkspaceSnapshotError {}

#[derive(Deserialize, Serialize)]
struct WorkspaceSnapshotDto {
    tree: WorkspaceTreeDto,
    active_panel: Option<WorkspacePanel>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum WorkspaceTreeDto {
    Split {
        axis: WorkspaceAxisDto,
        children: Vec<WorkspaceBranchDto>,
    },
    Stack {
        tabs: Vec<WorkspaceTileDto>,
        active: usize,
    },
}

#[derive(Deserialize, Serialize)]
struct WorkspaceBranchDto {
    fraction: f32,
    tree: WorkspaceTreeDto,
}

#[derive(Deserialize, Serialize)]
struct WorkspaceTileDto {
    panel: WorkspacePanel,
    id: u64,
    title: String,
    kind: String,
    content_id: String,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum WorkspaceAxisDto {
    Row,
    Column,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WoodshedWorkspace {
    workbench: Workbench,
    active_panel: Option<WorkspacePanel>,
}

impl Default for WoodshedWorkspace {
    fn default() -> Self {
        Self::new()
    }
}

impl WoodshedWorkspace {
    pub fn new() -> Self {
        Self {
            workbench: Workbench::new(TileTree::stack(
                WorkspacePanel::ALL
                    .into_iter()
                    .map(WorkspacePanel::tile)
                    .collect(),
                1,
            )),
            active_panel: Some(WorkspacePanel::Practice),
        }
    }

    pub fn tree(&self) -> &TileTree {
        self.workbench.tree()
    }

    pub fn active_panel(&self) -> Option<WorkspacePanel> {
        self.active_panel
    }

    pub fn snapshot(&self) -> WorkspaceSnapshot {
        WorkspaceSnapshot {
            tree: self.tree().clone(),
            active_panel: self.active_panel,
        }
    }

    pub fn restore(snapshot: WorkspaceSnapshot) -> Self {
        Self {
            workbench: Workbench::new(snapshot.tree),
            active_panel: snapshot.active_panel,
        }
    }

    pub fn to_snapshot_json(&self) -> Result<String, WorkspaceSnapshotError> {
        let dto = WorkspaceSnapshotDto::from_workspace(self)?;
        serde_json::to_string(&dto).map_err(WorkspaceSnapshotError::Encode)
    }

    pub fn from_snapshot_json(json: &str) -> Result<Self, WorkspaceSnapshotError> {
        let dto = serde_json::from_str::<WorkspaceSnapshotDto>(json)
            .map_err(WorkspaceSnapshotError::Decode)?;
        let mut panels = BTreeSet::new();
        let mut tree = dto.tree.into_tree(&mut panels, true)?;
        relabel_panels(&mut tree);
        if let Some(panel) = dto.active_panel {
            if !panels.contains(&panel.tile_id().0) {
                return Err(WorkspaceSnapshotError::Invalid(format!(
                    "active panel {} is not present in the workspace",
                    panel.label()
                )));
            }
        } else if !panels.is_empty() {
            return Err(WorkspaceSnapshotError::Invalid(
                "a non-empty workspace must name its active panel".to_string(),
            ));
        }
        Ok(Self {
            workbench: Workbench::new(tree),
            active_panel: dto.active_panel,
        })
    }

    pub fn ensure_panel(&mut self, panel: WorkspacePanel) {
        if self.tree().find(panel.tile_id()).is_some() {
            return;
        }
        fn append(tree: &mut TileTree, tile: &Tile) -> bool {
            match tree {
                TileTree::Stack(stack) => {
                    stack.tabs.push(tile.clone());
                    true
                },
                TileTree::Split { children, .. } => children
                    .iter_mut()
                    .any(|child| append(&mut child.tree, tile)),
            }
        }
        let mut tree = self.tree().clone();
        if !append(&mut tree, &panel.tile()) {
            tree = TileTree::Stack(TabStack {
                tabs: vec![panel.tile()],
                active: 0,
            });
        }
        self.workbench = Workbench::new(tree);
    }

    pub fn apply(&mut self, event: WorkspaceEvent) -> WorkspaceOutcome {
        let WorkspaceEvent::Tile(event) = event;
        if !workspace_event_is_canonical(&self.workbench, &event) {
            return WorkspaceOutcome::Unchanged;
        }
        let activated_panel = match event {
            TileEvent::Activated(tile) => {
                self.tree().find(tile).and_then(WorkspacePanel::from_tile)
            },
            _ => None,
        };
        match self.workbench.apply(&event) {
            WorkbenchOutcome::Applied => match event {
                TileEvent::Activated(tile) => {
                    let panel = activated_panel
                        .or_else(|| self.tree().find(tile).and_then(WorkspacePanel::from_tile));
                    self.active_panel = panel;
                    panel.map_or(WorkspaceOutcome::Changed, WorkspaceOutcome::Activated)
                },
                TileEvent::Closed(tile) => {
                    if self
                        .active_panel
                        .is_some_and(|panel| panel.tile_id() == tile)
                    {
                        self.active_panel = first_active_panel(self.tree());
                    }
                    WorkspaceOutcome::Changed
                },
                TileEvent::Dragged { .. } | TileEvent::DividerMoved { .. } => {
                    WorkspaceOutcome::Changed
                },
            },
            WorkbenchOutcome::Unchanged => {
                activated_panel.map_or(WorkspaceOutcome::Unchanged, |panel| {
                    self.active_panel = Some(panel);
                    WorkspaceOutcome::Activated(panel)
                })
            },
            WorkbenchOutcome::Effect(WorkbenchEffect::TearOut { tile }) => self
                .tree()
                .find(tile)
                .and_then(WorkspacePanel::from_tile)
                .map_or(WorkspaceOutcome::Unchanged, |panel| {
                    WorkspaceOutcome::Effect(WorkspaceEffect::TearOut { panel })
                }),
        }
    }
}

impl WorkspaceSnapshotDto {
    fn from_workspace(workspace: &WoodshedWorkspace) -> Result<Self, WorkspaceSnapshotError> {
        let mut panels = BTreeSet::new();
        WorkspaceTreeDto::validate_tree(workspace.tree(), &mut panels, true)?;
        if let Some(panel) = workspace.active_panel {
            if !panels.contains(&panel.tile_id().0) {
                return Err(WorkspaceSnapshotError::Invalid(format!(
                    "active panel {} is not present in the workspace",
                    panel.label()
                )));
            }
        } else if !panels.is_empty() {
            return Err(WorkspaceSnapshotError::Invalid(
                "a non-empty workspace must name its active panel".to_string(),
            ));
        }
        Ok(Self {
            tree: WorkspaceTreeDto::from_tree(workspace.tree())?,
            active_panel: workspace.active_panel,
        })
    }
}

fn first_active_panel(tree: &TileTree) -> Option<WorkspacePanel> {
    match tree {
        TileTree::Stack(stack) => stack
            .tabs
            .get(stack.active)
            .and_then(WorkspacePanel::from_tile),
        TileTree::Split { children, .. } => children
            .iter()
            .find_map(|branch| first_active_panel(&branch.tree)),
    }
}

fn workspace_event_is_canonical(workbench: &Workbench, event: &TileEvent) -> bool {
    let TileEvent::DividerMoved { split, fractions } = event else {
        return true;
    };
    workbench
        .tree()
        .fractions_at(split)
        .is_some_and(|existing| {
            existing.len() == fractions.len()
                && fractions
                    .iter()
                    .all(|fraction| fraction.is_finite() && *fraction > 0.0)
                && (fractions.iter().sum::<f32>() - 1.0).abs() <= 0.0001
        })
}

#[cfg(test)]
#[path = "workspace/tests.rs"]
mod tests;

#[path = "workspace/tree.rs"]
mod tree;
