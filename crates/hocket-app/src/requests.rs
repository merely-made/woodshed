use super::*;
use hocket_model::{TimeSignature, TrackId};

pub(super) struct Pending {
    pub ticket: Ticket,
    task: Task,
}

enum Task {
    Open,
    Save(ProjectRevision, Option<PathBuf>),
    Export,
    List,
    Fetch(SessionId, bool),
    Keep(ProjectRevision),
    Remove(SessionId),
    LoadPack(Option<String>),
    RenderPack(String, TrackId, f32, TimeSignature, u8),
    Copy,
    Paste(TrackId),
    CopyToken,
    Recipient,
    Send,
    Receive,
}

impl HocketApp {
    fn enqueue(&mut self, task: Task, command: Command) {
        let ticket = Ticket::issue(self);
        self.pending = Some(Pending { ticket, task });
        self.outbox.push(Request { ticket, command });
    }

    pub(super) fn submit(&mut self, command: Command) -> bool {
        if self.is_project_io_active() {
            return false;
        }
        use ProjectStatus as Status;
        let (task, status) = match &command {
            Command::Open => (Task::Open, Status::Loading),
            Command::Save {
                path,
                bundle,
                media,
                ..
            } => (
                Task::Save(
                    ProjectRevision::saving(bundle, media, &self.recorder),
                    path.clone(),
                ),
                Status::Saving,
            ),
            Command::Library(library) => match library {
                LibraryCommand::Open | LibraryCommand::Choose => (Task::List, Status::Loading),
                LibraryCommand::List => (
                    Task::List,
                    std::mem::replace(&mut self.project_status, Status::Idle),
                ),
                LibraryCommand::Fetch(id) => (Task::Fetch(*id, false), Status::Loading),
                LibraryCommand::Keep { bundle, media, .. } => (
                    Task::Keep(ProjectRevision::saving(bundle, media, &self.recorder)),
                    Status::Saving,
                ),
                LibraryCommand::Refresh { source, .. } => {
                    (Task::Fetch(source.id, true), Status::Loading)
                },
                LibraryCommand::Remove(id) => (Task::Remove(*id), Status::Loading),
            },
            Command::ExportMix { .. } | Command::ExportMidi { .. } => {
                (Task::Export, Status::Exporting)
            },
            Command::LoadPack { before, .. } => (Task::LoadPack(before.clone()), Status::Loading),
            Command::RenderPack {
                revision,
                track,
                bpm,
                meter,
                bars,
                ..
            } => (
                Task::RenderPack(revision.clone(), *track, *bpm, *meter, *bars),
                Status::Exporting,
            ),
            Command::WriteAudio { .. } => (Task::Copy, Status::Idle),
            Command::ReadAudio => {
                let Some(index) = self.recorder.armed_index() else {
                    self.project_status = Status::Error("arm a track to paste audio into".into());
                    return false;
                };
                (
                    Task::Paste(self.recorder.session.tracks[index].id),
                    Status::Idle,
                )
            },
            Command::CopyToken => (Task::CopyToken, Status::Idle),
            Command::PasteRecipient => (Task::Recipient, Status::Idle),
            Command::WriteHandoff { .. } => (Task::Send, Status::WritingHandoff),
            Command::ReadHandoff => (Task::Receive, Status::ReadingHandoff),
            Command::Separate { .. } => return false,
        };
        self.project_status = status;
        self.enqueue(task, command);
        true
    }

