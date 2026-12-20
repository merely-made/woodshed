use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::ids::{NodeId, TrackId};
use crate::phrase::{Layer, Phrase};
use crate::session::{Session, TimeSignature};
use crate::track::{PlaybackMode, Track, TrackColor};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Edit {
    Genesis,

    SetBpm {
        from: f32,
        to: f32,
    },
    SetTimeSignature {
        from: TimeSignature,
        to: TimeSignature,
    },
    SetBarsPerPhrase {
        from: u8,
        to: u8,
    },
    SetMasterClock {
        from: bool,
        to: bool,
    },
    SetCountInBars {
        from: u8,
        to: u8,
    },

    AddTrack {
        track: Track,
    },

    RenameTrack {
        track_id: TrackId,
        from: String,
        to: String,
    },
    SetTrackColor {
        track_id: TrackId,
        from: TrackColor,
        to: TrackColor,
    },
    ArmTrack {
        track_id: TrackId,
        from: bool,
        to: bool,
    },
    MuteTrack {
        track_id: TrackId,
        from: bool,
        to: bool,
    },

    AppendLayer {
        track_id: TrackId,
        phrase: Phrase,
        layer: Layer,
    },
    SetLayerGain {
        track_id: TrackId,
        layer_index: u16,
        from: f32,
        to: f32,
    },
    SetLayerMute {
        track_id: TrackId,
        layer_index: u16,
        from: bool,
        to: bool,
    },

    SetTrackPlaybackMode {
        track_id: TrackId,
        from: PlaybackMode,
        to: PlaybackMode,
    },
    SelectActiveLayer {
        track_id: TrackId,
        from: Option<u16>,
        to: Option<u16>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryNode {
    pub id: NodeId,
    pub parent: Option<NodeId>,
    pub edit: Edit,
    pub timestamp_ms: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum HistoryError {
    UnknownNode(NodeId),
    MissingRoot(NodeId),
    MissingHead(NodeId),
    KeyMismatch { key: NodeId, id: NodeId },
    InvalidRoot(NodeId),
    UnexpectedRoot(NodeId),
    UnexpectedGenesis(NodeId),
    Cycle(NodeId),
    DifferentRoot { local: NodeId, incoming: NodeId },
    ConflictingNode(NodeId),
    MissingParent { node: NodeId, parent: NodeId },
}

impl std::fmt::Display for HistoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownNode(id) => write!(f, "history checkout target {id} is unknown"),
            Self::MissingRoot(id) => write!(f, "history root {id} is missing"),
            Self::MissingHead(id) => write!(f, "history head {id} is missing"),
            Self::KeyMismatch { key, id } => {
                write!(f, "history key {key} disagrees with node {id}")
            },
            Self::InvalidRoot(id) => write!(f, "history root {id} must be parentless Genesis"),
            Self::UnexpectedRoot(id) => write!(f, "history node {id} is an additional root"),
            Self::UnexpectedGenesis(id) => write!(f, "history node {id} is a non-root Genesis"),
            Self::Cycle(id) => write!(f, "history contains a cycle at {id}"),
            Self::DifferentRoot { local, incoming } => {
                write!(
                    f,
                    "cannot integrate histories with roots {local} and {incoming}"
                )
            },
            Self::ConflictingNode(id) => write!(f, "history node {id} conflicts with local data"),
            Self::MissingParent { node, parent } => {
                write!(f, "history node {node} references missing parent {parent}")
            },
        }
    }
}

impl std::error::Error for HistoryError {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct History {
    pub root: NodeId,
    pub head: NodeId,
    pub nodes: BTreeMap<NodeId, HistoryNode>,
}

impl History {
    pub fn new() -> Self {
        let root = NodeId::new();
        let mut nodes = BTreeMap::new();
        nodes.insert(
            root,
            HistoryNode {
                id: root,
                parent: None,
                edit: Edit::Genesis,
                timestamp_ms: 0,
            },
        );
        Self {
            root,
            head: root,
            nodes,
        }
    }

    pub fn validate(&self) -> Result<(), HistoryError> {
        let root = self
            .nodes
            .get(&self.root)
            .ok_or(HistoryError::MissingRoot(self.root))?;
        if !self.nodes.contains_key(&self.head) {
            return Err(HistoryError::MissingHead(self.head));
        }
        if root.parent.is_some() || !matches!(root.edit, Edit::Genesis) {
            return Err(HistoryError::InvalidRoot(self.root));
        }
        for (key, node) in &self.nodes {
            if *key != node.id {
                return Err(HistoryError::KeyMismatch {
                    key: *key,
                    id: node.id,
                });
            }
            if let Some(parent) = node.parent {
                if !self.nodes.contains_key(&parent) {
                    return Err(HistoryError::MissingParent { node: *key, parent });
                }
            } else if *key != self.root {
                return Err(HistoryError::UnexpectedRoot(*key));
            }
        }
        let mut rooted = BTreeSet::from([self.root]);
        for start in self.nodes.keys().copied() {
            let mut path = BTreeSet::new();
            let mut current = start;
            while !rooted.contains(&current) {
                if !path.insert(current) {
                    return Err(HistoryError::Cycle(current));
                }
                current = self.nodes[&current]
                    .parent
                    .ok_or(HistoryError::UnexpectedRoot(current))?;
            }
            rooted.extend(path);
        }
        for (id, node) in &self.nodes {
            if *id != self.root && matches!(node.edit, Edit::Genesis) {
                return Err(HistoryError::UnexpectedGenesis(*id));
            }
        }
        Ok(())
    }

