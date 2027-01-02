use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use armillary::Wake;
use domain_store::{
    Attached, DomainUse, Fetches, Kept, OtherDevices, RecordDomain, RecordMere, Reload, Resident,
    Side, Watch, choices::Location,
};
use hocket_model::{MediaRef, SessionId};
use hocket_project::media::{InMemoryStore, MediaBuffer, MediaStore};
use hocket_project::project_store::{LoadedProject, decode_media_buffer, encode_media_buffer};
use music_records::projects::{self, Project, Recording, Title, VOCABULARY};
use music_records::recording::{media, media_name, put_media};
use music_records::{Conflict, DOMAIN, Merging, Records};
use serde_json::Value;

use graphshell_door::projection::AppBrokerClient;
use mere_overmap::wire::domain_media::MERE_MEDIA;
use ostiary::app_admission::AppId;
use ostiary::declaration::AppDeclaration;
use personae::PersonaId;

const LOOK_EVERY: Duration = Duration::from_secs(3);
pub(crate) const WORKSPACE: &str = "recordings";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub id: SessionId,
    pub title: Title,
    pub changed_at_ms: u64,
}

pub struct Fetched {
    pub open: Arc<dyn OpenProject>,
    pub title: Title,
    pub basis: Records,
    pub loaded: LoadedProject,
}

pub struct KeptProject {
    pub open: Arc<dyn OpenProject>,
    pub title: Title,
    pub basis: Records,
    pub behind: bool,
}

pub trait OpenProject: OtherDevices {
    fn location(&self) -> Option<Location> {
        None
    }
    fn id(&self) -> SessionId;
    fn fetch(&self) -> Result<(Records, Title, LoadedProject), String>;
    fn keep(
        &self,
        basis: &Records,
        project: &Project,
        media: &InMemoryStore,
    ) -> Result<(Records, bool), String>;
    fn arrived(&self) -> bool;
    fn late_audio(&self) -> Vec<MediaBuffer>;
}

pub trait Library: Send {
    fn standalone(&self) -> Option<&Attached> {
        None
    }
    fn list(&self) -> Result<Vec<Listed>, String>;
    fn open(&mut self, id: SessionId, title: &str) -> Result<Arc<dyn OpenProject>, String>;
    fn remove(&mut self, id: SessionId) -> Result<(), String>;
}

pub enum Connection {
    Standalone,
    Workspace {
        endpoint: String,
        attachment: Attached,
    },
    Selected {
        location: Location,
        previous: Option<Attached>,
    },
    Bound {
        endpoint: String,
        persona: PersonaId,
    },
}

fn recordings(app: &'static str, declaration: AppDeclaration) -> DomainUse<Recording> {
    DomainUse {
        app,
        declaration,
        domain: DOMAIN,
        title: "Recordings",
        vocabulary: VOCABULARY,
        rules: Recording,
    }
}

/// Run on the project worker. Only a standalone app may start its own resident.
pub fn library(
    wake: Wake,
    app: &'static str,
    declaration: AppDeclaration,
    connection: Connection,
) -> Result<Box<dyn Library>, String> {
    let used = recordings(app, declaration);
    let standalone = matches!(
        connection,
        Connection::Standalone | Connection::Selected { .. }
    );
    let (mere, endpoint) = match connection {
        Connection::Standalone | Connection::Selected { .. } => {
            let resident = Resident::configured();
            let mere = match connection {
                Connection::Selected {
                    location,
                    previous: Some(before),
                } => before.reopen_workspace(
                    &used,
                    resident.endpoint.clone(),
                    WORKSPACE,
                    location,
                )?,
                Connection::Selected {
                    location,
                    previous: None,
                } => Attached::join_workspace(&used, &resident, None, WORKSPACE, Some(location))?,
                _ => Attached::join_workspace(&used, &resident, None, WORKSPACE, None)?,
            };
            (mere, resident.endpoint)
        },
        Connection::Workspace {
            endpoint,
            attachment,
        } => (
            attachment.reopen_workspace(
                &used,
                endpoint.clone(),
                WORKSPACE,
                attachment.location()?,
            )?,
            endpoint,
        ),
        Connection::Bound { endpoint, persona } => (
            Attached::open(&used, endpoint.clone(), Some(persona), None)?,
            endpoint,
        ),
    };
    // Both device-only and synced stores can offer media independently of graphs.
    // Inspect the offered sessions before promising a library save. Never probe
    // with a write or silently turn on device sync.
    let location = mere.location()?;
    require_media(&endpoint, &used, location)?;
    let mut projects = Projects::new(mere.clone(), wake);
    projects.standalone = standalone.then_some(mere);
    projects.location = Some(location);
    Ok(Box::new(projects))
}

