//! Portable Hocket state. The host owns devices, storage, signing and windows.
//!
//! For a retained Cambium panel use [surface_api]. To embed the views directly,
//! give each live app a distinct [RecorderMount] and its own [RecorderLeaves].
//! Render [surface] with a mutable lens into the host and include [theme::sheet]
//! once. Call [HocketApp::tick] with the recorder's audio adapter and drain
//! [HocketApp::drain_requests] even when playback is idle. Return each result
//! through [Ticket::reply] and [HocketApp::apply] with the original ticket.
#![forbid(unsafe_code)]

mod clipboard;
mod library;
mod packs;
mod preservation;
mod project;
mod protocol;
mod requests;
mod shared_view;
mod stems;
pub mod surface_api;
pub mod theme;
mod view;

use std::collections::BTreeSet;
use std::path::PathBuf;

use armillary::RequestIds;
use hocket_model::{MediaRef, ProjectBundle, Session, SessionId};
use hocket_project::export::ExportLength;
use hocket_project::handoff::ReceivedHandoff;
use hocket_project::media::{InMemoryStore, MediaStore};
use hocket_project::project_store::LoadedProject;
use hocket_recorder::{Recorder, RecorderAudio};
pub use hocket_views::{RecorderLeaves, RecorderMount};
use library::Projects;
use personae::Ed25519PublicKey;
pub use project::{ProjectRevision, ProjectScope, ProjectStatus};
pub use protocol::*;
use requests::Pending;
use stems::Separation;
pub use view::{HostControls, preservation_panel, surface, surface_with};

/// Capabilities offered by this host. The default shows just the recorder.
/// Enabling the library queues an open request during construction.
#[derive(Clone, Copy, Debug, Default)]
pub struct Services {
    pub files: bool,
    pub library: bool,
    pub mix_export: bool,
    pub clipboard: bool,
    pub packs: bool,
    pub stems: bool,
    pub handoff: bool,
}

impl Services {
    pub fn files() -> Self {
        Self {
            files: true,
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy)]
enum Preservation {
    Close,
    Open,
    Accept,
}

pub struct HocketApp {
    pub recorder: Recorder,
    mount: RecorderMount,
    instance: SessionId,
    services: Services,
    now_ms: u64,
    project_path: Option<PathBuf>,
    saved_revision: ProjectRevision,
    preservation: Option<Preservation>,
    loaded_project: Option<(PathBuf, LoadedProject)>,
    continue_after_save: bool,
    close_approval: Option<(ProjectRevision, String)>,
    project_status: ProjectStatus,
    project_generation: u64,
    requests: RequestIds,
    outbox: Vec<Request>,
    pending: Option<Pending>,
    shared: Projects,
    pack_notice: String,
    pack_bar: usize,
    separation: Option<Separation>,
    copied_audio: Option<Vec<u8>>,
    recipient: Option<Ed25519PublicKey>,
    incoming: Option<ReceivedHandoff>,
    export_length: ExportLength,
}

impl HocketApp {
    pub fn new(mount: RecorderMount, services: Services) -> Self {
        Self::from_recorder(mount, services, Recorder::default())
    }

    /// Use the supplied recorder as the initial clean revision.
    pub fn from_recorder(mount: RecorderMount, services: Services, recorder: Recorder) -> Self {
        let mut app = Self {
            saved_revision: ProjectRevision::current(&recorder),
            recorder,
            mount,
            instance: SessionId::new(),
            services,
            now_ms: 0,
            project_path: None,
            preservation: None,
            loaded_project: None,
            continue_after_save: false,
            close_approval: None,
            project_status: ProjectStatus::Idle,
            project_generation: 0,
            requests: RequestIds::default(),
            pending: None,
            outbox: Vec::new(),
            shared: Projects::default(),
            pack_notice: String::new(),
            pack_bar: 0,
            separation: None,
            copied_audio: None,
            recipient: None,
            incoming: None,
            export_length: ExportLength::OneCycle,
        };
        app.recorder.resync_tempo();
        app.open_library();
        app
    }

    pub fn mount(&self) -> RecorderMount {
        self.mount
    }

    pub fn services(&self) -> Services {
        self.services
    }

    /// Advance recorder actions and accept completed stems. Supply Unix
    /// milliseconds for edit timestamps and elapsed seconds for the meters.
    pub fn tick(&mut self, audio: &mut impl RecorderAudio, now_ms: u64, delta: f32) {
        self.now_ms = now_ms;
        self.recorder.service(audio, now_ms, delta.clamp(0.0, 0.25));
        self.finish_stems(audio);
    }

    /// Dispatch every drained request. Cancellation and failure are replies too.
    pub fn drain_requests(&mut self) -> impl Iterator<Item = Request> + use<> {
        std::mem::take(&mut self.outbox).into_iter()
    }

