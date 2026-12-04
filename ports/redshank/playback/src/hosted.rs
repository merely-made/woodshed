//! The host owns Firewheel on its thread. The decoder worker requests writers
//! here and continues to push PCM through their usual resampling channels.

use std::sync::{
    Arc, Mutex, Weak,
    atomic::{AtomicU8, Ordering},
};

use anyhow::{Result, anyhow};
use audio_runtime::{AudioHost, MountError};
use firewheel::node::NodeID;

use crate::{backend::Sink, output::PlaybackGraph};

pub(super) struct WriterRequest {
    rate: u32,
    channels: u32,
    reply: Mutex<Option<Result<Sink>>>,
}

struct Shared {
    gain: AtomicU8,
    pending: Mutex<Vec<Weak<WriterRequest>>>,
}

/// The worker only holds a weak reference to the owner's graph driver.
#[derive(Clone)]
pub(super) struct HostedClient(Weak<Shared>);

impl HostedClient {
    pub(super) fn is_current(&self) -> bool {
        self.0.strong_count() != 0
    }

    pub(super) fn set_volume(&self, percent: u8) {
        if let Some(shared) = self.0.upgrade() {
            shared.gain.store(percent, Ordering::Relaxed);
        }
    }

    pub(super) fn sink(
        &self,
        rate: u32,
        channels: u32,
        request: &mut Option<Arc<WriterRequest>>,
    ) -> Result<Option<Sink>> {
        let shared = self
            .0
            .upgrade()
            .ok_or_else(|| anyhow!("Redshank audio mount was retired"))?;
        let writer = request.get_or_insert_with(|| {
            let writer = Arc::new(WriterRequest {
                rate,
                channels,
                reply: Mutex::default(),
            });
            let mut pending = shared.pending.lock().unwrap_or_else(|e| e.into_inner());
            // A host may suspend its frames while the worker loads or seeks.
            // Keep at most the current episode and preview requests.
            pending.retain(|request| request.strong_count() != 0);
            pending.push(Arc::downgrade(&writer));
            writer
        });
        writer
            .reply
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .transpose()
    }
}

/// The graph half of a hosted Redshank player. Keep it with the surface, on
/// the thread that owns the audio host. Dropping it releases the entire mount.
pub struct PlaybackMount {
    graph: PlaybackGraph,
    shared: Option<Arc<Shared>>,
    writers: Vec<(Weak<WriterRequest>, NodeID)>,
}

impl PlaybackMount {
    pub(super) fn new(host: &AudioHost) -> Result<(Self, HostedClient)> {
        let graph = PlaybackGraph::mount(host, 100)?;
        let shared = Arc::new(Shared {
            gain: AtomicU8::new(100),
            pending: Mutex::default(),
        });
        let client = HostedClient(Arc::downgrade(&shared));
        Ok((
            Self {
                graph,
                shared: Some(shared),
                writers: Vec::new(),
            },
            client,
        ))
    }

    /// Admit and retire Redshank's writers and apply its gain. Call once per
    /// frame before the process owner's single `AudioHost::service` call.
    /// After a host reopen, create a new player and mount.
    ///
    /// # Errors
    /// Reports a busy or stale mount, or a failed graph edit.
    pub fn tick(&mut self) -> Result<()> {
        let cleanup = self.graph.mount.with(|cx| {
            let mut i = 0;
            while i < self.writers.len() {
                let (request, node) = &self.writers[i];
                if request.strong_count() == 0 {
                    cx.remove_node(*node)?;
                    self.writers.swap_remove(i);
                } else {
                    i += 1;
                }
            }
            Ok::<_, MountError>(())
        });
        // A reentrant caller can tick again after releasing the graph borrow.
        if matches!(cleanup, Err(MountError::Closed | MountError::Stale)) {
            self.shared.take();
        }
        cleanup??;
        let shared = self
            .shared
            .as_ref()
            .ok_or_else(|| anyhow!("Redshank audio mount was retired"))?;
        self.graph.set_volume(shared.gain.load(Ordering::Relaxed));
        let pending =
            std::mem::take(&mut *shared.pending.lock().unwrap_or_else(|e| e.into_inner()));
        for request in pending {
            if let Some(writer) = request.upgrade() {
                let result = self.graph.sink(writer.rate, writer.channels);
                if let Ok(sink) = &result {
                    self.writers.push((request, sink.node));
                }
                *writer.reply.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canceled_writer_requests_leave_only_the_active_writer_on_the_mount() {
        let host = AudioHost::offline(Default::default(), 48_000, 0, 2).unwrap();
        let (mut driver, client) = PlaybackMount::new(&host).unwrap();
        let nodes = |driver: &PlaybackMount| {
            driver
                .graph
                .mount
                .with(|cx| cx.context().nodes().count())
                .unwrap()
        };
        let baseline = nodes(&driver);

        let mut canceled = None;
        assert!(client.sink(48_000, 1, &mut canceled).unwrap().is_none());
        drop(canceled);
        driver.tick().unwrap();
        assert_eq!(nodes(&driver), baseline);

        let mut episode = None;
        let mut preview = None;
        assert!(client.sink(48_000, 2, &mut episode).unwrap().is_none());
        assert!(client.sink(48_000, 1, &mut preview).unwrap().is_none());
        driver.tick().unwrap();
        assert_eq!(nodes(&driver), baseline + 2);
        let active = client.sink(48_000, 2, &mut episode).unwrap().unwrap();
        // Cancel an admitted preview before the worker collects its reply.
        drop(preview);
        driver.tick().unwrap();
        assert_eq!(nodes(&driver), baseline + 1);
        assert!(
            driver
                .graph
                .mount
                .with(|cx| cx.context().contains_node(active.node))
                .unwrap()
        );
        drop(episode);
        driver.tick().unwrap();
        assert_eq!(nodes(&driver), baseline);
    }
}