fn require_media(
    endpoint: &str,
    used: &DomainUse<Recording>,
    location: Location,
) -> Result<(), String> {
    let route = location.route(used.domain)?;
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(async {
            let mut door = AppBrokerClient::open_declared_route_at(
                endpoint,
                AppId::new(used.app),
                route,
                used.declaration.clone(),
            )
            .await
            .map_err(|e| e.to_string())?;
            let opened = door.open_session().await.map_err(|e| e.to_string())?;
            door.close().await.map_err(|e| e.to_string())?;
            check_media_offer(
                opened
                    .descriptor
                    .projections
                    .iter()
                    .map(|offer| offer.request.session.0.as_str()),
            )
        })
}

fn check_media_offer<'a>(offers: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
    if !offers.into_iter().any(|session| session == MERE_MEDIA) {
        return Err("Use .hock files here. This library cannot store audio.".into());
    }
    Ok(())
}

pub struct Projects<M> {
    mere: M,
    wake: Wake,
    standalone: Option<Attached>,
    location: Option<Location>,
}

impl<M: RecordDomain> Projects<M> {
    pub fn new(mere: M, wake: Wake) -> Self {
        Self {
            mere,
            wake,
            standalone: None,
            location: None,
        }
    }

    fn only(&self, id: SessionId, title: &str) -> M {
        let select = move |records: &Records| projects::id(records) == Some(id);
        self.mere.only(title, Arc::new(select))
    }
}

impl<M: RecordDomain + 'static> Library for Projects<M> {
    fn standalone(&self) -> Option<&Attached> {
        self.standalone.as_ref()
    }
    fn list(&self) -> Result<Vec<Listed>, String> {
        let mut listed = BTreeMap::<SessionId, Listed>::new();
        for line in self.mere.only("", Arc::new(|_| true)).lines()? {
            for head in &line.heads {
                let Some(Project { title, bundle }) = projects::project(head)? else {
                    continue;
                };
                let id = bundle.session.id;
                let edits = bundle.history.nodes.values();
                let changed_at_ms = edits.map(|edit| edit.timestamp_ms).max().unwrap_or(0);
                let held = listed.entry(id).or_insert_with(|| Listed {
                    id,
                    title: title.clone(),
                    changed_at_ms,
                });
                held.changed_at_ms = held.changed_at_ms.max(changed_at_ms);
                if held.title.named_at_ms < title.named_at_ms {
                    held.title = title;
                }
            }
        }
        let mut listed: Vec<_> = listed.into_values().collect();
        listed.sort_by_key(|project| (std::cmp::Reverse(project.changed_at_ms), project.id));
        Ok(listed)
    }

    fn open(&mut self, id: SessionId, title: &str) -> Result<Arc<dyn OpenProject>, String> {
        let open = Arc::new(Open {
            id,
            kept: Kept::open(self.only(id, title), Recording, None)?,
            wake: self.wake.clone(),
            arrived: AtomicBool::new(false),
            wanted: Mutex::default(),
            late: Mutex::default(),
            fetches: Mutex::default(),
        });
        let wake = self.wake.clone();
        let watch = Watch::start(open.clone(), wake, LOOK_EVERY)?;
        Ok(Arc::new(Watched {
            open,
            _watch: watch,
            location: self.location,
        }))
    }

    fn remove(&mut self, id: SessionId) -> Result<(), String> {
        self.only(id, "").discard()
    }
}

// Watch the retained project rather than the most recently listed library.
// The worker holds the inner connection, never its own stop handle.
struct Watched {
    open: Arc<dyn OpenProject>,
    _watch: Watch,
    location: Option<Location>,
}

impl OpenProject for Watched {
    fn location(&self) -> Option<Location> {
        self.location
    }
    fn id(&self) -> SessionId {
        self.open.id()
    }
    fn fetch(&self) -> Result<(Records, Title, LoadedProject), String> {
        self.open.fetch()
    }
    fn keep(
        &self,
        basis: &Records,
        project: &Project,
        store: &InMemoryStore,
    ) -> Result<(Records, bool), String> {
        self.open.keep(basis, project, store)
    }
    fn arrived(&self) -> bool {
        self.open.arrived()
    }
    fn late_audio(&self) -> Vec<MediaBuffer> {
        self.open.late_audio()
    }
}

impl OtherDevices for Watched {
    fn difference(&self) -> Option<String> {
        self.open.difference()
    }
    fn waiting(&self) -> Result<bool, String> {
        self.open.waiting()
    }
    fn admit(&self, reload: Reload<'_>) -> Result<(), String> {
        self.open.admit(reload)
    }
    fn choose(&self, side: Side, reload: Reload<'_>) -> Result<(), String> {
        self.open.choose(side, reload)
    }
}

struct Open<M: RecordMere> {
    id: SessionId,
    kept: Kept<M, Recording>,
    wake: Wake,
    arrived: AtomicBool,
    wanted: Mutex<BTreeSet<MediaRef>>,
    late: Mutex<Vec<MediaBuffer>>,
    fetches: Mutex<Fetches>,
}

impl<M: RecordMere> Open<M> {
    fn audio(&self, name: MediaRef, reference: &Value) -> Result<MediaBuffer, String> {
        let bytes = self.kept.mere().body(reference.clone())?;
        decode_media_buffer(name, &bytes).map_err(|error| error.to_string())
    }