    pub fn project_scope(&self) -> ProjectScope {
        ProjectScope {
            generation: self.project_generation,
            session: self.recorder.session.id,
        }
    }

    pub fn project_path(&self) -> Option<&std::path::Path> {
        self.project_path.as_deref()
    }

    pub fn pack_notice(&self) -> &str {
        &self.pack_notice
    }

    /// Test a nonterminal worker response before prompting or signing.
    pub fn awaiting(&self, ticket: Ticket) -> bool {
        ticket.belongs_to(self) && self.pending.as_ref().is_some_and(|p| p.ticket == ticket)
    }

    pub fn report_host_error(&mut self, message: String) {
        self.project_status = ProjectStatus::Error(message);
    }

    pub fn identity_changed(&mut self) {
        self.cancel_preservation();
        self.retire_project_work();
        self.recipient = None;
        self.shared.loaded = None;
    }

    fn retire_project_work(&mut self) {
        self.separation = None;
        self.close_approval = None;
        self.project_generation = self.project_generation.wrapping_add(1);
        self.pending = None;
        self.outbox.clear();
        self.incoming = None;
        self.loaded_project = None;
        self.project_status = ProjectStatus::Idle;
    }

    pub fn is_project_io_active(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|pending| pending.ticket.belongs_to(self))
    }

    pub fn project_status_label(&self) -> String {
        self.project_status
            .label(self.is_dirty(), self.shared.opened_from_file())
    }

    pub fn project_label(&self) -> String {
        if self.shared.ready {
            return self.shared.wanted_name();
        }
        self.project_path
            .as_deref()
            .and_then(|path| path.file_stem())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "untitled".to_string())
    }

    pub fn choose_project_to_open(&mut self) {
        if !self.services.files {
            return;
        }
        if self.has_loaded_project() {
            self.retry_loaded_project();
        } else if !self.preservation_pending() && self.ready_for("opening") {
            self.submit(Command::Open);
        }
    }

    pub fn can_save(&self) -> bool {
        self.services.files || self.shared.ready
    }

    pub fn choose_project_to_save(&mut self) {
        if !self.ready_for("saving") {
            return;
        }
        if self.shared.ready {
            self.keep_project();
        } else if self.services.files {
            self.save_project_at(self.project_path.clone());
        }
    }

    pub fn choose_project_copy(&mut self) {
        if self.shared.ready {
            self.save_as();
        }
    }

    /// Request a new file destination even if a project already has a path.
    pub fn save_as(&mut self) {
        if self.services.files && self.ready_for("saving") {
            self.save_project_at(None);
        }
    }

    fn save_project_at(&mut self, path: Option<PathBuf>) {
        self.continue_after_save = false;
        let admitted = self.submit(Command::Save {
            path,
            bundle: self.recorder.project_bundle(),
            media: self.recorder.store.clone(),
            allowed_missing: self.recorder.missing_media.clone(),
            saved_head: self.recorder.history.head,
        });
        self.continue_after_save = admitted && !self.shared.ready && self.preservation.is_some();
    }

    pub fn choose_mix_export(&mut self) {
        if self.services.mix_export && self.ready_for("exporting") {
            self.submit(Command::ExportMix {
                name: format!("{}-mix.wav", self.project_label()),
                session: self.recorder.session.clone(),
                media: self.recorder.store.clone(),
                solo: self.recorder.solo.clone(),
                length: self.export_length,
            });
        }
    }

    pub fn capture_busy(&self) -> bool {
        self.recorder.is_recording() || self.recorder.input_request().is_some()
    }

    fn ready_for(&mut self, action: &str) -> bool {
        if self.is_project_io_active() {
            return false;
        }
        if self.capture_busy() {
            self.project_status = ProjectStatus::Error(format!("stop recording before {action}"));
            return false;
        }
        true
    }

    pub fn export_uses_bars(&self) -> bool {
        matches!(self.export_length, ExportLength::Bars(_))
    }

    pub fn export_bars(&self) -> Option<u8> {
        match self.export_length {
            ExportLength::Bars(bars) => Some(bars),
            ExportLength::OneCycle => None,
        }
    }

    pub fn export_one_cycle(&mut self) {
        self.export_length = ExportLength::OneCycle;
    }

    pub fn export_session_bars(&mut self) {
        self.export_length = ExportLength::Bars(self.recorder.session.bars_per_phrase.max(1));
    }

    pub fn adjust_export_bars(&mut self, delta: i8) {
        let bars = self
            .export_bars()
            .unwrap_or_else(|| self.recorder.session.bars_per_phrase.max(1));
        self.export_length = ExportLength::Bars(if delta.is_negative() {
            bars.saturating_sub(delta.unsigned_abs()).max(1)
        } else {
            bars.saturating_add(delta as u8)
        });
    }
}

#[cfg(test)]
mod tests;
