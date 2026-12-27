//! Resolve portable commands against the active native library and file picker.
use crate::{
    connections::Connections,
    dialogs::Dialog,
    project_io::{ProjectCommand as Job, ProjectUpdate},
};
use hocket_app::{Command, PackSource, Update};
use std::path::PathBuf;

impl Connections {
    pub fn job(
        &self,
        command: Command,
        label: String,
        choose: &mut dyn FnMut(Dialog) -> Option<PathBuf>,
    ) -> Result<Option<Job>, String> {
        macro_rules! choose {
            ($dialog:expr) => {
                match choose($dialog) {
                    Some(path) => path,
                    None => return Ok(None),
                }
            };
        }
        Ok(Some(match command {
            Command::Open => Job::Open {
                path: choose!(Dialog::Open),
            },
            Command::Save {
                path,
                bundle,
                media,
                allowed_missing,
                saved_head,
            } => Job::Save {
                path: match path {
                    Some(path) => path,
                    None => choose!(Dialog::Save(label)),
                },
                bundle,
                media,
                allowed_missing,
                saved_head,
            },
            Command::ExportMix {
                name,
                session,
                media,
                solo,
                length,
            } => Job::ExportMix {
                path: choose!(Dialog::Mix(name)),
                session,
                media,
                solo,
                length,
            },
            Command::Library(cmd) => Job::Shared(self.command(cmd)?),
            Command::LoadPack { source, .. } => Job::LoadPack {
                path: match source {
                    PackSource::Bundled => "bundled".into(),
                    PackSource::ChooseFolder => choose!(Dialog::Kit),
                },
            },
            Command::ExportMidi { selection } => Job::ExportMidi {
                path: choose!(Dialog::Midi),
                selection,
            },
            Command::RenderPack {
                selection,
                bpm,
                bars,
                ..
            } => Job::RenderPack {
                selection,
                bpm,
                bars,
            },
            _ => return Err("This host does not offer that service".into()),
        }))
    }

    /// Call only after checking that the app still expects this ticket.
    pub fn update(&mut self, update: ProjectUpdate) -> Update {
        match update {
            ProjectUpdate::Opened { path, loaded } => Update::Opened { path, loaded },
            ProjectUpdate::Saved {
                path,
                incomplete,
                saved_head,
            } => Update::Saved {
                path,
                incomplete,
                saved_head,
            },
            ProjectUpdate::Exported { path } => Update::Exported { path },
            ProjectUpdate::PackLoaded(selection) => Update::PackLoaded(selection),
            ProjectUpdate::PackRendered(samples) => Update::PackRendered(samples),
            ProjectUpdate::Shared(result) => Update::Library(self.reply(result)),
            ProjectUpdate::Failed { action, message } => {
                Update::Failed(format!("{action}: {message}"))
            },
            _ => Update::Failed("Unexpected hand-off response".into()),
        }
    }
}
