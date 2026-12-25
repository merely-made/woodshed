mod packs;
pub(crate) mod shared;
mod stems;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Instant;

use armillary::{ActorHandle, Correlated, RequestId, RequestIds};
use audio_primitives::MeterBallistics;
use cambium::SelectState;
use genet_clipboard::{Clipboard, ClipboardItem, SystemClipboard, TextClipboard};
use hocket_engine::{AudioDeviceSelection, AudioDevices, EngineAudio, available_audio_devices};
use hocket_model::{History, MediaRef, ProjectBundle, Session};
use hocket_project::export::ExportLength;
use hocket_project::handoff::{HandoffEnvelope, ReceivedHandoff};
use hocket_project::media::{InMemoryStore, MediaStore};
use hocket_recorder::Recorder;
use personae::{Ed25519PublicKey, IdentityProvider};

use crate::identity::{LocalIdentity, parse_contact_token};
use crate::shared::worker::{JoinedWorker, SharedCommand, SharedUpdate};
use crate::project_io::{ProjectCommand, ProjectReply, ProjectRequest, ProjectScope, ProjectUpdate};

enum ProjectStatus {
    Idle,
    Saving,
    Loading,
    Exporting,
    WritingHandoff,
    ReadingHandoff,
    Saved,
    IncompleteCopy,
    Exported(PathBuf),
    HandedOff(PathBuf),
    HandoffReceived(String),
    TokenCopied,
    RecipientSet(String),
    HandoffAccepted,
    AudioCopied,
    AudioPasted,
    StemNotice(String),
    Error(String),
}

#[derive(Clone, Debug)]
pub struct PersonaSwitch {
    pub profile: String,
    pub losing_token: String,
    pub gaining_token: String,
}

struct PendingProject {
    request: RequestId,
    scope: ProjectScope,
    saved_revision: Option<ProjectRevision>,
}

struct ProjectRevision {
    bundle: ProjectBundle,
    media_count: usize,
    missing_media: BTreeSet<MediaRef>,
}

impl ProjectRevision {
    fn current(recorder: &Recorder) -> Self {
        Self {
            bundle: recorder.project_bundle(),
            media_count: recorder.store.len(),
            missing_media: recorder.missing_media.clone(),
        }
    }

    fn matches(&self, recorder: &Recorder) -> bool {
        self.bundle.audio_pack == recorder.audio_pack
            && self.bundle.session == recorder.session
            && self.bundle.history == recorder.history
            && self.media_count == recorder.store.len()
            && self.missing_media == recorder.missing_media
    }
}

#[derive(Clone, Copy)]
enum Preservation {
    Close,
    Open,
    Accept,
    Restart,
}

pub struct AppState {
    pub(crate) pack_notice: String,
    pub appearance: crate::appearance::AppearanceState,
    pub window_commands: cambium_genet_winit_host::WindowCommands,
    pub recorder: Recorder,
    audio: EngineAudio,
    last_meter_tick: Instant,
    project_path: Option<PathBuf>,
    saved_revision: ProjectRevision,
    preservation: Option<Preservation>,
    loaded_project: Option<(PathBuf, hocket_project::project_store::LoadedProject)>,
    continue_after_save: bool,
    close_approval: Option<ProjectRevision>,
    project_status: ProjectStatus,
    project_requests: RequestIds,
    project_generation: u64,
    pending_project: Option<PendingProject>,
    stems_status: stems::StemsStatus,
    stems_worker: ActorHandle<crate::stems_io::StemRequest>,
    stems_path: PathBuf,
    project_worker: JoinedWorker<ProjectRequest>,
    pub(crate) shared: shared::SharedProjects,
    update_status: crate::update::UpdateStatus,
    update_settings: crate::update::UpdateSettings,
    update_worker: ActorHandle<crate::update::worker::UpdateCommand>,
    identity: Result<LocalIdentity, String>,
    clipboard: Option<SystemClipboard>,
    copied_audio: Option<Vec<u8>>,
    recipient: Option<Ed25519PublicKey>,
    persona_switch: Option<PersonaSwitch>,
    reshare_notice: bool,
    incoming: Option<ReceivedHandoff>,
    export_length: ExportLength,
    audio_devices: AudioDevices,
    pub(crate) audio_input_select: SelectState,
    pub(crate) audio_output_select: SelectState,
    applied_audio_input: usize,
    applied_audio_output: usize,
    audio_status: String,
}

