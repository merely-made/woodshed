use super::{AudioHost, MountError, MountId, graph_error};
use crate::{AudioRuntime, FirewheelContext};
use firewheel::{
    channel_config::ChannelConfig,
    graph::PortIdx,
    node::{AudioNode, NodeID},
};
use std::collections::BTreeSet;

/// A product's graph nodes and output bus. Dropping this handle retires them.
pub struct AudioMount {
    host: AudioHost,
    id: MountId,
    generation: u64,
    attached: bool,
}

impl AudioMount {
    pub(super) fn new(host: AudioHost, id: MountId, generation: u64) -> Self {
        Self {
            host,
            id,
            generation,
            attached: true,
        }
    }

    #[must_use]
    pub fn id(&self) -> MountId {
        self.id
    }

    #[must_use]
    pub fn host(&self) -> &AudioHost {
        &self.host
    }

    #[must_use]
    pub fn is_current(&self) -> bool {
        self.attached && self.generation == self.host.generation()
    }

    /// Run a control-thread operation inside this mount.
    ///
    /// # Errors
    /// Returns `Stale` for retired handles and `Busy` for nested borrows on the same host.
    pub fn with<R>(&self, f: impl FnOnce(&mut MountCx<'_>) -> R) -> Result<R, MountError> {
        if !self.is_current() {
            return Err(MountError::Stale);
        }
        let mut graph = self.host.borrow_graph()?;
        let runtime = graph.runtime.as_mut().ok_or(MountError::Closed)?;
        let (record, channels) = {
            let state = self.host.0.state.borrow();
            (
                state
                    .mounts
                    .get(&self.id)
                    .cloned()
                    .ok_or(MountError::Stale)?,
                state
                    .stream
                    .as_ref()
                    .ok_or(MountError::Closed)?
                    .graph_channels,
            )
        };
        let mut nodes = record.nodes.borrow_mut();
        Ok(f(&mut MountCx {
            runtime,
            nodes: &mut nodes,
            bus: record.bus,
            channels,
        }))
    }

    /// Retire this mount while keeping access to its host. Safe to repeat.
    pub fn unmount(&mut self) {
        if !self.is_current() {
            return;
        }
        self.attached = false;
        if let Ok(mut graph) = self.host.borrow_graph() {
            if let Some(runtime) = graph.runtime.as_mut() {
                self.host.remove_mount(self.id, runtime);
            }
        } else {
            self.host.0.state.borrow_mut().pending_unmount.push(self.id);
        }
    }
}

impl Drop for AudioMount {
    fn drop(&mut self) {
        self.unmount();
    }
}

/// The graph operations available to a mounted product during one callback.
pub struct MountCx<'a> {
    runtime: &'a mut AudioRuntime,
    nodes: &'a mut BTreeSet<NodeID>,
    bus: NodeID,
    channels: ChannelConfig,
}

impl MountCx<'_> {
    /// Add a node to this mount's ownership.
    ///
    /// # Errors
    /// Returns a graph error if Firewheel rejects the node.
    pub fn add_node<T: AudioNode + 'static>(
        &mut self,
        node: T,
        config: Option<T::Configuration>,
    ) -> Result<NodeID, MountError> {
        let id = self
            .runtime
            .context_mut()
            .add_node(node, config)
            .map_err(graph_error)?;
        self.nodes.insert(id);
        Ok(id)
    }

    /// Retire an explicitly added node.
    ///
    /// # Errors
    /// Returns a graph error for a foreign node, a bus, or a Firewheel error.
    pub fn remove_node(&mut self, id: NodeID) -> Result<(), MountError> {
        if !self.nodes.contains(&id) {
            return Err(MountError::Graph(
                "can only remove this mount's product nodes".into(),
            ));
        }
        self.runtime
            .context_mut()
            .remove_node(id)
            .map_err(graph_error)?;
        self.nodes.remove(&id);
        Ok(())
    }

    /// Connect product nodes, the shared input as a source, or this bus as a destination.
    ///
    /// # Errors
    /// Returns a graph error for foreign nodes, invalid ports or a graph cycle.
    pub fn connect(
        &mut self,
        from: NodeID,
        to: NodeID,
        ports: &[(PortIdx, PortIdx)],
    ) -> Result<(), MountError> {
        if !(from == self.input() || self.nodes.contains(&from))
            || !(to == self.bus || self.nodes.contains(&to))
        {
            return Err(MountError::Graph(
                "connection crosses the mount boundary".into(),
            ));
        }
        self.runtime
            .context_mut()
            .connect(from, to, ports, true)
            .map_err(graph_error)?;
        Ok(())
    }

    #[must_use]
    pub fn output(&self) -> NodeID {
        self.bus
    }

    #[must_use]
    pub fn input(&self) -> NodeID {
        self.runtime.context().graph_in_node_id()
    }

    #[must_use]
    pub fn sample_rate(&self) -> u32 {
        self.runtime.sample_rate()
    }

    #[must_use]
    pub fn input_channels(&self) -> u32 {
        self.channels.num_inputs.get()
    }

    #[must_use]
    pub fn output_channels(&self) -> u32 {
        self.channels.num_outputs.get()
    }

    /// Whether the backend can currently supply physical or offline input frames.
    #[must_use]
    pub fn input_ok(&self) -> bool {
        self.runtime.input_channels() > 0 && self.runtime.input_ok()
    }

    /// Firewheel access for node state, events, parameter queues and memo updates.
    /// Use this mount's methods for graph topology so its nodes can be retired.
    pub fn context(&mut self) -> &mut FirewheelContext {
        self.runtime.context_mut()
    }
}