    /// Returns false for a reply that does not belong to a live request.
    pub fn apply(&mut self, reply: Reply) -> bool {
        let Reply { ticket, update } = reply;
        if let Update::Notice { source, notice } = update {
            return self.apply_notice(ticket, source, notice);
        }
        if !ticket.belongs_to(self) {
            return false;
        }
        if self.separation.as_ref().is_some_and(|s| s.ticket == ticket) {
            return self.stem_reply(update);
        }
        let Some(Pending { task, .. }) = self.pending.take_if(|p| p.ticket == ticket) else {
            return false;
        };
        match (task, update) {
            (task, Update::Cancelled) => {
                if matches!(task, Task::LoadPack(_) | Task::RenderPack(..)) {
                    self.pack_notice.clear();
                }
                self.continue_after_save = false;
                self.project_status = ProjectStatus::Idle;
            },
            (Task::List, Update::Failed(reason)) if !self.shared.ready && self.services.files => {
                self.project_status = ProjectStatus::FilesOnly(reason);
            },
            (task, Update::Failed(message)) => {
                if matches!(task, Task::LoadPack(_) | Task::RenderPack(..)) {
                    self.pack_notice = message.clone();
                }
                self.continue_after_save = false;
                self.project_status = ProjectStatus::Error(message);
            },
            (
                Task::Save(revision, expected),
                Update::Saved {
                    path,
                    saved_head,
                    incomplete,
                },
            ) => {
                self.file_saved(revision, expected, path, saved_head, incomplete);
            },
            (Task::Open, Update::Opened { path, loaded }) => {
                self.shared.loaded = None;
                self.stage_project(path, loaded);
            },
            (Task::Export, Update::Exported { path }) => {
                self.pack_notice = format!("Exported {}", path.display());
                self.project_status = ProjectStatus::Exported(path);
            },
            (Task::List, Update::Library(LibraryUpdate::Listed(list))) => self.library_opened(list),
            (Task::Remove(expected), Update::Library(LibraryUpdate::Removed(id, list)))
                if expected == id =>
            {
                self.project_removed(id, list)
            },
            (
                Task::Fetch(id, refresh),
                Update::Library(LibraryUpdate::Fetched {
                    source,
                    title,
                    loaded,
                }),
            ) if source.id == id && loaded.bundle.session.id == id => {
                if refresh && (self.is_dirty() || self.capture_busy()) {
                    self.project_status =
                        ProjectStatus::Error("save, then show the other device's changes".into());
                } else {
                    self.shared.loaded = Some((ticket, source, title));
                    self.stage_project(PathBuf::new(), loaded);
                }
            },
            (
                Task::Keep(revision),
                Update::Library(LibraryUpdate::Kept {
                    source,
                    title,
                    behind,
                }),
            ) if source.id == revision.session() => {
                self.project_kept(ticket, source, title, behind, revision)
            },
            (Task::LoadPack(before), Update::PackLoaded(selection)) => {
                self.kit_loaded(before, selection);
            },
            (
                Task::RenderPack(revision, track, bpm, meter, bars),
                Update::PackRendered(samples),
            ) => {
                self.kit_rendered(revision, track, bpm, meter, bars, samples);
            },
            (Task::Copy, Update::AudioWritten) => self.project_status = ProjectStatus::AudioCopied,
            (Task::Paste(track), Update::AudioRead(bytes)) => self.paste_bytes(track, bytes),
            (Task::CopyToken, Update::TokenCopied) => {
                self.project_status = ProjectStatus::TokenCopied
            },
            (Task::Recipient, Update::Recipient(key)) => {
                self.recipient = Some(key);
                self.project_status = ProjectStatus::RecipientSet(clipboard::fingerprint(&key));
            },
            (Task::Send, Update::HandoffWritten { path }) => {
                self.project_status = ProjectStatus::HandedOff(path)
            },
            (Task::Receive, Update::HandoffReceived(received)) => {
                self.project_status =
                    ProjectStatus::HandoffReceived(clipboard::fingerprint(&received.sender));
                self.incoming = Some(received);
            },
            (task, _) => {
                // A mismatched update must not consume the real request.
                self.pending = Some(Pending { ticket, task });
                return false;
            },
        }
        true
    }

    fn file_saved(
        &mut self,
        revision: ProjectRevision,
        expected: Option<PathBuf>,
        path: PathBuf,
        saved_head: hocket_model::NodeId,
        incomplete: bool,
    ) {
        if revision.head() != saved_head || expected.is_some_and(|p| p != path) {
            self.continue_after_save = false;
            self.project_status = ProjectStatus::Error("save revision or path mismatch".into());
        } else if self.shared.ready {
            self.project_status = if incomplete {
                ProjectStatus::IncompleteCopy
            } else {
                ProjectStatus::Exported(path)
            };
        } else {
            self.project_status = if incomplete && self.project_path.as_ref() != Some(&path) {
                ProjectStatus::IncompleteCopy
            } else {
                ProjectStatus::Saved
            };
            self.project_path = Some(path);
            self.saved_revision = revision;
            if std::mem::take(&mut self.continue_after_save) {
                self.retry_preservation();
            }
        }
    }

    fn stage_project(&mut self, path: PathBuf, loaded: LoadedProject) {
        self.loaded_project = Some((path, loaded));
        self.project_status = ProjectStatus::Idle;
        self.retry_loaded_project();
    }
}
