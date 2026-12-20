mod convert;
mod worker;

pub use convert::{bank, catalog, effect, tone};
pub use worker::{Device, Opener, Worker};

use ringdown_ble::instrument::{self, InstrumentError};
use ringdown_model::EffectCatalog;
use ringdown_session::{AppEvent, AppLink, AppRequest};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const RELEASE_WAIT: Duration = Duration::from_secs(2);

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

pub struct AppLinkWorker {
    requests: Option<Sender<(u64, AppRequest)>>,
    events: Receiver<AppEvent>,
    local: Vec<AppEvent>,
    open: BTreeSet<u64>,
    catalog: EffectCatalog,
    quit: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl AppLinkWorker {
    pub fn spawn() -> Self {
        Self::spawn_with(Ble::default())
    }

    pub fn spawn_with<O: Opener + Send + 'static>(opener: O) -> Self {
        let (requests, inbox) = channel::<(u64, AppRequest)>();
        let (outbox, events) = channel();
        let quit = Arc::new(AtomicBool::new(false));
        let quitting = Arc::clone(&quit);
        let thread = std::thread::Builder::new()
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
                    if quitting.load(Ordering::Acquire) {
                        break;
                    }
                    runtime.block_on(worker.handle(id, request, &mut emit));
                }
                runtime.block_on(worker.shutdown());
            })
            .expect("an app-link thread");
        Self {
            requests: Some(requests),
            events,
            local: Vec::new(),
            open: BTreeSet::new(),
            catalog: convert::catalog(),
            quit,
            thread: Some(thread),
        }
    }
}

impl AppLinkWorker {
    fn worker_stopped(&mut self) {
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

impl Drop for AppLinkWorker {
    fn drop(&mut self) {
        self.quit.store(true, Ordering::Release);
        self.requests = None;
        let Some(thread) = self.thread.take() else {
            return;
        };
        let deadline = Instant::now() + RELEASE_WAIT;
        while !thread.is_finished() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        if thread.is_finished() {
            let _ = thread.join();
        }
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
mod quit_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod uncertain_tests;