    pub fn commit(&mut self, edit: Edit, session: &mut Session, timestamp_ms: u64) -> NodeId {
        edit.apply(session);
        let id = NodeId::new();
        self.nodes.insert(
            id,
            HistoryNode {
                id,
                parent: Some(self.head),
                edit,
                timestamp_ms,
            },
        );
        self.head = id;
        id
    }

    pub fn checkout(&mut self, target: NodeId, session: &mut Session) -> Result<(), HistoryError> {
        let root = self
            .nodes
            .get(&self.root)
            .ok_or(HistoryError::MissingRoot(self.root))?;
        if root.id != self.root {
            return Err(HistoryError::KeyMismatch {
                key: self.root,
                id: root.id,
            });
        }
        if root.parent.is_some() || !matches!(root.edit, Edit::Genesis) {
            return Err(HistoryError::InvalidRoot(self.root));
        }
        if !self.nodes.contains_key(&self.head) {
            return Err(HistoryError::MissingHead(self.head));
        }
        if !self.nodes.contains_key(&target) {
            return Err(HistoryError::UnknownNode(target));
        }
        let head_chain = self.ancestor_chain(self.head)?;
        if self.head == target {
            return Ok(());
        }
        let target_chain = self.ancestor_chain(target)?;
        let shared = head_chain
            .iter()
            .rev()
            .zip(target_chain.iter().rev())
            .take_while(|(head, target)| head.id == target.id)
            .count();
        let head_index = head_chain.len() - shared;
        let target_index = target_chain.len() - shared;
        for node in &head_chain[..head_index] {
            node.edit.invert(session);
        }
        for node in target_chain[..target_index].iter().rev() {
            node.edit.apply(session);
        }
        self.head = target;
        Ok(())
    }

    fn ancestor_chain(&self, start: NodeId) -> Result<Vec<&HistoryNode>, HistoryError> {
        let mut chain: Vec<&HistoryNode> = Vec::new();
        let mut current = start;
        loop {
            let node = self.nodes.get(&current).ok_or_else(|| match chain.last() {
                Some(previous) => HistoryError::MissingParent {
                    node: previous.id,
                    parent: current,
                },
                None => HistoryError::UnknownNode(current),
            })?;
            if chain.len() == self.nodes.len() {
                return Err(HistoryError::Cycle(current));
            }
            if node.id != current {
                return Err(HistoryError::KeyMismatch {
                    key: current,
                    id: node.id,
                });
            }
            if current != self.root && matches!(node.edit, Edit::Genesis) {
                return Err(HistoryError::UnexpectedGenesis(current));
            }
            chain.push(node);
            match node.parent {
                Some(parent) => current = parent,
                None if current == self.root => return Ok(chain),
                None => return Err(HistoryError::UnexpectedRoot(current)),
            }
        }
    }

    pub fn integrate(&mut self, incoming: &History) -> Result<usize, HistoryError> {
        if self.root != incoming.root {
            return Err(HistoryError::DifferentRoot {
                local: self.root,
                incoming: incoming.root,
            });
        }
        for (id, incoming_node) in &incoming.nodes {
            if let Some(local_node) = self.nodes.get(id) {
                if local_node != incoming_node {
                    return Err(HistoryError::ConflictingNode(*id));
                }
            }
        }
        let mut combined = self.clone();
        combined.nodes.extend(incoming.nodes.clone());
        combined.validate()?;
        if !combined.nodes.contains_key(&incoming.head) {
            return Err(HistoryError::MissingHead(incoming.head));
        }
        let added = combined.nodes.len() - self.nodes.len();
        *self = combined;
        Ok(added)
    }

    pub fn can_undo(&self) -> bool {
        self.nodes.get(&self.head).and_then(|n| n.parent).is_some()
    }

    pub fn can_redo(&self) -> bool {
        self.nodes.values().any(|n| n.parent == Some(self.head))
    }

    pub fn undo(&mut self, session: &mut Session) -> bool {
        let Some(parent) = self.nodes.get(&self.head).and_then(|n| n.parent) else {
            return false;
        };
        self.checkout(parent, session).is_ok()
    }

    pub fn redo(&mut self, session: &mut Session) -> bool {
        let Some(child) = self
            .nodes
            .values()
            .find(|n| n.parent == Some(self.head))
            .map(|n| n.id)
        else {
            return false;
        };
        self.checkout(child, session).is_ok()
    }
}

impl Default for History {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests;

mod edit;
