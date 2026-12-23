use std::path::PathBuf;
use std::sync::Arc;

use cambium::TextInput;
use domain_store::Side;
use hocket_model::SessionId;
use hocket_project::media::MediaStore;
use music_records::Records;
use music_records::projects::{Project, Title};

use super::{AppState, Preservation, ProjectCommand, ProjectRevision, ProjectStatus};
use crate::shared::worker::{SharedCommand, SharedUpdate, chosen_copy_name};
use crate::shared::{Fetched, KeptProject, Listed, OpenProject};

#[derive(Default)]
pub struct SharedProjects {
    pub ready: bool,
    pub panel: bool,
    pub listed: Vec<Listed>,
    pub name: TextInput,
    pub removing: Option<SessionId>,
    pub(super) loaded: Option<Source>,
    open: Option<Arc<dyn OpenProject>>,
    basis: Records,
    title: Title,
}

pub(super) struct Source {
    open: Arc<dyn OpenProject>,
    basis: Records,
    title: Title,
}

impl SharedProjects {
    pub fn is_open(&self, id: SessionId) -> bool {
        self.open.as_ref().is_some_and(|open| open.id() == id)
    }

    pub(super) fn renamed(&self) -> bool {
        self.ready && self.wanted_name() != self.title.name
    }

    pub(super) fn from_file(&self) -> bool {
        self.ready && self.open.is_none()
    }

    pub(super) fn wanted_name(&self) -> String {
        let name = self.name.text().trim();
        let name = if name.is_empty() { "untitled" } else { name };
        name.into()
    }

    pub(super) fn stand_alone(&mut self, name: &str) {
        self.stand_on(None, Title::default());
        self.title.name = name.into();
        self.name = TextInput::new(name);
    }

    pub(super) fn stand_on(&mut self, from: Option<(Arc<dyn OpenProject>, Records)>, title: Title) {
        let (open, basis) = from.map_or((None, Records::default()), |(o, b)| (Some(o), b));
        (self.open, self.basis) = (open, basis);
        self.name = TextInput::new(title.name.clone());
        self.title = title;
    }
}

impl AppState {
    pub fn open_shared_projects(&mut self) {
        self.submit_project(ProjectCommand::Shared(SharedCommand::Open));
    }

    pub(super) fn library_opened(&mut self, listed: Vec<Listed>) {
        if !self.shared.ready {
            let name = self.project_label();
            self.shared.stand_alone(&name);
            self.shared.ready = true;
        }
        self.shared.removing = None;
        self.shared.listed = listed;
        if matches!(self.project_status, ProjectStatus::Loading) {
            self.project_status = ProjectStatus::Idle;
        }
    }

    pub(super) fn apply_shared_update(
        &mut self,
        update: SharedUpdate,
        saved: Option<ProjectRevision>,
    ) {
        match (update, saved) {
            (SharedUpdate::Listed(listed), _) => self.library_opened(listed),
            (SharedUpdate::Removed(id, listed), _) => self.project_removed(id, listed),
            (SharedUpdate::Fetched(fetched), _) => self.project_fetched(fetched),
            (SharedUpdate::Refreshed(fetched), _) => self.project_refreshed(fetched),
            (SharedUpdate::Kept(kept), Some(revision)) => self.project_kept(kept, revision),
            (SharedUpdate::Kept(_), None) => {},
        }
    }

    pub(super) fn shared_status(&mut self, command: &SharedCommand) -> ProjectStatus {
        match command {
            SharedCommand::Keep { .. } => ProjectStatus::Saving,
            SharedCommand::List => std::mem::replace(&mut self.project_status, ProjectStatus::Idle),
            _ => ProjectStatus::Loading,
        }
    }

    pub fn choose_project_copy(&mut self) {
        if self.is_project_io_active() || self.is_recording() {
            return;
        }
        let path = rfd::FileDialog::new()
            .add_filter("Hocket project", &["hock"])
            .set_file_name(chosen_copy_name(&self.project_label()).to_string_lossy())
            .save_file();
        self.save_project_at(path.map(|path| super::ensure_extension(path, "hock")));
    }

    pub fn toggle_projects(&mut self) {
        self.shared.panel = !self.shared.panel;
        self.shared.removing = None;
        if self.shared.panel {
            self.submit_project(ProjectCommand::Shared(SharedCommand::List));
        }
    }

    pub fn open_kept_project(&mut self, id: SessionId) {
        if self.preservation.is_some() || self.is_project_io_active() {
            return;
        }
        if self.is_recording() {
            self.project_status = ProjectStatus::Error("stop recording before opening".into());
            return;
        }
        self.submit_project(ProjectCommand::Shared(SharedCommand::Fetch(id)));
    }

