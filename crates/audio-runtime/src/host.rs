//! Control-thread ownership of the shared stream and its product graphs.

mod mount;
pub use mount::{AudioMount, MountCx};

use super::{AudioRuntime, CpalStreamInfo, FirewheelConfig, Health, RuntimeConfig, RuntimeError};
use firewheel::{
    channel_config::{ChannelConfig, NonZeroChannelCount},
    collector::GlobalRtGc,
    error::UpdateError,
    node::NodeID,
    nodes::volume::{VolumeNode, VolumeNodeConfig},
};
use std::{
    cell::{RefCell, RefMut},
    collections::{BTreeMap, BTreeSet},
    fmt,
    rc::Rc,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MountId(u64);

/// Graph ports a product requires. Output-only products use the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MountNeeds {
    pub input_channels: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MountError {
    Closed,
    Stale,
    Busy,
    Unsupported(String),
    Graph(String),
}

impl fmt::Display for MountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Closed => f.write_str("audio host is closed"),
            Self::Stale => f.write_str("audio mount is stale"),
            Self::Busy => f.write_str("audio host graph is already borrowed"),
            Self::Unsupported(reason) | Self::Graph(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for MountError {}

fn graph_error(error: impl fmt::Debug) -> MountError {
    MountError::Graph(format!("{error:?}"))
}

fn update_error(error: MountError) -> RuntimeError {
    RuntimeError::Update(error.to_string())
}

struct MountRecord {
    label: String,
    bus: NodeID,
    nodes: RefCell<BTreeSet<NodeID>>,
}

struct StreamInfo {
    sample_rate: u32,
    native: Option<CpalStreamInfo>,
    offline_frames: Option<u64>,
    graph_channels: ChannelConfig,
    update_deferred: bool,
}

impl StreamInfo {
    fn new(runtime: &AudioRuntime, graph: FirewheelConfig) -> Self {
        Self {
            sample_rate: runtime.sample_rate(),
            native: runtime.stream_info().cloned(),
            offline_frames: runtime.offline_frames(),
            update_deferred: false,
            graph_channels: ChannelConfig::new(graph.num_graph_inputs, graph.num_graph_outputs),
        }
    }
}

#[derive(Default)]
struct HostState {
    stream: Option<StreamInfo>,
    generation: u64,
    next_mount: u64,
    mounts: BTreeMap<MountId, Rc<MountRecord>>,
    pending_unmount: Vec<MountId>,
    device_messages: u64,
}

impl HostState {
    fn invalidate(&mut self) {
        self.generation += 1;
        self.stream = None;
        self.mounts.clear();
        self.pending_unmount.clear();
    }
}

struct OfflineFormat {
    rate: u32,
    inputs: u32,
    outputs: u32,
}

struct HostInner {
    // A service frame releases the graph for its owner's callback, but still
    // excludes a second owner service or reopen.
    owner: RefCell<()>,
    runtime: RefCell<Option<AudioRuntime>>,
    // Metadata remains available during a mount callback, including when another
    // mount's destructor needs to enqueue work on this same host.
    state: RefCell<HostState>,
    offline: Option<OfflineFormat>,
}

/// Keeps the runtime alive for one graph operation. A reentrant close
/// invalidates handles immediately and releases the stream as the borrow ends.
struct GraphBorrow<'a> {
    runtime: RefMut<'a, Option<AudioRuntime>>,
    state: &'a RefCell<HostState>,
}

impl Drop for GraphBorrow<'_> {
    fn drop(&mut self) {
        if self.state.borrow().stream.is_none() {
            self.runtime.take();
        }
    }
}

/// The process owner's Firewheel graph and backend. Clones share the same stream
/// and are confined to the control thread.
#[derive(Clone)]
pub struct AudioHost(Rc<HostInner>);

impl AudioHost {
    /// Open the selected devices.
    ///
    /// # Errors
    /// Returns the device error when activation fails.
    pub fn open(config: RuntimeConfig) -> Result<Self, RuntimeError> {
        Ok(Self::new(AudioRuntime::open(&config)?, config.graph, None))
    }

    /// Open a graph driven by explicit render calls.
    ///
    /// # Errors
    /// Returns the activation error for an unsupported offline format.
    pub fn offline(
        graph: FirewheelConfig,
        sample_rate: u32,
        inputs: u32,
        outputs: u32,
    ) -> Result<Self, RuntimeError> {
        let runtime = AudioRuntime::offline(graph, sample_rate, inputs, outputs)?;
        Ok(Self::new(
            runtime,
            graph,
            Some(OfflineFormat {
                rate: sample_rate,
                inputs,
                outputs,
            }),
        ))
    }