impl AppState {
    pub fn new(
        project_worker: ActorHandle<ProjectRequest>,
        stems_worker: ActorHandle<crate::stems_io::StemRequest>,
        update_worker: ActorHandle<crate::update::worker::UpdateCommand>,
        update_settings: crate::update::UpdateSettings,
        identity: Result<LocalIdentity, String>,
        receipt: bool,
    ) -> Self {
        Self::from_project_parts(
            Session::new_default(),
            History::new(),
            InMemoryStore::new(),
            BTreeSet::new(),
            project_worker,
            stems_worker,
            update_worker,
            update_settings,
            identity,
            receipt,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn from_project_parts(
        session: Session,
        history: History,
        store: InMemoryStore,
        missing_media: BTreeSet<MediaRef>,
        project_worker: ActorHandle<ProjectRequest>,
        stems_worker: ActorHandle<crate::stems_io::StemRequest>,
        update_worker: ActorHandle<crate::update::worker::UpdateCommand>,
        update_settings: crate::update::UpdateSettings,
        identity: Result<LocalIdentity, String>,
        receipt: bool,
    ) -> Self {
        let audio_devices = if receipt {
            AudioDevices::default()
        } else {
            available_audio_devices()
        };
        let audio = if receipt {
            EngineAudio::from_owned(Err("audio inactive in appearance receipt".into()))
        } else {
            EngineAudio::owned(&AudioDeviceSelection::default())
        };
        let audio_status = if receipt {
            "appearance receipt · audio inactive"
        } else {
            "system audio"
        }
        .to_string();
        let recorder = Recorder::new(session, history, store, missing_media);
        let saved_revision = ProjectRevision::current(&recorder);
        let mut state = Self {
            appearance: crate::appearance::AppearanceState::default(),
            window_commands: cambium_genet_winit_host::WindowCommands::new(),
            recorder,
            audio,
            pack_notice: String::new(),
            last_meter_tick: Instant::now(),
            project_path: None,
            saved_revision,
            preservation: None,
            loaded_project: None,
            continue_after_save: false,
            close_approval: None,
            project_status: ProjectStatus::Idle,
            project_requests: RequestIds::default(),
            project_generation: 0,
            stems_status: stems::StemsStatus::Idle,
            stems_worker,
            stems_path: crate::stems_io::settings_path(),
            pending_project: None,
            project_worker: JoinedWorker::new(project_worker),
            shared: shared::SharedProjects::default(),
            update_status: crate::update::UpdateStatus::Idle,
            update_settings,
            update_worker,
            identity,
            clipboard: if receipt
                && std::env::var("HOCKET_RECEIPT_CLIPBOARD").as_deref() != Ok("1")
            {
                None
            } else {
                SystemClipboard::new().ok()
            },
            copied_audio: None,
            recipient: None,
            persona_switch: None,
            reshare_notice: false,
            incoming: None,
            export_length: ExportLength::OneCycle,
            audio_devices,
            audio_input_select: SelectState::default(),
            audio_output_select: SelectState::default(),
            applied_audio_input: 0,
            applied_audio_output: 0,
            audio_status,
        };
        state.set_meter_ballistics(MeterBallistics::default());
        state.resync_tempo();
        state
    }

    pub fn protect_appearance_exports(&mut self) {
        let mut paths = vec![crate::update::settings_path(), self.stems_path.clone()];
        paths.extend(self.project_path.clone());
        self.appearance.protect_media(paths);
        self.appearance
            .workshop
            .set_protected_export_directories(crate::identity::protected_data_directories());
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

    pub(crate) fn audio_probe(&self) -> serde_json::Value {
        match self.audio.engine() {
            Ok(engine) => serde_json::json!({
                "assigned": engine.voice_count(),
                "queued": engine.pending_layer_count(),
                "bar_phase": engine.click_in_bar_phase(),
                "sample_rate": engine.sample_rate(),
                "meter_active": engine.peak_db()[0].is_finite(),
                "input_frames": engine.recent_input().len(),
            }),
            Err(error) => serde_json::json!({"error": error}),
        }
    }

    pub fn project_status_label(&self) -> String {
        match &self.project_status {
            ProjectStatus::Saving => "saving".to_string(),
            ProjectStatus::Loading => "opening".to_string(),
            ProjectStatus::Exporting => "exporting mix".to_string(),
            ProjectStatus::WritingHandoff => "writing hand-off".to_string(),
            ProjectStatus::ReadingHandoff => "opening hand-off".to_string(),
            ProjectStatus::Saved => {
                if self.is_dirty() {
                    "unsaved changes".to_string()
                } else if self.shared.from_file() {
                    "opened from a file".to_string()
                } else {
                    "saved".to_string()
                }
            },
            ProjectStatus::IncompleteCopy if self.is_dirty() => {
                "copy saved without some audio, unsaved changes".into()
            },
            ProjectStatus::IncompleteCopy => "copy saved without some audio".into(),
            ProjectStatus::Exported(path) => format!(
                "exported {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            ),
            ProjectStatus::HandedOff(path) => format!(
                "handed off {}",
                path.file_name().unwrap_or_default().to_string_lossy()
            ),
            ProjectStatus::HandoffReceived(sender) => format!("hand-off received from {sender}"),
            ProjectStatus::TokenCopied => "contact token copied".to_string(),
            ProjectStatus::RecipientSet(fingerprint) => format!("handing to {fingerprint}"),
            ProjectStatus::HandoffAccepted => "hand-off accepted".to_string(),
            ProjectStatus::AudioCopied => "loop audio copied".to_string(),
            ProjectStatus::StemNotice(notice) => notice.clone(),
            ProjectStatus::AudioPasted => "audio pasted as a layer".to_string(),
            ProjectStatus::Error(message) => format!("project error: {message}"),
            ProjectStatus::Idle => {
                if self.is_dirty() {
                    "unsaved changes".to_string()
                } else {
                    "new session".to_string()
                }
            },
        }
    }

    pub fn identity_status_label(&self) -> String {
        match &self.identity {
            Ok(identity) => format!("local session · {}", identity.fingerprint()),
            Err(_) => "local session · identity unavailable".to_string(),
        }
    }

    pub fn identity_home_label(&self) -> String {
        match &self.identity {
            Ok(identity) => identity.home().summary(),
            Err(error) => format!("Identity unavailable: {error}"),
        }
    }

    pub fn contact_token(&self) -> Option<String> {
        self.identity
            .as_ref()
            .ok()
            .map(LocalIdentity::contact_token)
    }

    pub fn copy_contact_token(&mut self) {
        self.reshare_notice = false;
        let Some(token) = self.contact_token() else {
            self.project_status = ProjectStatus::Error("identity unavailable".to_string());
            return;
        };
        match &mut self.clipboard {
            Some(clipboard) => match clipboard.set_text(&token) {
                Ok(()) => self.project_status = ProjectStatus::TokenCopied,
                Err(error) => {
                    self.project_status = ProjectStatus::Error(format!("copy token: {error}"))
                },
            },
            None => self.project_status = ProjectStatus::Error("clipboard unavailable".to_string()),
        }
    }

    pub fn copy_audio(&mut self) {
        if self.is_recording() {
            self.project_status =
                ProjectStatus::Error("stop recording before copying audio".to_string());
            return;
        }
        let mix = match hocket_project::export::render_mix(
            &self.recorder.session,
            &self.recorder.store,
            &self.recorder.solo,
            self.export_length,
        ) {
            Ok(mix) => mix,
            Err(error) => {
                self.project_status = ProjectStatus::Error(format!("copy audio: {error}"));
                return;
            },
        };
        let bytes = match hocket_project::export::encode_stereo_wav_bytes(&mix) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.project_status = ProjectStatus::Error(format!("copy audio: {error}"));
                return;
            },
        };
        let label = format!("{} loop", self.project_label());
        let item = ClipboardItem::new()
            .with_custom("audio/wav", bytes.clone())
            .with_text(label);
        self.copied_audio = Some(bytes);
        self.project_status = match &mut self.clipboard {
            Some(clipboard) => match clipboard.write(&item) {
                Ok(()) => ProjectStatus::AudioCopied,
                Err(error) => ProjectStatus::Error(format!("copy audio: {error}")),
            },
            None => ProjectStatus::AudioCopied,
        };
    }

    pub fn paste_audio(&mut self) {
        if self.is_recording() {
            self.project_status =
                ProjectStatus::Error("stop recording before pasting audio".to_string());
            return;
        }
        let Some(track_idx) = self.armed_index() else {
            self.project_status =
                ProjectStatus::Error("arm a track to paste audio into".to_string());
            return;
        };
        let from_clipboard = self
            .clipboard
            .as_mut()
            .and_then(|clipboard| clipboard.read_format("audio/wav").ok());
        let Some(bytes) = from_clipboard.or_else(|| self.copied_audio.clone()) else {
            self.project_status = ProjectStatus::Error("no audio on the clipboard".to_string());
            return;
        };
        let mix = match hocket_project::export::decode_wav_bytes(&bytes) {
            Ok(mix) => mix,
            Err(error) => {
                self.project_status = ProjectStatus::Error(format!("paste audio: {error}"));
                return;
            },
        };
        if mix.samples.is_empty() {
            self.project_status = ProjectStatus::Error("pasted audio is empty".to_string());
            return;
        }
        let track_id = self.recorder.session.tracks[track_idx].id;
        if let Err(error) = self.recorder.append_imported_audio(
            track_id,
            &mix.samples,
            mix.sample_rate,
            Self::now_ms(),
        ) {
            self.project_status = ProjectStatus::Error(format!("paste audio: {error}"));
            return;
        }
        self.project_status = ProjectStatus::AudioPasted;
    }

    pub fn recipient_fingerprint(&self) -> Option<String> {
        self.recipient.as_ref().map(key_fingerprint)
    }

    pub fn can_hand_off(&self) -> bool {
        self.recipient.is_some() && self.identity.is_ok()
    }

    pub fn paste_recipient(&mut self) {
        let text = match &mut self.clipboard {
            Some(clipboard) => match clipboard.get_text() {
                Ok(text) => text,
                Err(error) => {
                    self.project_status = ProjectStatus::Error(format!("paste: {error}"));
                    return;
                },
            },
            None => {
                self.project_status = ProjectStatus::Error("clipboard unavailable".to_string());
                return;
            },
        };
        match parse_contact_token(&text) {
            Ok(key) => {
                let fingerprint = key_fingerprint(&key);
                self.recipient = Some(key);
                self.project_status = ProjectStatus::RecipientSet(fingerprint);
            },
            Err(reason) => {
                self.project_status = ProjectStatus::Error(format!("recipient: {reason}"));
            },
        }
    }

    pub fn hand_off(&mut self) {
        if self.is_project_io_active() {
            return;
        }
        if self.is_recording() {
            self.project_status =
                ProjectStatus::Error("stop recording before handing off".to_string());
            return;
        }
        let Some(recipient) = self.recipient else {
            self.project_status = ProjectStatus::Error("paste a recipient first".to_string());
            return;
        };
        let identity = match self.identity.as_ref() {
            Ok(identity) => identity,
            Err(_) => {
                self.project_status = ProjectStatus::Error("identity unavailable".to_string());
                return;
            },
        };
        let mut bundle = self.recorder.project_bundle();
        bundle.audio_pack = None;
        let envelope =
            match HandoffEnvelope::create(&bundle, &self.recorder.store, recipient, identity) {
                Ok(envelope) => envelope,
                Err(error) => {
                    self.project_status = ProjectStatus::Error(format!("hand off: {error}"));
                    return;
                },
            };
        let file_name = format!("{}.hocket", self.project_label());
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Hocket hand-off", &["hocket"])
            .set_file_name(file_name)
            .save_file()
            .map(|path| ensure_extension(path, "hocket"))
        else {
            return;
        };
        self.submit_project(ProjectCommand::WriteHandoff { path, envelope });
    }

    pub fn offer_persona_switch(&mut self) {
        let (profile, gaining_token, losing_token) = match self.identity.as_ref() {
            Ok(identity) => match identity.family_offer() {
                Ok((profile, gaining_token)) => {
                    (profile, gaining_token, identity.contact_token())
                },
                Err(error) => {
                    self.persona_switch = None;
                    self.project_status =
                        ProjectStatus::Error(format!("persona offer unavailable: {error}"));
                    return;
                },
            },
            Err(error) => {
                self.persona_switch = None;
                self.project_status =
                    ProjectStatus::Error(format!("persona offer unavailable: {error}"));
                return;
            },
        };
        self.persona_switch = Some(PersonaSwitch {
            profile,
            losing_token,
            gaining_token,
        });
    }

    pub fn family_to_join(&self) -> Option<String> {
        self.identity
            .as_ref()
            .ok()
            .and_then(|identity| identity.family_to_join().map(str::to_string))
    }

    pub fn persona_switch(&self) -> Option<&PersonaSwitch> {
        self.persona_switch.as_ref()
    }

    pub fn decline_persona_switch(&mut self) {
        self.persona_switch = None;
    }

    pub fn confirm_persona_switch(&mut self) {
        let Some(staged) = self.persona_switch.as_ref() else {
            return;
        };
        let result = match self.identity.as_mut() {
            Ok(identity) => identity.join_family(
                &staged.profile,
                &staged.gaining_token,
                &staged.losing_token,
            ),
            Err(error) => Err(personae::IdentityError::Backend(error.clone())),
        };
        match result {
            Ok(()) => {
                self.persona_switch = None;
                self.retire_project_work();
                self.reshare_notice = true;
                self.recipient = None;
            },
            Err(error) => {
                self.project_status =
                    ProjectStatus::Error(format!("persona offer expired: {error}"));
                eprintln!("[hocket] could not join the family persona: {error}");
            },
        }
    }

    pub fn needs_reshare(&self) -> bool {
        self.reshare_notice
    }

    pub fn has_incoming(&self) -> bool {
        self.incoming.is_some()
    }

    pub fn incoming_sender_fingerprint(&self) -> Option<String> {
        self.incoming
            .as_ref()
            .map(|received| key_fingerprint(&received.sender))
    }

    pub fn incoming_summary(&self) -> Option<String> {
        self.incoming.as_ref().map(|received| {
            let session = &received.bundle.session;
            let layers: usize = session.tracks.iter().map(|track| track.layers.len()).sum();
            let continues = session.id == self.recorder.session.id;
            format!(
                "{} \u{00b7} {} tracks \u{00b7} {} layers \u{00b7} {} media",
                if continues {
                    "continues this session"
                } else {
                    "a new session"
                },
                session.tracks.len(),
                layers,
                received.media.len()
            )
        })
    }

    pub fn choose_handoff_to_open(&mut self) {
        if self.is_project_io_active() {
            return;
        }
        let recipient = match self.identity.as_ref() {
            Ok(identity) => identity.master_public_key(),
            Err(_) => {
                self.project_status = ProjectStatus::Error("identity unavailable".to_string());
                return;
            },
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Hocket hand-off", &["hocket"])
            .pick_file()
        else {
            return;
        };
        self.submit_project(ProjectCommand::ReadHandoff { path, recipient });
    }

    pub fn discard_incoming(&mut self) {
        self.incoming = None;
    }

    pub fn accept_incoming(&mut self) {
        if self.incoming.is_none() || self.preservation.is_some() {
            return;
        }
        self.preservation = Some(Preservation::Accept);
        self.retry_preservation();
    }

    fn adopt_incoming(&mut self) {
        if let Some(received) = self.incoming.as_ref() {
            if let Err(error) = received.bundle.validate() {
                self.project_status = ProjectStatus::Error(format!("accept: {error}"));
                return;
            }
        }
        let Some(received) = self.incoming.clone() else {
            return;
        };
        let sender = received.sender;
        if received.bundle.session.id == self.recorder.session.id {
            let mut bundle =
                self.recorder.project_bundle();
            let mut media = self.recorder.store.clone();
            match received.accept_branch(&mut bundle, &mut media) {
                Ok(_report) => {
                    self.stop_all();
                    self.retire_project_work();
                    let missing_media = bundle
                        .session
                        .phrases
                        .values()
                        .map(|phrase| phrase.media)
                        .filter(|reference| media.get(reference).is_none())
                        .collect();
                    self.recorder.replace_project(
                        bundle.session,
                        bundle.history,
                        media,
                        missing_media,
                    );
                    self.recorder.audio_pack = bundle.audio_pack;
                    self.recipient = Some(sender);
                    self.project_status = ProjectStatus::HandoffAccepted;
                    self.resync_tempo();
                    self.reconcile_all_playback();
                },
                Err(error) => {
                    self.project_status = ProjectStatus::Error(format!("accept: {error}"));
                },
            }
        } else {
            self.stop_all();
            self.retire_project_work();
            self.recorder.replace_project(
                received.bundle.session,
                received.bundle.history,
                received.media,
                BTreeSet::new(),
            );
            self.recorder.audio_pack = received.bundle.audio_pack;
            self.project_path = None;
            self.shared.stand_alone("untitled");
            self.recipient = Some(sender);
            self.project_status = ProjectStatus::HandoffAccepted;
            self.resync_tempo();
            self.reconcile_all_playback();
        }
    }

    fn project_scope(&self) -> ProjectScope {
        ProjectScope {
            generation: self.project_generation,
            session: self.recorder.session.id,
        }
    }

    fn retire_project_work(&mut self) {
        self.cancel_stems();
        self.project_generation = self.project_generation.wrapping_add(1);
        self.pending_project = None;
        self.incoming = None;
        self.project_status = ProjectStatus::Idle;
    }

    pub fn is_project_io_active(&self) -> bool {
        self.pending_project
            .as_ref()
            .is_some_and(|pending| pending.scope == self.project_scope())
    }

    fn submit_project(&mut self, command: ProjectCommand) -> bool {
        if self.is_project_io_active() {
            return false;
        }
        let request = self.project_requests.issue();
        let scope = self.project_scope();
        self.project_status = match &command {
            ProjectCommand::Shared(command) => self.shared_status(command),
            ProjectCommand::Save { .. } => ProjectStatus::Saving,
            ProjectCommand::Open { .. } => ProjectStatus::Loading,
            ProjectCommand::ExportMix { .. } => ProjectStatus::Exporting,
            ProjectCommand::WriteHandoff { .. } => ProjectStatus::WritingHandoff,
            ProjectCommand::ReadHandoff { .. } => ProjectStatus::ReadingHandoff,
            ProjectCommand::LoadPack { .. } => ProjectStatus::Loading,
            ProjectCommand::ExportMidi { .. } | ProjectCommand::RenderPack { .. } => ProjectStatus::Exporting,
        };
        let saved_revision = match &command {
            ProjectCommand::Save { bundle, media, .. } => Some(ProjectRevision {
                bundle: bundle.clone(),
                media_count: media.len(),
                missing_media: self.recorder.missing_media.clone(),
            }),
            ProjectCommand::Shared(SharedCommand::Keep { project, media, .. }) => {
                Some(ProjectRevision {
                    bundle: project.bundle.clone(),
                    media_count: media.len(),
                    missing_media: self.recorder.missing_media.clone(),
                })
            },
            _ => None,
        };
        self.pending_project = Some(PendingProject { request, scope, saved_revision });
        if !self.project_worker.command(ProjectRequest {
            scope,
            command: Correlated::new(request, command),
        }) {
            self.pending_project = None;
            self.project_status = ProjectStatus::Error("project worker stopped".into());
            return false;
        }
        true
    }

    pub fn choose_project_to_open(&mut self) {
        if self.loaded_project.is_some() {
            if self.preservation.is_none() {
                self.preservation = Some(Preservation::Open);
                self.retry_preservation();
            }
            return;
        }
        if self.preservation.is_some() {
            return;
        }
        if self.is_project_io_active() {
            return;
        }
        if self.is_recording() {
            self.project_status = ProjectStatus::Error("stop recording before opening".to_string());
            return;
        }
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Hocket project", &["hock"])
            .pick_file()
        {
            self.submit_project(ProjectCommand::Open { path });
        }
    }

    pub fn choose_project_to_save(&mut self) {
        if self.is_project_io_active() {
            return;
        }
        if self.is_recording() {
            self.project_status = ProjectStatus::Error("stop recording before saving".to_string());
            return;
        }
        if self.shared.ready {
            self.keep_project();
            return;
        }
        let path = match self.project_path.clone() {
            Some(path) => Some(path),
            None => rfd::FileDialog::new()
                .add_filter("Hocket project", &["hock"])
                .set_file_name("untitled.hock")
                .save_file()
                .map(|path| ensure_extension(path, "hock")),
        };
        self.save_project_at(path);
    }

    fn save_project_at(&mut self, path: Option<PathBuf>) {
        self.continue_after_save = false;
        if self.is_recording() || self.is_project_io_active() {
            return;
        }
        if let Some(path) = path {
            let bundle = self.recorder.project_bundle();
            let admitted = self.submit_project(ProjectCommand::Save {
                path,
                bundle,
                media: self.recorder.store.clone(),
                allowed_missing: self.recorder.missing_media.clone(),
                saved_head: self.recorder.history.head,
            });
            self.continue_after_save =
                admitted && !self.shared.ready && self.preservation.is_some();
        }
    }

    pub fn choose_mix_export(&mut self) {
        if self.is_project_io_active() {
            return;
        }
        if self.is_recording() {
            self.project_status =
                ProjectStatus::Error("stop recording before exporting".to_string());
            return;
        }
        let file_name = format!("{}-mix.wav", self.project_label());
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("WAV audio", &["wav"])
            .set_file_name(file_name)
            .save_file()
            .map(|path| ensure_extension(path, "wav"))
        {
            self.submit_project(ProjectCommand::ExportMix {
                path,
                session: self.recorder.session.clone(),
                media: self.recorder.store.clone(),
                solo: self.recorder.solo.clone(),
                length: self.export_length,
            });
        }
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

    pub fn update_status(&self) -> &crate::update::UpdateStatus {
        &self.update_status
    }

    pub fn apply_update_status(&mut self, status: crate::update::UpdateStatus) {
        self.update_status = status;
    }

    pub fn advance_update(&mut self) {
        use crate::update::UpdateStatus;
        use crate::update::worker::UpdateCommand;

        let command = match &self.update_status {
            UpdateStatus::Available { version } => Some(UpdateCommand::Download {
                version: version.clone(),
                settings: self.update_settings,
            }),
            UpdateStatus::ReadyToRestart { .. } => {
                if self.preservation.is_none() {
                    self.preservation = Some(Preservation::Restart);
                    self.retry_preservation();
                }
                None
            },
            UpdateStatus::Failed { .. } | UpdateStatus::Idle | UpdateStatus::UpToDate { .. } => {
                Some(UpdateCommand::Check {
                    settings: self.update_settings,
                    user_asked: true,
                })
            },
            UpdateStatus::Checking
            | UpdateStatus::Downloading { .. }
            | UpdateStatus::Disabled
            | UpdateStatus::Unsupported(_) => None,
        };
        if let Some(command) = command {
            self.update_worker.command(command);
        }
    }

    pub fn update_action_label(&self) -> Option<&'static str> {
        self.update_status.action_label()
    }

    pub fn apply_project_update(&mut self, reply: ProjectReply) {
        let listed = matches!(
            reply.update.value,
            ProjectUpdate::Shared(SharedUpdate::Listed(_))
        );
        if listed && reply.scope != self.project_scope() {
            if let ProjectUpdate::Shared(SharedUpdate::Listed(listed)) = reply.update.value {
                self.library_opened(listed);
            }
            return;
        }
        let Some(pending) = self.pending_project.as_ref() else {
            return;
        };
        if pending.request != reply.update.request || pending.scope != reply.scope {
            return;
        }
        let pending = self.pending_project.take().expect("matched pending request");
        if reply.scope != self.project_scope() {
            return;
        }
        match reply.update.value {
            ProjectUpdate::PackLoaded { before, selection } => {
                if before == self.recorder.audio_pack.as_ref().map(audio_packs::PackSelection::revision) {
                    self.recorder.audio_pack = Some(selection);
                    self.pack_notice = "Kit draft loaded; Save retains it with the project. Added drum layers use the project tempo and normal playback/history.".into();
                } else { self.pack_notice = "Kit changed; loaded candidate was not applied.".into(); }
                self.project_status = ProjectStatus::Idle;
            },
            ProjectUpdate::PackRendered { revision, track, bpm, meter, bars, samples } => {
                let current = self.recorder.audio_pack.as_ref().map(audio_packs::PackSelection::revision);
                if self.is_recording() || current.as_deref() != Some(&revision) || self.recorder.session.bpm != bpm
                    || self.recorder.session.time_signature != meter || self.recorder.session.bars_per_phrase != bars {
                    self.pack_notice = "Project rhythm or clock changed; rendered candidate was not added.".into();
                } else {
                    self.pack_notice = match self.recorder.append_imported_audio(track, &samples, 48_000, Self::now_ms()) {
                        Ok(_) => "Drum layer added. It auditions through normal track playback; use the layer mute control to silence it. Handoffs carry the rendered audio.".into(),
                        Err(error) => error,
                    };
                }
                self.project_status = ProjectStatus::Idle;
            },

            ProjectUpdate::Shared(update) => {
                self.apply_shared_update(update, pending.saved_revision);
            },
            ProjectUpdate::Saved {
                path,
                saved_head,
                incomplete,
            } => {
                let Some(revision) = pending.saved_revision else {
                    return;
                };
                if revision.bundle.history.head != saved_head {
                    self.continue_after_save = false;
                    self.project_status = ProjectStatus::Error("save revision mismatch".into());
                    return;
                }
                if self.shared.ready {
                    self.project_status = if incomplete {
                        ProjectStatus::IncompleteCopy
                    } else {
                        ProjectStatus::Exported(path)
                    };
                    return;
                }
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
            },
            ProjectUpdate::Opened { path, loaded } => {
                self.shared.loaded = None;
                self.loaded_project = Some((path, loaded));
                if self.preservation.is_none() {
                    self.preservation = Some(Preservation::Open);
                    self.retry_preservation();
                }
            },
            ProjectUpdate::Exported { path } => {
                self.pack_notice = format!("Exported {}", path.display());
                self.project_status = ProjectStatus::Exported(path);
            },
            ProjectUpdate::HandoffWritten { path } => {
                self.project_status = ProjectStatus::HandedOff(path);
            },
            ProjectUpdate::HandoffReceived { received } => {
                self.project_status =
                    ProjectStatus::HandoffReceived(key_fingerprint(&received.sender));
                self.incoming = Some(received);
            },
            ProjectUpdate::Failed { action, message } => {
                if matches!(action, "load kit" | "export MIDI" | "render drum layer") {
                    self.pack_notice = format!("{action}: {message}");
                }
                self.continue_after_save = false;
                self.project_status = ProjectStatus::Error(format!("{action}: {message}"));
            },
        }
    }

    pub(crate) fn is_dirty(&self) -> bool {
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
            Some(Preservation::Restart) => "restarting Hocket",
            None => return String::new(),
        };
        let message = if self.is_recording() {
            format!("Stop capture before {action}, then Retry. Your live capture is retained.")
        } else if self.is_project_io_active() {
            format!("Wait for project I/O before {action}, then Retry.")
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

    pub fn request_project_close(&mut self) -> bool {
        if !self.is_recording() && !self.is_project_io_active()
            && self.close_approval.as_ref().is_some_and(|r| r.matches(&self.recorder))
        {
            return true;
        }
        self.close_approval = None;
        if self.preservation.is_none() {
            self.preservation = Some(Preservation::Close);
        }
        if matches!(self.preservation, Some(Preservation::Close | Preservation::Restart)) {
            self.retry_preservation();
        }
        self.close_approval.is_some()
    }

    pub fn project_close_ready(&self) -> bool {
        self.close_approval.is_some()
    }

    pub fn wait_for_appearance_close(&mut self) {
        self.close_approval = None;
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
        if self.is_recording() || self.is_project_io_active() || (!discard && self.is_dirty()) {
            return;
        }
        let Some(intent) = self.preservation.take() else { return; };
        self.continue_after_save = false;
        match intent {
            Preservation::Close => {
                self.close_approval = Some(ProjectRevision::current(&self.recorder));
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
                let Some((path, loaded)) = self.loaded_project.take() else { return; };
                self.stop_all();
                self.retire_project_work();
                let unavailable = loaded.unavailable_media();
                self.recorder.replace_project(
                    loaded.bundle.session, loaded.bundle.history, loaded.media, unavailable,
                );
                self.recorder.audio_pack = loaded.bundle.audio_pack;
                self.pack_notice.clear();
                self.stand_on_loaded(path);
                self.saved_revision = ProjectRevision::current(&self.recorder);
                self.project_status = ProjectStatus::Saved;
                self.resync_tempo();
                self.reconcile_all_playback();
            },
            Preservation::Restart => {
                self.preservation = Some(Preservation::Restart);
                self.close_approval = Some(ProjectRevision::current(&self.recorder));
            },
        }
    }

    pub fn apply_restart_after_close_guard(&mut self) -> bool {
        if self.is_recording() || self.is_project_io_active()
            || !self.close_approval.as_ref().is_some_and(|r| r.matches(&self.recorder))
        {
            return false;
        }
        if matches!(self.preservation, Some(Preservation::Restart)) {
            self.preservation = None;
            self.close_approval = None;
            self.update_worker.command(crate::update::worker::UpdateCommand::ApplyAndRestart);
            return true;
        }
        false
    }

    pub(crate) fn now_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    pub fn input_device_options(&self) -> Vec<String> {
        audio_device_options(&self.audio_devices.inputs)
    }

    pub fn output_device_options(&self) -> Vec<String> {
        audio_device_options(&self.audio_devices.outputs)
    }

    pub fn tick(&mut self) {
        let now = Instant::now();
        let delta = now
            .duration_since(self.last_meter_tick)
            .as_secs_f32()
            .clamp(0.0, 0.25);
        self.last_meter_tick = now;
        self.apply_audio_device_selection();
        self.recorder
            .service(&mut self.audio, Self::now_ms(), delta);
        self.take_late_audio();
        if let Some(error) = self.audio.take_device_failure() {
            self.restart_audio_devices(self.applied_audio_input, self.applied_audio_output);
            self.audio_status = format!("{error}; {}", self.audio_status);
            self.recorder.report_audio_status(self.audio_status.clone());
        }
    }

    fn apply_audio_device_selection(&mut self) {
        let input = self.audio_input_select.selected;
        let output = self.audio_output_select.selected;
        if input == self.applied_audio_input && output == self.applied_audio_output {
            return;
        }
        if self.is_recording() {
            self.audio_input_select.selected = self.applied_audio_input;
            self.audio_output_select.selected = self.applied_audio_output;
            self.audio_status = "stop capture before changing audio".to_string();
            self.recorder.report_audio_status(self.audio_status.clone());
            return;
        }

        self.stop_all();
        self.restart_audio_devices(input, output);
    }

    fn restart_audio_devices(&mut self, input: usize, output: usize) {
        self.recorder.audio_restarted();
        let selection = AudioDeviceSelection {
            input_id: selected_device_id(&self.audio_devices.inputs, input),
            output_id: selected_device_id(&self.audio_devices.outputs, output),
        };
        match self.audio.restart(&selection) {
            Ok(()) => {
                self.applied_audio_input = input;
                self.applied_audio_output = output;
                self.audio_status = "audio switched".into();
            },
            Err(error) => {
                self.audio_input_select.selected = 0;
                self.audio_output_select.selected = 0;
                self.applied_audio_input = 0;
                self.applied_audio_output = 0;
                match self.audio.restart(&AudioDeviceSelection::default()) {
                    Ok(()) => {
                        self.audio_status =
                            format!("audio switch failed: {error}; restored default");
                    },
                    Err(fallback) => {
                        self.audio_status = format!("audio unavailable: {error}; {fallback}")
                    },
                }
            },
        }
        self.recorder.report_audio_status(self.audio_status.clone());
    }
}

fn ensure_extension(mut path: PathBuf, extension: &str) -> PathBuf {
    if path.extension().is_none() {
        path.set_extension(extension);
    }
    path
}

fn key_fingerprint(key: &Ed25519PublicKey) -> String {
    key.to_bytes()
        .iter()
        .take(6)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn audio_device_options(devices: &[hocket_engine::AudioDevice]) -> Vec<String> {
    std::iter::once("System default".to_string())
        .chain(devices.iter().map(|device| {
            if device.is_default {
                format!("{} (default)", device.name)
            } else {
                device.name.clone()
            }
        }))
        .collect()
}

fn selected_device_id(devices: &[hocket_engine::AudioDevice], selected: usize) -> Option<String> {
    devices
        .get(selected.checked_sub(1)?)
        .map(|device| device.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_highlight_moves_without_switching_the_input_device() {
        use cambium_genet_winit_host::{KeyPress, NamedKey};
        use taproot::Selector;

        let dir = tempfile::tempdir().unwrap();
        let mut host = crate::appearance_tests::mounted(&dir);
        host.update(|state| {
            state.audio_input_select.label = "Microphone".into();
            state.audio_devices.inputs.push(hocket_engine::AudioDevice {
                id: "input-1".into(),
                name: "Studio input".into(),
                is_default: false,
            });
        });
        assert!(host.click_on(&Selector::class("select-box").with_attr("aria-label", "Microphone")));
        host.press_key(&KeyPress::named(NamedKey::ArrowDown));
        assert_eq!(host.state().audio_input_select.selected, 0);
        assert_eq!(host.state().audio_input_select.highlighted(), Some(1));
        let rows =
            host.with_dom(|dom| taproot::matching_classes(dom, &Selector::class("select-option")));
        let background = |i: usize| host.computed_value(rows[i], "background-color").unwrap();
        assert_ne!(background(0), background(1));
    }

    #[test]
    fn device_options_reserve_zero_for_the_system_default() {
        let devices = vec![hocket_engine::AudioDevice {
            id: "input-1".to_string(),
            name: "Studio input".to_string(),
            is_default: true,
        }];
        assert_eq!(
            audio_device_options(&devices),
            vec!["System default", "Studio input (default)"]
        );
        assert_eq!(selected_device_id(&devices, 0), None);
        assert_eq!(selected_device_id(&devices, 1).as_deref(), Some("input-1"));
    }
}

impl std::ops::Deref for AppState {
    type Target = Recorder;
    fn deref(&self) -> &Recorder {
        &self.recorder
    }
}
impl std::ops::DerefMut for AppState {
    fn deref_mut(&mut self) -> &mut Recorder {
        &mut self.recorder
    }
}

#[cfg(test)]
#[path = "project_correlation_tests.rs"]
mod project_correlation_tests;

#[cfg(test)]
#[path = "native_lifecycle_tests.rs"]
mod native_lifecycle_tests;
