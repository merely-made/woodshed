use std::sync::Mutex;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use kernel::graph::Graph;
use mere_resident::domain_client::{ATTEMPTS, DomainClient, MOVED, ensure_domain};
use mere_resident::embedded_reservoir::{ApplicationReservoirOptions, ReservoirAttachment};
use music_records::{DOMAIN, Records, read, write};
use ostiary::app_admission::AppId;
use personae::{PersonaId, ProfileId};

use super::practice::{Change, PracticeMere};
use super::{CUSTODY_APP, app_declaration};
use graphshell_door::projection::AppBrokerClient;

const TITLE: &str = "Practice";
const SESSION: Duration = Duration::from_secs(24 * 60 * 60);

type Reply<T> = Sender<Result<T, String>>;

enum Ask {
    Heads(Reply<Vec<Records>>),
    Update(Change, Reply<()>),
}

pub struct Resident {
    pub endpoint: String,
    pub shared_root: std::path::PathBuf,
    pub vault_dir: std::path::PathBuf,
}

impl Resident {
    pub fn configured() -> Self {
        Self {
            endpoint: ostiary::app_admission::configured_app_endpoint(),
            shared_root: catchment::shared_root::shared_root(),
            vault_dir: personae::default_vault_dir(),
        }
    }
}

pub struct Embedded(Worker<()>);

impl Embedded {
    pub fn start(resident: &Resident, profile: Option<&ProfileId>) -> Result<Self, String> {
        let options = ApplicationReservoirOptions {
            endpoint: resident.endpoint.clone(),
            application: AppId::new(CUSTODY_APP),
            declaration: app_declaration(),
            domain: catchment::DomainId::new(DOMAIN).map_err(err)?,
            shared_root: resident.shared_root.clone(),
            vault_dir: resident.vault_dir.clone(),
            profile: profile.cloned(),
            persona: None,
            session_duration: SESSION,
        };
        Self::hold(async move || {
            let mut prompt = dramatis_resident::startup_vault::NativeOrTerminal {
                native: mere_resident::identity_ui::SystemNativeIdentityUi::default(),
            };
            ReservoirAttachment::open_application(options, &mut prompt, |routes| async {
                routes.with_resident_defaults().map_err(err)
            })
            .await
            .map_err(err)
        })
    }

    fn hold(
        open: impl AsyncFnOnce() -> Result<ReservoirAttachment, String> + Send + 'static,
    ) -> Result<Self, String> {
        Worker::start("woodshed-resident", move |runtime, opened, stop| {
            let attachment = match runtime.block_on(open()) {
                Ok(attachment) => attachment,
                Err(error) => return drop(opened.send(Err(error))),
            };
            let _ = opened.send(Ok(()));
            let _ = stop.recv();
            if let Err(error) = runtime.block_on(attachment.close()) {
                eprintln!("[woodshed] the practice store closed with an error: {error}");
            }
        })
        .map(Self)
    }
}

pub struct MusicMere {
    worker: Worker<Ask>,
    _embedded: Option<Embedded>,
}

impl MusicMere {
    pub fn open(
        endpoint: String,
        persona: PersonaId,
        embedded: Option<Embedded>,
    ) -> Result<Self, String> {
        let worker = Worker::start("woodshed-practice", move |runtime, opened, asks| {
            let mut client = match runtime.block_on(connect(&endpoint, persona)) {
                Ok(client) => {
                    let _ = opened.send(Ok(()));
                    Some(client)
                },
                Err(error) => return drop(opened.send(Err(error))),
            };
            while let Ok(ask) = asks.recv() {
                runtime.block_on(async {
                    if client.is_none() {
                        client = connect(&endpoint, persona).await.ok();
                    }
                    match ask {
                        Ask::Heads(reply) => {
                            let _ = reply.send(heads(&mut client).await);
                        },
                        Ask::Update(change, reply) => {
                            let _ = reply.send(update(&mut client, &change).await);
                        },
                    }
                });
            }
            if let Some(client) = client {
                let _ = runtime.block_on(client.close());
            }
        })?;
        Ok(Self {
            worker,
            _embedded: embedded,
        })
    }

    fn ask<T>(&self, ask: impl FnOnce(Reply<T>) -> Ask) -> Result<T, String> {
        let (reply, answer) = channel();
        self.worker.send(ask(reply))?;
        answer.recv().map_err(|_| closed())?
    }
}

impl PracticeMere for MusicMere {
    fn heads(&self) -> Result<Vec<Records>, String> {
        self.ask(Ask::Heads)
    }

    fn update(&self, change: Change) -> Result<(), String> {
        self.ask(|reply| Ask::Update(change, reply))
    }
}

type Client = DomainClient<AppBrokerClient>;

async fn connect(endpoint: &str, persona: PersonaId) -> Result<Client, String> {
    let (app, declaration) = (AppId::new(CUSTODY_APP), app_declaration());
    let found = ensure_domain(endpoint, &app, &declaration, DOMAIN).await?;
    if found != persona.as_uuid().to_string() {
        return Err("the running resident keeps another persona's practice".into());
    }
    DomainClient::open(endpoint, app, declaration, DOMAIN).await
}

async fn heads(client: &mut Option<Client>) -> Result<Vec<Records>, String> {
    let held = client.as_mut().ok_or_else(closed)?;
    match held.heads().await {
        Ok(graphs) => graphs.values().map(read).collect(),
        Err(error) => {
            *client = None;
            Err(error)
        },
    }
}

async fn update(client: &mut Option<Client>, change: &Change) -> Result<(), String> {
    for _ in 0..ATTEMPTS {
        let wanted = change(&heads(client).await?)?;
        let held = client.as_mut().ok_or_else(closed)?;
        let put = |graph: &mut Graph| write(graph, &wanted);
        let saved = if held.concurrent() {
            held.resolve(put).await
        } else {
            held.edit(TITLE, put).await
        };
        match saved {
            Err(reason) if reason == MOVED => {},
            Err(reason) => {
                *client = None;
                return Err(reason);
            },
            Ok(()) => return Ok(()),
        }
    }
    Err(MOVED.into())
}

struct Worker<T> {
    asks: Option<Mutex<Sender<T>>>,
    thread: Option<JoinHandle<()>>,
}

impl<T: Send + 'static> Worker<T> {
    fn start(
        name: &str,
        body: impl FnOnce(&tokio::runtime::Runtime, Reply<()>, Receiver<T>) + Send + 'static,
    ) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(err)?;
        let (asks, received) = channel();
        let (opened, ready) = channel();
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || body(&runtime, opened, received))
            .map_err(err)?;
        ready.recv().map_err(|_| closed())??;
        Ok(Self {
            asks: Some(Mutex::new(asks)),
            thread: Some(thread),
        })
    }

    fn send(&self, ask: T) -> Result<(), String> {
        let asks = self.asks.as_ref().ok_or_else(closed)?;
        let asks = asks.lock().unwrap_or_else(|error| error.into_inner());
        asks.send(ask).map_err(|_| closed())
    }
}

impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        self.asks = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn closed() -> String {
    "the practice store is closed".into()
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests;
