// SPDX-License-Identifier: MPL-2.0
//! Ringdown's app link (GUI plan R6): the session's [`AppLink`] seam over
//! the HyVibe app protocol. Private, and reached only through
//! `ringdown-desktop`'s explicit `hyvibe-rpc` feature; default builds carry
//! none of it (G1).
//!
//! One worker thread owns a tokio runtime and the held
//! [`ringdown_ble::instrument::Session`]. Requests arrive over a channel and
//! are carried out one at a time, in order; events go back over another, and
//! the session drains them once per frame. Every request is answered once,
//! also when the worker thread dies: whatever it held ends as unknown.
//! A request whose outcome is unknown (no answer in time, a broken link) is
//! answered [`AppEvent::Timeout`] and is never retried. `ReadConfig` is not
//! reachable from any request.

mod convert;
mod worker;

pub use convert::{bank, catalog, effect, tone};
pub use worker::{Device, Opener, Worker};

use ringdown_ble::instrument::{self, InstrumentError};
use ringdown_model::EffectCatalog;
use ringdown_session::{AppEvent, AppLink, AppRequest};
use std::collections::BTreeSet;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Duration;

/// Finds a guitar over Bluetooth and holds it as an instrument session.
pub struct Ble {
    pub scan: Duration,
}
impl Default for Ble {
    fn default() -> Self {
        Self {
            scan: instrument::DEFAULT_SCAN,
        }
    }
}
impl Opener for Ble {
    type Device = instrument::Session;
    async fn open(&mut self) -> Result<instrument::Session, String> {
        instrument::Session::open(self.scan)
            .await
            .map_err(|error: InstrumentError| error.to_string())
    }
}
impl Device for instrument::Session {
    type Link = ringdown_ble::BtleplugLink;
    fn guitar(&mut self) -> Option<&mut ringdown_ble::Guitar> {
        self.connection().ok().map(instrument::Connection::guitar)
    }
    async fn release(self) -> Result<(), String> {
        instrument::Session::release(self)
            .await
            .map_err(|error| error.to_string())
    }
}

/// The session's handle on the worker.
pub struct AppLinkWorker {
    requests: Option<Sender<(u64, AppRequest)>>,
    events: Receiver<AppEvent>,
    /// Answers made here when the worker is gone, so no request waits forever.
    local: Vec<AppEvent>,
    /// Requests handed to the worker and not yet answered.
    open: BTreeSet<u64>,
    catalog: EffectCatalog,
}

impl AppLinkWorker {
    /// The Bluetooth app link. Nothing is opened until the session asks.
    ///
    /// # Panics
    /// When the operating system refuses a thread or a runtime.
    pub fn spawn() -> Self {
        Self::spawn_with(Ble::default())
    }

    /// A worker over any opener: a scripted link under test.
    ///
    /// # Panics
    /// When the operating system refuses a thread or a runtime.
    pub fn spawn_with<O: Opener + Send + 'static>(opener: O) -> Self {
        let (requests, inbox) = channel::<(u64, AppRequest)>();
        let (outbox, events) = channel();
        std::thread::Builder::new()
            .name("ringdown-app-link".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(1)
                    .enable_all()
                    .build()
                    .expect("a runtime for the app link");
                let mut worker = Worker::new(opener);
                let mut emit = |event| {
                    let _ = outbox.send(event);
                };
                while let Ok((id, request)) = inbox.recv() {
                    runtime.block_on(worker.handle(id, request, &mut emit));
                }
                // The session is gone: hand the guitar back.
                runtime.block_on(worker.shutdown());
            })
            .expect("an app-link thread");
        Self {
            requests: Some(requests),
            events,
            local: Vec::new(),
            open: BTreeSet::new(),
            catalog: convert::catalog(),
        }
    }
}

impl AppLinkWorker {
    /// The worker is gone (it panicked, or its channel closed): every request
    /// it held, running or queued, ends once as unknown, and the link is Lost.
    fn worker_stopped(&mut self) {
        // Answers the worker sent before it stopped still count.
        for event in self.events.try_iter() {
            if let Some(id) = event.answers() {
                self.open.remove(&id);
            }
            self.local.push(event);
        }
        if self.requests.take().is_none() && self.open.is_empty() {
            return;
        }
        for request_id in std::mem::take(&mut self.open) {
            self.local.push(AppEvent::Timeout {
                request_id,
                detail: "The app-link worker stopped; outcome unknown, not retried".into(),
            });
        }
        self.local.push(AppEvent::Phase {
            phase: ringdown_model::Phase::Lost,
            detail: "The app-link worker stopped".into(),
        });
    }
}

impl AppLink for AppLinkWorker {
    fn request(&mut self, id: u64, request: AppRequest) {
        if let Some(requests) = &self.requests
            && requests.send((id, request)).is_ok()
        {
            self.open.insert(id);
            return;
        }
        self.worker_stopped();
        self.local.push(AppEvent::Refused {
            request_id: id,
            reason: "The app-link worker stopped; nothing sent".into(),
        });
    }
    fn poll(&mut self) -> Vec<AppEvent> {
        let mut events = Vec::new();
        loop {
            match self.events.try_recv() {
                Ok(event) => {
                    if let Some(id) = event.answers() {
                        self.open.remove(&id);
                    }
                    events.push(event);
                },
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.worker_stopped();
                    break;
                },
            }
        }
        events.append(&mut self.local);
        events
    }
    fn effect_catalog(&self) -> EffectCatalog {
        self.catalog.clone()
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod uncertain_tests;