    fn fetch_wanted(&self) -> Result<(), String> {
        let wanted = held(&self.wanted).clone();
        if wanted.is_empty() {
            return Ok(());
        }
        let records = self.kept.shown();
        let references = references(&records);
        let names: BTreeMap<String, MediaRef> = wanted
            .into_iter()
            .map(|media| (media_name(media), media))
            .collect();
        let missing = names.keys().filter_map(|name| {
            let reference = references.get(name.as_str())?;
            Some((name.clone(), (*reference).clone()))
        });
        let fetched = held(&self.fetches).fetch(self.kept.mere(), missing, |name, bytes| {
            let media = names[name];
            let buffer = decode_media_buffer(media, &bytes).map_err(|error| error.to_string())?;
            held(&self.late).push(buffer);
            held(&self.wanted).remove(&media);
            Ok(())
        })?;
        if fetched {
            (self.wake)();
        }
        Ok(())
    }
}

impl<M: RecordMere> OpenProject for Open<M> {
    fn id(&self) -> SessionId {
        self.id
    }

    fn fetch(&self) -> Result<(Records, Title, LoadedProject), String> {
        let records = self.kept.shown();
        let Project { title, bundle } =
            projects::project(&records)?.ok_or("that project is no longer kept")?;
        let references = references(&records);
        let mut store = InMemoryStore::new();
        let mut missing_media = BTreeSet::new();
        let used: BTreeSet<MediaRef> = bundle.session.phrases.values().map(|p| p.media).collect();
        for media in used {
            let reference = references.get(media_name(media).as_str());
            let here = reference.filter(|_| missing_media.is_empty());
            match here.and_then(|reference| self.audio(media, reference).ok()) {
                Some(buffer) => {
                    store.put(&buffer.samples, buffer.sample_rate);
                },
                None => {
                    missing_media.insert(media);
                },
            }
        }
        held(&self.late).clear();
        held(&self.wanted).clone_from(&missing_media);
        self.arrived.store(false, Ordering::Release);
        let loaded = LoadedProject {
            bundle,
            media: store,
            missing_media,
            unreadable_media: BTreeSet::new(),
        };
        Ok((records, title, loaded))
    }

    fn keep(
        &self,
        basis: &Records,
        project: &Project,
        store: &InMemoryStore,
    ) -> Result<(Records, bool), String> {
        let mut ours = basis.clone();
        projects::put_project(&mut ours, project)?;
        let kept = self.kept.shown();
        let known = references(&kept);
        let mut unheard = 0;
        for phrase in project.bundle.session.phrases.values() {
            let name = media_name(phrase.media);
            if media(&ours).any(|(held, _)| held == name) {
                continue;
            }
            let reference = match (known.get(name.as_str()), store.get(&phrase.media)) {
                (Some(reference), _) => (*reference).clone(),
                (None, Some(buffer)) => {
                    let encoded = encode_media_buffer(&buffer.samples, buffer.sample_rate);
                    let (_, bytes) = encoded.map_err(|error| error.to_string())?;
                    self.kept.mere().store(bytes)?
                },
                (None, None) => {
                    unheard += 1;
                    continue;
                },
            };
            put_media(&mut ours, &name, reference);
        }
        if unheard > 0 {
            return Err(format!("the audio of {unheard} layer(s) is missing"));
        }
        let merged = self.kept.save(|records| {
            let merged = Recording.merge(std::slice::from_ref(basis), &ours, records);
            *records = merged.map_err(told)?;
            Ok(records.clone())
        })?;
        let behind = merged != ours || self.kept.waiting().unwrap_or(false);
        self.arrived.store(behind, Ordering::Release);
        Ok((ours, behind))
    }

    fn arrived(&self) -> bool {
        self.arrived.load(Ordering::Acquire)
    }

    fn late_audio(&self) -> Vec<MediaBuffer> {
        std::mem::take(&mut *held(&self.late))
    }
}

impl<M: RecordMere> OtherDevices for Open<M> {
    fn difference(&self) -> Option<String> {
        self.kept.difference()
    }

    fn waiting(&self) -> Result<bool, String> {
        self.fetch_wanted()?;
        let waiting = !self.arrived() && self.kept.waiting()?;
        if waiting {
            self.arrived.store(true, Ordering::Release);
            (self.wake)();
        }
        Ok(false)
    }

    fn admit(&self, reload: Reload<'_>) -> Result<(), String> {
        self.kept.admit(reload)
    }

    fn choose(&self, side: Side, reload: Reload<'_>) -> Result<(), String> {
        self.kept.choose(side, reload)
    }
}

fn references(records: &Records) -> BTreeMap<&str, &Value> {
    media(records).collect()
}

fn told(conflict: Conflict) -> String {
    match conflict {
        Conflict::Records(_) => "another device changed this project in a way that does not fit \
                                 with your changes; save a file copy to keep both"
            .into(),
        Conflict::Together(reason) => reason,
    }
}

fn held<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|error| error.into_inner())
}

pub mod imports;
pub mod worker;

#[cfg(test)]
mod tests;
