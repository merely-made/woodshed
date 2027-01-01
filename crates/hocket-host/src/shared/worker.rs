use std::path::PathBuf;
use std::sync::Arc;

use armillary::{ActorHandle, Wake};
use domain_store::Side;
use domain_store::choices::Location;
use hocket_model::SessionId;
use hocket_project::media::InMemoryStore;
use music_records::Records;
use music_records::projects::Project;
use ostiary::declaration::AppDeclaration;

use super::{Fetched, KeptProject, Library, Listed, OpenProject};

pub enum SharedCommand {
    Open,
    Select {
        location: Location,
        app: &'static str,
        declaration: Box<AppDeclaration>,
    },
    List,
    Fetch(SessionId),
    Keep {
        open: Option<Arc<dyn OpenProject>>,
        basis: Records,
        project: Project,
        media: InMemoryStore,
    },
    Refresh {
        open: Arc<dyn OpenProject>,
        side: Option<Side>,
    },
    Remove(SessionId),
}

pub enum SharedUpdate {
    Opened(Location, Vec<Listed>),
    Listed(Vec<Listed>),
    Fetched(Fetched),
    Kept(KeptProject),
    Refreshed(Fetched),
    Removed(SessionId, Vec<Listed>),
}

impl SharedCommand {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Open | Self::Select { .. } => "open your projects",
            Self::List => "list your projects",
            Self::Fetch(_) => "open",
            Self::Keep { .. } => "save",
            Self::Refresh { .. } => "show the other device's changes",
            Self::Remove(_) => "remove",
        }
    }
}

pub type OpenLibrary = Box<dyn Fn(Wake) -> Result<Box<dyn Library>, String> + Send>;
pub struct SharedWorker {
    open: OpenLibrary,
    library: Option<Box<dyn Library>>,
    wake: Wake,
}

impl SharedWorker {
    pub fn new(wake: Wake, open: OpenLibrary) -> Self {
        Self {
            open,
            library: None,
            wake,
        }
    }

    fn install(&mut self, next: Box<dyn Library>) -> Result<SharedUpdate, String> {
        let rows = next.list()?;
        let update = if let Some(store) = next.standalone() {
            let location = store.location()?;
            store.remember_workspace(super::WORKSPACE)?;
            SharedUpdate::Opened(location, rows)
        } else {
            SharedUpdate::Listed(rows)
        };
        self.library = Some(next);
        Ok(update)
    }

    pub fn run(&mut self, command: SharedCommand) -> Result<SharedUpdate, String> {
        if matches!(command, SharedCommand::Open) && self.library.is_none() {
            return self.install((self.open)(self.wake.clone())?);
        }
        if let SharedCommand::Select {
            location,
            app,
            declaration,
        } = command
        {
            let previous = self
                .library
                .as_ref()
                .and_then(|lib| lib.standalone())
                .cloned();
            if previous.is_none() && self.library.is_some() {
                return Err("Change the recording library in the host workspace".into());
            }
            let next = super::library(
                self.wake.clone(),
                app,
                *declaration,
                super::Connection::Selected { location, previous },
            )?;
            return self.install(next);
        }
        let library = self
            .library
            .as_mut()
            .ok_or("your projects are not open yet")?;
        match command {
            SharedCommand::Select { .. } => unreachable!(),
            SharedCommand::Open | SharedCommand::List => library.list().map(SharedUpdate::Listed),
            SharedCommand::Fetch(id) => {
                fetched(library.open(id, "Recordings")?).map(SharedUpdate::Fetched)
            },
            SharedCommand::Keep {
                open,
                basis,
                project,
                media,
            } => {
                let (id, title) = (project.bundle.session.id, project.title.clone());
                let open = match open {
                    Some(open) => open,
                    None => library.open(id, &title.name)?,
                };
                let (basis, behind) = open.keep(&basis, &project, &media)?;
                Ok(SharedUpdate::Kept(KeptProject {
                    open,
                    title,
                    basis,
                    behind,
                }))
            },
            SharedCommand::Refresh { open, side } => {
                match side {
                    Some(side) => open.choose(side, &mut || Ok(()))?,
                    None => open.admit(&mut || Ok(()))?,
                }
                fetched(open).map(SharedUpdate::Refreshed)
            },
            SharedCommand::Remove(id) => {
                library.remove(id)?;
                Ok(SharedUpdate::Removed(id, library.list()?))
            },
        }
    }
}

fn fetched(open: Arc<dyn OpenProject>) -> Result<Fetched, String> {
    let (basis, title, loaded) = open.fetch()?;
    Ok(Fetched {
        open,
        title,
        basis,
        loaded,
    })
}

pub fn chosen_copy_name(label: &str) -> PathBuf {
    let kept = |c: char| {
        if r#"<>:"/\|?*"#.contains(c) || c.is_control() {
            '-'
        } else {
            c
        }
    };
    let name: String = label.chars().map(kept).collect();
    PathBuf::from(format!("{name}.hock"))
}

pub struct JoinedWorker<C>(Option<ActorHandle<C>>);

impl<C> JoinedWorker<C> {
    pub fn new(worker: ActorHandle<C>) -> Self {
        Self(Some(worker))
    }

    pub fn command(&self, command: C) -> bool {
        self.0
            .as_ref()
            .is_some_and(|worker| worker.command(command))
    }
}

impl<C> Drop for JoinedWorker<C> {
    fn drop(&mut self) {
        if let Some(Err(error)) = self.0.take().map(ActorHandle::join) {
            eprintln!("Hocket's project worker stopped with an error: {error}");
        }
    }
}