    fn new(runtime: AudioRuntime, graph: FirewheelConfig, offline: Option<OfflineFormat>) -> Self {
        let stream = Some(StreamInfo::new(&runtime, graph));
        Self(Rc::new(HostInner {
            owner: RefCell::new(()),
            runtime: RefCell::new(Some(runtime)),
            state: RefCell::new(HostState {
                stream,
                ..HostState::default()
            }),
            offline,
        }))
    }

    fn borrow_graph(&self) -> Result<GraphBorrow<'_>, MountError> {
        Ok(GraphBorrow {
            runtime: self
                .0
                .runtime
                .try_borrow_mut()
                .map_err(|_| MountError::Busy)?,
            state: &self.0.state,
        })
    }

    /// Create a unity-gain bus wired to every graph output channel.
    ///
    /// # Errors
    /// Returns an error for a closed or busy host, missing graph ports, or a Firewheel failure.
    pub fn mount(&self, label: &str, needs: MountNeeds) -> Result<AudioMount, MountError> {
        let mut graph = self.borrow_graph()?;
        let runtime = graph.runtime.as_mut().ok_or(MountError::Closed)?;
        let channels = self
            .0
            .state
            .borrow()
            .stream
            .as_ref()
            .ok_or(MountError::Closed)?
            .graph_channels;
        if needs.input_channels > channels.num_inputs.get() {
            return Err(MountError::Unsupported(format!(
                "{label} needs {} graph inputs, host has {}",
                needs.input_channels,
                channels.num_inputs.get()
            )));
        }
        let outputs = NonZeroChannelCount::new(channels.num_outputs.get())
            .ok_or_else(|| MountError::Unsupported("audio graph has no outputs".into()))?;
        let context = runtime.context_mut();
        let bus = context
            .add_node(
                VolumeNode::from_linear(1.0),
                Some(VolumeNodeConfig { channels: outputs }),
            )
            .map_err(graph_error)?;
        let ports: Vec<_> = (0..channels.num_outputs.get())
            .map(|port| (port, port))
            .collect();
        if let Err(error) = context.connect(bus, context.graph_out_node_id(), &ports, false) {
            let _ = context.remove_node(bus);
            return Err(graph_error(error));
        }
        let mut state = self.0.state.borrow_mut();
        let id = MountId(state.next_mount);
        state.next_mount += 1;
        state.mounts.insert(
            id,
            Rc::new(MountRecord {
                label: label.to_owned(),
                bus,
                nodes: RefCell::default(),
            }),
        );
        Ok(AudioMount::new(self.clone(), id, state.generation))
    }

    fn remove_mount(&self, id: MountId, runtime: &mut AudioRuntime) {
        let record = self.0.state.borrow_mut().mounts.remove(&id);
        if let Some(record) = record {
            let cx = runtime.context_mut();
            for node in &*record.nodes.borrow() {
                let _ = cx.remove_node(*node);
            }
            let _ = cx.remove_node(record.bus);
        }
    }

    /// Poll health, release deferred mounts and update Firewheel once per owner frame.
    /// A stopped stream returns its final health and invalidates all handles.
    ///
    /// # Errors
    /// Returns an error for a closed or busy host, or a failed Firewheel update.
    /// A graph compilation failure closes the host. A full processor queue
    /// retains the active mounts and pending work; see [`Self::update_deferred`].
    pub fn service(&self) -> Result<Health, RuntimeError> {
        self.service_with(|_| {})
    }

    /// Poll first, let the owner queue this frame's mount events, and then
    /// flush them with a single graph update. A stopped stream skips the callback.
    ///
    /// # Errors
    /// As in [`Self::service`]. Recursive service and reopen are refused during
    /// the callback. Closing the host there cancels the remaining update.
    pub fn service_with(
        &self,
        before_update: impl FnOnce(&Health),
    ) -> Result<Health, RuntimeError> {
        let _owner = self
            .0
            .owner
            .try_borrow_mut()
            .map_err(|_| update_error(MountError::Busy))?;
        let health = {
            let mut graph = self.borrow_graph().map_err(update_error)?;
            let runtime = graph
                .runtime
                .as_mut()
                .ok_or_else(|| update_error(MountError::Closed))?;
            let health = runtime.poll();
            self.0.state.borrow_mut().device_messages = runtime.device_message_count();
            health
        };
        if !health.all_ok() {
            self.close();
            return Ok(health);
        }
        before_update(&health);
        let mut graph = self.borrow_graph().map_err(update_error)?;
        let runtime = graph
            .runtime
            .as_mut()
            .ok_or_else(|| update_error(MountError::Closed))?;
        let pending = std::mem::take(&mut self.0.state.borrow_mut().pending_unmount);
        for id in pending {
            self.remove_mount(id, runtime);
        }
        // Firewheel restores the unsent schedule and events to its control queue.
        // Keep this typed error until we have distinguished backpressure from loss.
        let deferred = match runtime.context_mut().update() {
            Ok(()) => false,
            Err(UpdateError::MsgChannelFull) => true,
            Err(error) => {
                self.close();
                return Err(RuntimeError::Update(format!("{error:?}")));
            },
        };
        GlobalRtGc::collect();
        if let Some(stream) = &mut self.0.state.borrow_mut().stream {
            stream.update_deferred = deferred;
        }
        Ok(health)
    }

    /// Replace the graph and invalidate its mounts. An offline host keeps its
    /// offline stream format. A native host uses the new device selection.
    ///
    /// # Errors
    /// A busy host refuses replacement. A failed activation leaves the host closed.
    pub fn reopen(&self, config: RuntimeConfig) -> Result<(), RuntimeError> {
        let _owner = self
            .0
            .owner
            .try_borrow_mut()
            .map_err(|_| RuntimeError::Open(MountError::Busy.to_string()))?;
        let mut graph = self
            .borrow_graph()
            .map_err(|e| RuntimeError::Open(e.to_string()))?;
        self.0.state.borrow_mut().invalidate();
        graph.runtime.take();
        let runtime = match &self.0.offline {
            Some(format) => {
                AudioRuntime::offline(config.graph, format.rate, format.inputs, format.outputs)?
            },
            None => AudioRuntime::open(&config)?,
        };
        let mut state = self.0.state.borrow_mut();
        state.stream = Some(StreamInfo::new(&runtime, config.graph));
        state.device_messages = 0;
        *graph.runtime = Some(runtime);
        Ok(())
    }

    /// Close the stream and invalidate every mount. Inside a graph callback,
    /// the stream is released when that callback returns.
    pub fn close(&self) {
        if self.0.state.borrow().stream.is_some() {
            self.0.state.borrow_mut().invalidate();
            // A currently active borrow will release the runtime in its destructor.
            drop(self.borrow_graph());
        }
    }

    #[must_use]
    pub fn generation(&self) -> u64 {
        self.0.state.borrow().generation
    }

    #[must_use]
    pub fn sample_rate(&self) -> Option<u32> {
        self.0.state.borrow().stream.as_ref().map(|s| s.sample_rate)
    }

    #[must_use]
    pub fn is_native(&self) -> bool {
        self.0
            .state
            .borrow()
            .stream
            .as_ref()
            .is_some_and(|s| s.native.is_some())
    }

    #[must_use]
    pub fn stream_info(&self) -> Option<CpalStreamInfo> {
        self.0
            .state
            .borrow()
            .stream
            .as_ref()
            .and_then(|s| s.native.clone())
    }

    /// CPAL messages polled in the most recent stream, including its final status.
    #[must_use]
    pub fn device_message_count(&self) -> u64 {
        self.0.state.borrow().device_messages
    }

    /// The processor queue was full at the last update. Firewheel retains
    /// the pending work and the next owner service retries it.
    #[must_use]
    pub fn update_deferred(&self) -> bool {
        self.0
            .state
            .borrow()
            .stream
            .as_ref()
            .is_some_and(|s| s.update_deferred)
    }

    /// Drive the offline processor with interleaved buffers.
    ///
    /// # Errors
    /// Returns an error for a busy, native or closed host or invalid buffers.
    pub fn render(&self, input: &[f32], output: &mut [f32]) -> Result<(), RuntimeError> {
        let mut graph = self.borrow_graph().map_err(update_error)?;
        let runtime = graph
            .runtime
            .as_mut()
            .ok_or(RuntimeError::WrongBackend("runtime is not offline"))?;
        runtime.render(input, output)?;
        if let Some(info) = &mut self.0.state.borrow_mut().stream {
            info.offline_frames = runtime.offline_frames();
        }
        Ok(())
    }

    #[must_use]
    pub fn offline_frames(&self) -> Option<u64> {
        self.0
            .state
            .borrow()
            .stream
            .as_ref()
            .and_then(|s| s.offline_frames)
    }

    #[must_use]
    pub fn mount_labels(&self) -> Vec<(MountId, String)> {
        self.0
            .state
            .borrow()
            .mounts
            .iter()
            .map(|(&id, record)| (id, record.label.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests;
