use std::path::PathBuf;
use std::sync::Arc;

use armillary::{ActorHandle, Wake};
use domain_store::Side;
use hocket_model::SessionId;
use hocket_project::media::InMemoryStore;
use music_records::Records;
use music_records::projects::Project;

use super::{Fetched, KeptProject, Library, Listed, OpenProject, library};

pub enum SharedCommand {
    Open,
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
    Listed(Vec<Listed>),
    Fetched(Fetched),
    Kept(KeptProject),
    Refreshed(Fetched),
    Removed(SessionId, Vec<Listed>),
}

impl SharedCommand {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Open => "open your projects",
            Self::List => "list your projects",
            Self::Fetch(_) => "open",
            Self::Keep { .. } => "save",
            Self::Refresh { .. } => "show the other device's changes",
            Self::Remove(_) => "remove",
        }
    }
}

pub struct SharedWorker {
    library: Option<Box<dyn Library>>,
    wake: Wake,
}

impl SharedWorker {
    pub fn new(wake: Wake) -> Self {
        Self {
            library: None,
            wake,
        }
    }

    pub fn run(&mut self, command: SharedCommand) -> Result<SharedUpdate, String> {
        if matches!(command, SharedCommand::Open) && self.library.is_none() {
            self.library = Some(library(self.wake.clone())?);
        }
        let library = self
            .library
            .as_mut()
            .ok_or("your projects are not open yet")?;
        match command {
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

pub fn wanted() -> bool {
    let files = std::env::var_os("HOCKET_PROJECTS").is_some_and(|kind| kind == "files");
    !files && std::env::var_os("HOCKET_SCENARIO").is_none()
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
