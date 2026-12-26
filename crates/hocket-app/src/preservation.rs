use super::*;

impl HocketApp {
    pub fn is_dirty(&self) -> bool {
        !self.saved_revision.matches(&self.recorder) || self.shared.renamed()
    }

    pub fn preservation_pending(&self) -> bool {
        self.preservation.is_some()
    }

    pub fn has_loaded_project(&self) -> bool {
        self.loaded_project.is_some()
    }

    pub fn preservation_message(&self) -> String {
        let action = match self.preservation {
            Some(Preservation::Close) => "closing Hocket",
            Some(Preservation::Open) => "opening the loaded project",
            Some(Preservation::Accept) => "accepting the hand-off",
            None => return String::new(),
        };
        let message = if self.capture_busy() {
            format!("Stop capture before {action}, then Retry. Your live capture is retained.")
        } else if self.is_project_io_active() {
            format!("Wait for project I/O before {action}, then Retry.")
        } else if self.is_dirty() && !self.can_save() {
            format!("Discard unsaved changes before {action}, or cancel.")
        } else if self.is_dirty() {
            format!("Save your project before {action}, discard its unsaved changes, or cancel.")
        } else {
            format!("Retry to continue {action}, or cancel.")
        };
        if let ProjectStatus::Error(error) = &self.project_status {
            format!("{message} Last operation failed: {error}")
        } else {
            message
        }
    }

    /// Ask once per close attempt. When blocked, leave the app mounted for
    /// the prompt and check [Self::may_close] again after user actions or replies.
    pub fn request_close(&mut self) -> bool {
        if self.may_close() {
            return true;
        }
        self.close_approval = None;
        if self.preservation.is_none() {
            self.preservation = Some(Preservation::Close);
        }
        if matches!(self.preservation, Some(Preservation::Close)) {
            self.retry_preservation();
        }
        self.close_approval.is_some()
    }

    /// Recheck the approved revision even if the host delayed closing.
    pub fn may_close(&self) -> bool {
        self.preservation.is_none()
            && !self.capture_busy()
            && !self.is_project_io_active()
            && self
                .close_approval
                .as_ref()
                .is_some_and(|(revision, name)| {
                    revision.matches(&self.recorder) && *name == self.project_label()
                })
    }

    /// An independent host prompt can defer an already approved close.
    pub fn defer_close(&mut self) {
        if self.close_approval.take().is_some() {
            self.preservation = Some(Preservation::Close);
        }
    }

    pub fn cancel_preservation(&mut self) {
        self.preservation = None;
        self.continue_after_save = false;
        self.close_approval = None;
    }

    pub fn retry_loaded_project(&mut self) {
        if self.loaded_project.is_some() && self.preservation.is_none() {
            self.preservation = Some(Preservation::Open);
            self.retry_preservation();
        }
    }

    pub fn discard_loaded_project(&mut self) {
        if self.preservation.is_none() {
            self.loaded_project = None;
            self.shared.loaded = None;
        }
    }

    pub fn retry_preservation(&mut self) {
        self.resolve_preservation(false);
    }

    pub fn discard_for_preservation(&mut self) {
        self.resolve_preservation(true);
    }

    fn resolve_preservation(&mut self, discard: bool) {
        if self.capture_busy() || self.is_project_io_active() || (!discard && self.is_dirty()) {
            return;
        }
        let Some(intent) = self.preservation.take() else {
            return;
        };
        self.continue_after_save = false;
        match intent {
            Preservation::Close => {
                self.close_approval = Some((
                    ProjectRevision::current(&self.recorder),
                    self.project_label(),
                ));
            },
            Preservation::Accept => self.adopt_incoming(),
            Preservation::Open => {
                if let Some((_, loaded)) = self.loaded_project.as_ref() {
                    if let Err(error) = loaded.bundle.validate() {
                        self.preservation = Some(Preservation::Open);
                        self.project_status = ProjectStatus::Error(format!("open: {error}"));
                        return;
                    }
                }
                let Some((path, loaded)) = self.loaded_project.take() else {
                    return;
                };
                self.recorder.stop_all();
                self.retire_project_work();
                let unavailable = loaded.unavailable_media();
                self.recorder.replace_project(
                    loaded.bundle.session,
                    loaded.bundle.history,
                    loaded.media,
                    unavailable,
                );
                self.recorder.audio_pack = loaded.bundle.audio_pack;
                self.pack_notice.clear();
                self.stand_on_loaded(path);
                self.saved_revision = ProjectRevision::current(&self.recorder);
                self.project_status = ProjectStatus::Saved;
                self.recorder.resync_tempo();
                self.recorder.reconcile_all_playback();
            },
        }
    }
}
