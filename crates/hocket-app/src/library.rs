use super::*;
use cambium::TextInput;

#[derive(Default)]
pub(super) struct Projects {
    pub places: Option<mere_places::Model>,
    pub place_request: Option<super::PlaceRequest>,
    pub saves_in: Option<String>,
    saving_elsewhere: bool,
    pub ready: bool,
    pub panel: bool,
    pub listed: Vec<Listed>,
    pub name: TextInput,
    pub removing: Option<SessionId>,
    pub loaded: Option<(Ticket, LibrarySource, Title)>,
    open: Option<(Ticket, LibrarySource)>,
    title: Title,
    changed: bool,
    difference: Option<String>,
}

impl Projects {
    pub fn is_open(&self, id: SessionId) -> bool {
        !self.saving_elsewhere && self.open.is_some_and(|(_, source)| source.id == id)
    }

    pub(super) fn renamed(&self) -> bool {
        self.ready && self.wanted_name() != self.title.name
    }

    pub(super) fn opened_from_file(&self) -> bool {
        self.ready && self.open.is_none()
    }

    pub(super) fn wanted_name(&self) -> String {
        let name = self.name.text().trim();
        let name = if name.is_empty() { "untitled" } else { name };
        name.into()
    }

    pub(super) fn stand_alone(&mut self, name: &str) {
        self.stand_on(
            None,
            Title {
                name: name.into(),
                named_at_ms: 0,
            },
        );
    }

    fn stand_on(&mut self, open: Option<(Ticket, LibrarySource)>, title: Title) {
        self.saving_elsewhere = false;
        self.saves_in = None;
        self.open = open;
        self.changed = false;
        self.difference = None;
        self.name = TextInput::new(title.name.clone());
        self.title = title;
    }
}

impl HocketApp {
    pub fn project_places(
        &mut self,
        model: &mere_places::Model,
        saves_in: Option<String>,
        elsewhere: bool,
    ) {
        self.shared.places = Some(model.clone());
        self.shared.saves_in = saves_in;
        self.shared.saving_elsewhere = elsewhere;
    }

    pub fn place_request(&mut self) -> Option<PlaceRequest> {
        self.shared.place_request.take()
    }

    pub fn choose_library(&mut self) -> bool {
        if !self.services.library
            || self.shared.places.is_none()
            || self.is_project_io_active()
            || self.preservation.is_some()
        {
            return false;
        }
        self.submit(Command::Library(LibraryCommand::Choose))
    }

    pub fn project_name(&self) -> &TextInput {
        &self.shared.name
    }
    pub fn project_name_mut(&mut self) -> &mut TextInput {
        &mut self.shared.name
    }

    /// Hosts may retain an open connection for each of the current and staged projects.
    pub fn open_source(&self) -> Option<(Ticket, LibrarySource)> {
        self.shared.open
    }
    pub fn staged_source(&self) -> Option<LibrarySource> {
        self.shared.loaded.as_ref().map(|(_, source, _)| *source)
    }

    pub fn open_library(&mut self) {
        if self.services.library && !self.shared.ready {
            self.submit(Command::Library(LibraryCommand::Open));
        }
    }

    pub fn projects(&self) -> &[Listed] {
        &self.shared.listed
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

    pub fn toggle_projects(&mut self) {
        if !self.shared.ready {
            return;
        }
        self.shared.panel = !self.shared.panel;
        self.shared.removing = None;
        if self.shared.panel {
            self.submit(Command::Library(LibraryCommand::List));
        }
    }

    pub fn open_kept_project(&mut self, id: SessionId) {
        if !self.shared.ready {
            return;
        }
        if self.preservation.is_some() || self.is_project_io_active() {
            return;
        }
        if self.capture_busy() {
            self.project_status = ProjectStatus::Error("stop recording before opening".into());
            return;
        }
        self.submit(Command::Library(LibraryCommand::Fetch(id)));
    }

    pub fn remove_kept_project(&mut self, id: SessionId) {
        if !self.shared.ready {
            return;
        }
        if self.shared.removing != Some(id) {
            self.shared.removing = Some(id);
            return;
        }
        self.submit(Command::Library(LibraryCommand::Remove(id)));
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
        if self.capture_busy() || self.is_project_io_active() {
            return;
        }
        let mut title = self.shared.title.clone();
        let name = self.shared.wanted_name();
        if title.name != name || title.named_at_ms == 0 {
            title = Title {
                name,
                named_at_ms: self.now_ms,
            };
        }
        let id = self.recorder.session.id;

        let source = self
            .shared
            .open
            .map(|(_, source)| source)
            .filter(|source| source.id == id);
        let admitted = self.submit(Command::Library(LibraryCommand::Keep {
            source,
            title,
            bundle: self.recorder.project_bundle(),
            media: self.recorder.store.clone(),
        }));
        self.continue_after_save = admitted && self.preservation.is_some();
    }

    pub(super) fn project_kept(
        &mut self,
        ticket: Ticket,
        source: LibrarySource,
        title: Title,
        behind: bool,
        revision: ProjectRevision,
    ) {
        let typed = self.shared.name.clone();
        let renamed = self.shared.wanted_name() != title.name;
        self.shared.stand_on(Some((ticket, source)), title);
        self.shared.changed = behind;
        if renamed {
            self.shared.name = typed;
        }
        self.saved_revision = revision;
        self.project_status = ProjectStatus::Saved;
        if std::mem::take(&mut self.continue_after_save) {
            self.retry_preservation();
        } else if self.shared.panel {
            self.submit(Command::Library(LibraryCommand::List));
        }
    }

    pub(super) fn stand_on_loaded(&mut self, path: PathBuf) {
        match self.shared.loaded.take() {
            Some((ticket, source, title)) => {
                self.project_path = None;
                self.shared.panel = false;
                self.shared.stand_on(Some((ticket, source)), title);
            },
            None => {
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                self.shared.stand_alone(&name);
                self.project_path = Some(path);
            },
        }
    }

    pub fn other_device_changed(&self) -> bool {
        self.shared.changed
    }
    pub fn other_device_differs(&self) -> Option<&str> {
        self.shared.difference.as_deref()
    }

    pub fn show_other_device(&mut self, side: Option<Side>) {
        let Some((_, source)) = self.shared.open else {
            return;
        };
        if self.capture_busy() || self.is_project_io_active() || self.preservation.is_some() {
            return;
        }
        if self.is_dirty() {
            self.project_status = ProjectStatus::Error(
                "Save first to keep your changes and the other device's.".into(),
            );
            return;
        }
        self.submit(Command::Library(LibraryCommand::Refresh { source, side }));
    }

    pub(super) fn apply_notice(
        &mut self,
        ticket: Ticket,
        source: LibrarySource,
        notice: Notice,
    ) -> bool {
        if self.shared.open != Some((ticket, source)) || source.id != self.recorder.session.id {
            return false;
        }
        match notice {
            Notice::Changed => self.shared.changed = true,
            Notice::Conflict(reason) => self.shared.difference = Some(reason),
            Notice::Audio(buffers) => {
                let clean = self.saved_revision.matches(&self.recorder);
                let mut added = false;
                for buffer in buffers {
                    let media =
                        hocket_project::media::hash_buffer(&buffer.samples, buffer.sample_rate);
                    if self.recorder.missing_media.remove(&media) {
                        self.recorder.store.put(&buffer.samples, buffer.sample_rate);
                        added = true;
                    }
                }
                if added {
                    if clean {
                        self.saved_revision = ProjectRevision::current(&self.recorder);
                    }
                    self.recorder.reconcile_all_playback();
                }
            },
        }
        true
    }
}
