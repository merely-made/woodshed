use crate::identity::{CUSTODY_APP, app_declaration};
use armillary::{ActorHandle, Wake};
pub use hocket_host::project_io::{ProjectCommand, ProjectReply, ProjectRequest, ProjectUpdate};
use hocket_host::shared::{Connection, library};
use std::sync::mpsc::Receiver;

pub fn spawn_project_worker(wake: Wake) -> (ActorHandle<ProjectRequest>, Receiver<ProjectReply>) {
    hocket_host::project_io::spawn_project_worker(
        wake,
        Box::new(|wake| library(wake, CUSTODY_APP, app_declaration(), Connection::Standalone)),
    )
}

pub fn wanted() -> bool {
    let files = std::env::var_os("HOCKET_PROJECTS").is_some_and(|kind| kind == "files");
    !files && std::env::var_os("HOCKET_SCENARIO").is_none()
}

#[cfg(test)]
mod tests;