    pub fn remove_kept_project(&mut self, id: SessionId) {
        if self.shared.removing != Some(id) {
            self.shared.removing = Some(id);
            return;
        }
        self.submit_project(ProjectCommand::Shared(SharedCommand::Remove(id)));
    }

    pub(super) fn project_removed(&mut self, id: SessionId, listed: Vec<Listed>) {
        self.library_opened(listed);
        if self.shared.is_open(id) {
            let name = self.shared.title.name.clone();
            self.shared.stand_alone(&name);
        }
        self.project_status = ProjectStatus::Idle;
    }

    pub(super) fn keep_project(&mut self) {
        self.continue_after_save = false;
        if self.is_recording() || self.is_project_io_active() {
            return;
        }
        let mut title = self.shared.title.clone();
        let name = self.shared.wanted_name();
        if title.name != name || title.named_at_ms == 0 {
            title = Title {
                name,
                named_at_ms: Self::now_ms(),
            };
        }
        let id = self.recorder.session.id;
        let open = self.shared.open.clone().filter(|open| open.id() == id);
        let basis = match open {
            Some(_) => self.shared.basis.clone(),
            None => Records::default(),
        };
        let admitted = self.submit_project(ProjectCommand::Shared(SharedCommand::Keep {
            open,
            basis,
            project: Project {
                title,
                bundle: self.recorder.project_bundle(),
            },
            media: self.recorder.store.clone(),
        }));
        self.continue_after_save = admitted && self.preservation.is_some();
    }

    pub(super) fn project_kept(&mut self, kept: KeptProject, revision: ProjectRevision) {
        let typed = self.shared.name.clone();
        let renamed = self.shared.wanted_name() != kept.title.name;
        self.shared
            .stand_on(Some((kept.open, kept.basis)), kept.title);
        if renamed {
            self.shared.name = typed;
        }
        self.saved_revision = revision;
        self.project_status = ProjectStatus::Saved;
        if std::mem::take(&mut self.continue_after_save) {
            self.retry_preservation();
        } else if self.shared.panel {
            self.submit_project(ProjectCommand::Shared(SharedCommand::List));
        }
    }

    pub(super) fn project_fetched(&mut self, fetched: Fetched) {
        self.shared.loaded = Some(Source {
            open: fetched.open,
            basis: fetched.basis,
            title: fetched.title,
        });
        self.loaded_project = Some((PathBuf::new(), fetched.loaded));
        if self.preservation.is_none() {
            self.preservation = Some(Preservation::Open);
            self.retry_preservation();
        }
    }

    pub(super) fn stand_on_loaded(&mut self, path: PathBuf) {
        match self.shared.loaded.take() {
            Some(source) => {
                self.project_path = None;
                self.shared.panel = false;
                self.shared
                    .stand_on(Some((source.open, source.basis)), source.title);
            },
            None => {
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                self.shared.stand_alone(&name);
                self.project_path = Some(path);
            },
        }
    }

    pub fn other_device_changed(&self) -> bool {
        let open = self.shared.open.as_ref();
        open.is_some_and(|open| open.arrived())
    }

    pub fn other_device_differs(&self) -> Option<String> {
        self.shared.open.as_ref()?.difference()
    }

    pub fn show_other_device(&mut self, side: Option<Side>) {
        let Some(open) = self.shared.open.clone() else {
            return;
        };
        if self.is_recording() || self.is_project_io_active() || self.preservation.is_some() {
            return;
        }
        if self.is_dirty() {
            self.project_status = ProjectStatus::Error(
                "save first; your changes and the other device's are then both kept".into(),
            );
            return;
        }
        self.submit_project(ProjectCommand::Shared(SharedCommand::Refresh {
            open,
            side,
        }));
    }

    pub(super) fn project_refreshed(&mut self, fetched: Fetched) {
        if self.is_dirty() || self.is_recording() {
            self.project_status =
                ProjectStatus::Error("save, then show the other device's changes".into());
            return;
        }
        self.project_fetched(fetched);
    }

    pub(super) fn take_late_audio(&mut self) {
        if self.recorder.missing_media.is_empty() {
            return;
        }
        let Some(open) = &self.shared.open else {
            return;
        };
        let late = open.late_audio();
        if late.is_empty() {
            return;
        }
        let clean = self.saved_revision.matches(&self.recorder);
        for buffer in late {
            let media = self.recorder.store.put(&buffer.samples, buffer.sample_rate);
            self.recorder.missing_media.remove(&media);
        }
        if clean {
            self.saved_revision = ProjectRevision::current(&self.recorder);
        }
        self.reconcile_all_playback();
    }
}
