#![forbid(unsafe_code)]

mod appearance;
mod appearance_host;
#[cfg(test)]
mod appearance_tests;
mod appearance_view;
#[cfg(test)]
mod capture_export_tests;
mod diagnostics;
#[cfg(test)]
mod diagnostics_worker_tests;
mod headed_receipt;
mod recovery;
mod scenario;
mod selected_clip;
mod session;
mod voice;

use cambium_genet_winit_host::{
    AppCtx, CloseDisposition, FocusedTextSlot, HostFont, HostHooks, HostOptions, Init, Key,
    KeyPress, NamedKey, Runner, WindowFrame, run,
};
use fetch::Fetch;
use headed_receipt::HeadedReceipt;
use layout_dom_api::LayoutDom;
use redshank_cache::EpisodeCache;
use redshank_feed::FeedImport;
use redshank_model::{
    Annotation, AnnotationId, AudioCaptureHost, CaptureAnchor, CapturePlaybackBehavior, ItemId,
    LibraryItem, MediaSource, NoteBody, RedshankModel,
};
use redshank_playback::{PlaybackCommand, PlaybackRuntime, PlaybackState, PreviewState, own_fetch};
use redshank_storage::{JsonDirectoryStore, ModelStore};
use redshank_surfaces::{
    CompactCommand, FONTS, Layout, Recording, RedshankSurfaceState, TextCapture, TransportState,
};
use session::{HostFacts, Session};
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use voice::LocalVoiceCapture;

use appearance::{Child, DesktopState, Logic};
type AppRunner = Runner<DesktopState, Logic, Child>;
type Context<'a> = AppCtx<'a, DesktopState, Logic, Child>;

fn data_directory() -> PathBuf {
    if let Some(path) = std::env::var_os("REDSHANK_DATA_DIR") {
        return path.into();
    }
    if let Some(path) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(path).join("Redshank");
    }
    if let Some(path) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(path).join("redshank");
    }
    if let Some(path) = std::env::var_os("HOME") {
        return PathBuf::from(path).join(".local/share/redshank");
    }
    PathBuf::from("redshank-data")
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

const MAX_TRANSCRIPT_BYTES: u64 = 4 * 1024 * 1024;

fn fetch_and_import_feed(
    fetch: &dyn Fetch,
    requested_url: &str,
    settings: &redshank_model::ListenerSettings,
) -> Result<FeedImport, String> {
    let max_bytes = settings.effective_feed_max_bytes();
    let body = fetch
        .read_all(
            requested_url,
            Some("application/rss+xml, application/atom+xml, application/xml, text/xml"),
            max_bytes,
        )
        .map_err(|error| match error {
            fetch::FetchError::TooLarge { .. } => {
                format!(
                    "Podcast feed exceeds the {} MiB feed size limit; adjust it in Settings",
                    max_bytes / (1024 * 1024)
                )
            },
            other => format!("Could not fetch podcast feed: {other}"),
        })?;
    let text = String::from_utf8(body.bytes)
        .map_err(|_| "Podcast feed is not valid UTF-8 XML".to_owned())?;
    redshank_feed::import(&text, &body.facts.final_url, now_ms())
        .map_err(|error| format!("Could not import podcast feed: {error}"))
}

fn fetch_transcript(
    fetch: &dyn Fetch,
    resource: redshank_model::FeedTranscript,
) -> Result<redshank_model::SavedTranscript, String> {
    let url = url::Url::parse(&resource.url).map_err(|e| e.to_string())?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Transcript requires HTTP or HTTPS".into());
    }
    let body = fetch
        .read_all(&resource.url, Some("text/vtt"), MAX_TRANSCRIPT_BYTES)
        .map_err(|e| format!("Could not fetch transcript: {e}"))?;
    let source = String::from_utf8(body.bytes).map_err(|_| "Transcript is not UTF-8")?;
    let parsed = timed_text::parse(&source)?;
    if parsed.cues.is_empty() {
        return Err("Transcript contains no supported timed cues".into());
    }
    Ok(redshank_model::SavedTranscript {
        resource,
        final_url: body.facts.final_url,
        retrieved_at_ms: now_ms(),
        source,
    })
}

enum IoReply {
    RecoveryPicked(Option<PathBuf>),
    RecoveryCopied(Result<PathBuf, String>),
    Aligned {
        id: AnnotationId,
        result: Result<Box<redshank_model::DerivedPosition>, String>,
    },
    TranscriptFetched {
        id: ItemId,
        result: Result<redshank_model::SavedTranscript, String>,
    },
    Saved {
        revision: u64,
        result: Result<(), String>,
        execution: Option<apparatus_core::RecordRef>,
    },
    Opened(Option<PathBuf>),
    Cached {
        id: ItemId,
        result: Result<MediaSource, String>,
    },
    FeedFetched {
        requested_url: String,
        result: Result<FeedImport, String>,
    },
    CacheRemoved {
        id: ItemId,
        result: Result<bool, String>,
    },
    VoiceRemoved(Result<bool, String>),
    Exported {
        path: PathBuf,
        result: Result<(), String>,
    },
}

struct SaveRequest {
    revision: u64,
    model: RedshankModel,
    request: Option<apparatus_core::RecordRef>,
}

/// Serial persistence is kept off the UI and audio threads. At most one save
/// is in flight; the next request contains the latest complete model.
struct Persistence {
    requests: Option<mpsc::Sender<SaveRequest>>,
    replies: mpsc::Receiver<IoReply>,
    reply_sender: mpsc::Sender<IoReply>,
    revision: u64,
    durable: u64,
    in_flight: Option<u64>,
    failed: bool,
    // Separate from transient save failure: neither an edit nor close/retry
    // can authorize replacement of a store that failed restoration.
    recovery_error: Option<String>,
    diagnostics: diagnostics::Diagnostics,
}

impl Persistence {
    fn restore(store: JsonDirectoryStore) -> (RedshankModel, Self) {
        match store.load() {
            Ok(model) => (model.unwrap_or_default(), Self::start(store)),
            Err(error) => {
                let (reply_sender, replies) = mpsc::channel();
                eprintln!("Listener recovery failed: {error:?}");
                let detail = match &error {
                    redshank_storage::StoreError::NoValidGeneration { paths } => {
                        format!("{} saved generations could not be restored", paths.len())
                    },
                    redshank_storage::StoreError::Io(error) => {
                        format!("storage could not be read: {error}")
                    },
                    redshank_storage::StoreError::Encode(error) => {
                        format!("saved state could not be decoded: {error}")
                    },
                };
                let notice = format!(
                    "Not saved: listener recovery failed ({detail}). Changes stay in memory; \
                     existing state is preserved. Save a recovery copy to a new directory to retain this session."
                );
                // There is no storage worker or save sender in this session.
                // Other asynchronous listening replies still use this channel.
                (
                    RedshankModel::default(),
                    Self {
                        requests: None,
                        replies,
                        reply_sender,
                        revision: 0,
                        durable: 0,
                        in_flight: None,
                        failed: true,
                        recovery_error: Some(notice),
                        diagnostics: diagnostics::Diagnostics::from_env(),
                    },
                )
            },
        }
    }

    fn start(store: JsonDirectoryStore) -> Self {
        Self::start_with_diagnostics(store, diagnostics::Diagnostics::from_env())
    }

    fn start_with_diagnostics(
        store: JsonDirectoryStore,
        diagnostics: diagnostics::Diagnostics,
    ) -> Self {
        let (requests, receiver) = mpsc::channel::<SaveRequest>();
        let (reply_sender, replies) = mpsc::channel();
        let worker_reply = reply_sender.clone();
        let worker_diagnostics = diagnostics.clone();
        thread::Builder::new()
            .name("redshank-storage".into())
            .spawn(move || {
                while let Ok(request) = receiver.recv() {
                    let started = worker_diagnostics.record(
                        diagnostics::SaveObservation::new(
                            diagnostics::Phase::ExecutionStarted,
                            request.revision,
                        ),
                        request.request,
                    );
                    let saved = store.save(&request.model);
                    let kind = match &saved {
                        Ok(()) => diagnostics::ResultKind::Success,
                        Err(redshank_storage::StoreError::Io(_)) => {
                            diagnostics::ResultKind::IoFailure
                        },
                        Err(redshank_storage::StoreError::Encode(_)) => {
                            diagnostics::ResultKind::EncodeFailure
                        },
                        Err(redshank_storage::StoreError::NoValidGeneration { .. }) => {
                            diagnostics::ResultKind::Failure
                        },
                    };
                    let mut observation = diagnostics::SaveObservation::new(
                        diagnostics::Phase::ExecutionFinished,
                        request.revision,
                    );
                    observation.result = Some(kind);
                    let execution = worker_diagnostics.record(observation, started);
                    let result =
                        saved.map_err(|error| format!("Could not save listener state: {error:?}"));
                    if worker_reply
                        .send(IoReply::Saved {
                            revision: request.revision,
                            result,
                            execution,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .expect("spawn Redshank storage worker");
        Self {
            requests: Some(requests),
            replies,
            reply_sender,
            revision: 0,
            durable: 0,
            in_flight: None,
            failed: false,
            recovery_error: None,
            diagnostics,
        }
    }

    fn changed(&mut self) {
        self.revision += 1;
        self.failed = self.recovery_error.is_some();
        let mut observation = diagnostics::SaveObservation::new(
            diagnostics::Phase::DirtyRevisionObserved,
            self.revision,
        );
        observation.dirty_revision = Some(self.revision);
        observation.durable_revision = Some(self.durable);
        observation.in_flight_revision = self.in_flight;
        self.diagnostics.record(observation, None);
    }

    fn flush(&mut self, model: &RedshankModel) -> Result<(), String> {
        if let Some(error) = &self.recovery_error {
            return Err(error.clone());
        }
        if self.revision == self.durable || self.in_flight.is_some() || self.failed {
            return Ok(());
        }
        let mut observation =
            diagnostics::SaveObservation::new(diagnostics::Phase::DispatchRequested, self.revision);
        observation.dirty_revision = Some(self.revision);
        observation.durable_revision = Some(self.durable);
        let request = self.diagnostics.record(observation, None);
        let result = self
            .requests
            .as_ref()
            .expect("admitted persistence has a storage worker")
            .send(SaveRequest {
                revision: self.revision,
                model: model.clone(),
                request: request.clone(),
            })
            .map_err(|_| "The storage worker stopped; listener changes remain unsaved".to_owned());
        let phase = if result.is_ok() {
            diagnostics::Phase::DispatchAccepted
        } else {
            diagnostics::Phase::DispatchRejected
        };
        self.diagnostics.record(
            diagnostics::SaveObservation::new(phase, self.revision),
            request,
        );
        result?;
        self.in_flight = Some(self.revision);
        Ok(())
    }

    #[cfg(test)]
    fn acknowledge(&mut self, revision: u64, result: &Result<(), String>) {
        self.acknowledge_with_cause(revision, result, None);
    }

    fn acknowledge_with_cause(
        &mut self,
        revision: u64,
        result: &Result<(), String>,
        execution: Option<apparatus_core::RecordRef>,
    ) {
        if self.recovery_error.is_some() {
            return;
        }
        self.in_flight = None;
        match result {
            Ok(()) => {
                self.durable = revision;
                self.failed = false;
            },
            Err(_) => self.failed = true,
        }
        let mut observation =
            diagnostics::SaveObservation::new(diagnostics::Phase::SaveReplyHandled, revision);
        observation.result = Some(if result.is_ok() {
            diagnostics::ResultKind::Success
        } else {
            diagnostics::ResultKind::Failure
        });
        observation.dirty_revision = Some(self.revision);
        observation.durable_revision = Some(self.durable);
        self.diagnostics.record(observation, execution);
    }
}

struct SavedDraft {
    revision: u64,
    id: AnnotationId,
    anchor: CaptureAnchor,
    text: String,
}

struct PendingCacheRemoval {
    revision: u64,
    id: ItemId,
    path: PathBuf,
}

struct VoiceSession {
    anchor: CaptureAnchor,
    resume_playback: bool,
    note_id: Option<AnnotationId>,
}

struct PendingVoiceRemoval {
    revision: u64,
    blob_id: String,
}

struct PendingTranscript {
    id: ItemId,
    removed: bool,
}

struct PendingNoteOpen {
    token: u64,
    id: redshank_model::AnnotationId,
    approximate: bool,
    play: bool,
    span: bool,
}

struct Desktop {
    /// The one fetch handle: streaming, downloads and feeds share its policy.
    fetch: Arc<dyn Fetch>,
    /// The last logical size the layout rule ran at; it runs again only on resize,
    /// so a SetLayout choice survives until the window changes shape.
    last_size: Option<(f32, f32)>,
    session: Session,
    runtime: PlaybackRuntime,
    persistence: Persistence,
    dialog_pending: bool,
    cache_pending: Option<ItemId>,
    cache_removals: Vec<PendingCacheRemoval>,
    cache_removals_in_flight: usize,
    voice_capture: LocalVoiceCapture,
    voice_session: Option<VoiceSession>,
    /// A capture is holding the output ducked; lifted once no capture is open.
    ducked: bool,
    voice_save_revision: Option<u64>,
    voice_removals: Vec<PendingVoiceRemoval>,
    voice_removals_in_flight: usize,
    feed_pending: Option<String>,
    /// Actual refresh failures, separate from successful parser diagnostics.
    feed_failures: std::collections::BTreeMap<String, String>,
    transcript_pending: Option<PendingTranscript>,
    /// A span being auditioned; playback pauses once it passes the stop.
    span_stop_ms: Option<u64>,
    pending_note_open: Option<PendingNoteOpen>,
    /// Progress and span stopping wait for this exact seek request.
    pending_note_seek: Option<u64>,
    next_note_seek: u64,
    alignment_pending: Option<AnnotationId>,
    microphone_label: Option<String>,
    ontology: Result<redshank_model::ontology::Profile, String>,
    export_pending: bool,
    data_root: PathBuf,
    closing: bool,
    recovery: recovery::Recovery,
    saved_draft: Option<SavedDraft>,
    receipt: Option<HeadedReceipt>,
    last_progress: Instant,
    last_projection: Instant,
    /// The item the last projection was for; a change reseeds the open cluster.
    projected_item: Option<ItemId>,
}

impl Desktop {
    /// Product work that a scenario's `wait` must not outrun. Listening itself
    /// remains interactive and is not a reason to wait forever.
    fn scenario_busy(&self) -> bool {
        let snapshot = self.runtime.snapshot();
        self.dialog_pending
            || self.cache_pending.is_some()
            || (self.persistence.recovery_error.is_none() && !self.cache_removals.is_empty())
            || self.cache_removals_in_flight > 0
            || (self.persistence.recovery_error.is_none() && !self.voice_removals.is_empty())
            || self.voice_removals_in_flight > 0
            || self.feed_pending.is_some()
            || self.transcript_pending.is_some()
            || self.alignment_pending.is_some()
            || self.export_pending
            || self.recovery.copying
            || self.pending_note_open.is_some()
            || self.pending_note_seek.is_some()
            || self.persistence.in_flight.is_some()
            || (!self.session.matches(&snapshot) && self.session.selected.is_some())
            || snapshot.state == PlaybackState::Loading
    }

    fn schedule_durable_cache_removals(&mut self, revision: u64, state: &mut RedshankSurfaceState) {
        let mut waiting = Vec::new();
        for removal in self.cache_removals.drain(..) {
            if removal.revision > revision {
                waiting.push(removal);
                continue;
            }
            let still_shared = self.session.model.library.values().any(|item| {
                matches!(item.source(), MediaSource::Cached { path, .. } if std::path::Path::new(path) == removal.path.as_path())
            });
            if still_shared {
                state.notice =
                    Some("Offline download removed; shared cache object retained".into());
                continue;
            }
            let cache = EpisodeCache::new(
                self.data_root.join("cache"),
                self.session.model.settings.cache_budget_bytes,
                self.fetch.clone(),
            );
            let sender = self.persistence.reply_sender.clone();
            let id = removal.id;
            let path = removal.path;
            match thread::Builder::new()
                .name("redshank-cache-remove".into())
                .spawn(move || {
                    let result = cache
                        .remove_cached_path(&path)
                        .map_err(|error| error.to_string());
                    let _ = sender.send(IoReply::CacheRemoved { id, result });
                }) {
                Ok(_) => self.cache_removals_in_flight += 1,
                Err(error) => {
                    state.notice = Some(format!("Could not start cache removal: {error}"));
                },
            }
        }
        self.cache_removals = waiting;
    }

    fn schedule_durable_voice_removals(&mut self, revision: u64, state: &mut RedshankSurfaceState) {
        let mut waiting = Vec::new();
        for removal in self.voice_removals.drain(..) {
            if removal.revision > revision {
                waiting.push(removal);
                continue;
            }
            let still_shared = self.session.model.annotations.values().any(|note| {
                matches!(&note.body, NoteBody::Audio { blob_id, .. } if blob_id == &removal.blob_id)
            });
            if still_shared {
                continue;
            }
            let sender = self.persistence.reply_sender.clone();
            let data_root = self.data_root.clone();
            let blob_id = removal.blob_id;
            match thread::Builder::new()
                .name("redshank-voice-remove".into())
                .spawn(move || {
                    let result = LocalVoiceCapture::remove_blob(&data_root, &blob_id);
                    let _ = sender.send(IoReply::VoiceRemoved(result));
                }) {
                Ok(_) => self.voice_removals_in_flight += 1,
                Err(error) => {
                    state.notice = Some(format!("Could not start voice-note removal: {error}"));
                },
            }
        }
        self.voice_removals = waiting;
    }

    fn next_annotation_id(&self) -> AnnotationId {
        let mut suffix = self.session.model.annotations.len();
        loop {
            let id = AnnotationId(format!("note:{}:{suffix}", now_ms()));
            if !self.session.model.annotations.contains_key(&id) {
                return id;
            }
            suffix += 1;
        }
    }

    fn fetch_feed(
        &mut self,
        state: &mut RedshankSurfaceState,
        requested_url: String,
    ) -> Result<(), String> {
        if self.feed_pending.is_some() {
            return Err("Another podcast feed is still refreshing".into());
        }
        if !requested_url.starts_with("http://") && !requested_url.starts_with("https://") {
            return Err("Podcast subscriptions require an HTTP or HTTPS feed URL".into());
        }
        let sender = self.persistence.reply_sender.clone();
        let worker_url = requested_url.clone();
        let fetch = self.fetch.clone();
        let settings = self.session.model.settings.clone();
        thread::Builder::new()
            .name("redshank-feed".into())
            .spawn(move || {
                let result = fetch_and_import_feed(fetch.as_ref(), &worker_url, &settings);
                let _ = sender.send(IoReply::FeedFetched {
                    requested_url: worker_url,
                    result,
                });
            })
            .map_err(|error| format!("Could not start feed refresh: {error}"))?;
        self.feed_pending = Some(requested_url);
        state.notice = Some("Refreshing podcast feedâ€¦".into());
        Ok(())
    }

    /// Facts the projection cannot derive from the model or the snapshot.
    fn host_facts(&self) -> HostFacts {
        HostFacts {
            now_ms: now_ms(),
            recording: self.voice_session.as_ref().and_then(|voice| {
                self.voice_capture.progress().map(|progress| Recording {
                    elapsed_ms: progress.duration_ms(),
                    anchor_ms: voice.anchor.offset_ms,
                    paused_for_capture: voice.resume_playback,
                })
            }),
            microphone_label: self.microphone_label.clone(),
        }
    }

    fn project(
        &mut self,
        state: &mut RedshankSurfaceState,
        snapshot: &redshank_playback::PlaybackSnapshot,
    ) {
        let facts = self.host_facts();
        self.session.project(state, snapshot, &facts);
        state.compact.voice_capture_active = self
            .voice_capture
            .progress()
            .is_some_and(|progress| !progress.stopped);
        state.note_clip_export_available = true;
        self.project_recovery(state);
        for feed in &mut state.feeds {
            feed.failure = self.feed_failures.get(&feed.feed_url).cloned();
        }
        if let Some(id) = &self.alignment_pending {
            state
                .note_alignments
                .insert(id.clone(), redshank_surfaces::NoteAlignment::Running);
        }
        // The notes the listener is inside open first; every other cluster is
        // shut. Seeded once per selection so a later collapse sticks.
        if self.projected_item != self.session.selected {
            self.projected_item = self.session.selected.clone();
            state.seed_expanded_clusters();
        }
    }

    fn send(&self, command: PlaybackCommand) -> Result<(), String> {
        self.runtime
            .command(command)
            .map_err(|error| error.to_string())
    }

    /// Lower the output to the settings' duck level for a capture.
    fn duck(&mut self) -> Result<(), String> {
        self.send(PlaybackCommand::Duck(
            self.session.model.settings.duck_volume_percent,
        ))?;
        self.ducked = true;
        Ok(())
    }

    /// Lift the duck once no capture is open. Captures end in many places
    /// (save, cancel, item removal, a durable save landing, close), so the
    /// lift is decided from the state after each batch rather than at each.
    fn settle_duck(&mut self, state: &RedshankSurfaceState) {
        if self.ducked
            && state.text_capture.is_none()
            && self
                .voice_capture
                .progress()
                .is_none_or(|progress| progress.stopped)
            && self.send(PlaybackCommand::Unduck).is_ok()
        {
            self.ducked = false;
        }
    }

    fn select(&mut self, id: ItemId) -> Result<(), String> {
        self.pending_note_open = None;
        self.span_stop_ms = None;
        self.pending_note_seek = None;
        for command in self
            .session
            .select(id, &self.runtime.snapshot(), now_ms())?
        {
            self.send(command)?;
        }
        self.persistence.changed();
        Ok(())
    }

    fn open(&mut self, path: PathBuf) -> Result<(), String> {
        let path = path
            .to_str()
            .ok_or("This file path cannot be stored as Unicode")?
            .to_owned();
        let id = ItemId(format!("local:{path}"));
        if !self.session.model.library.contains_key(&id) {
            let title = PathBuf::from(&path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Local audio")
                .to_owned();
            self.session
                .model
                .add_item(LibraryItem::LocalAudio {
                    id: id.clone(),
                    title,
                    source: MediaSource::Local { path },
                })
                .map_err(|e| format!("Could not add file: {e:?}"))?;
        }
        self.session
            .model
            .enqueue(&id)
            .map_err(|e| format!("Could not queue file: {e:?}"))?;
        self.select(id)
    }

    fn open_url(&mut self, url: String) -> Result<(), String> {
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return Err("Remote audio URLs must use HTTP or HTTPS".into());
        }
        let id = ItemId(format!("remote:{url}"));
        if !self.session.model.library.contains_key(&id) {
            let title = url
                .split(['?', '#'])
                .next()
                .and_then(|value| value.rsplit('/').find(|part| !part.is_empty()))
                .unwrap_or("Remote audio")
                .to_owned();
            self.session
                .model
                .add_item(LibraryItem::DirectAudio {
                    id: id.clone(),
                    title,
                    source: MediaSource::Enclosure { url },
                })
                .map_err(|e| format!("Could not add URL: {e:?}"))?;
        }
        self.session
            .model
            .enqueue(&id)
            .map_err(|e| format!("Could not queue URL: {e:?}"))?;
        self.select(id)
    }

    fn begin_note(&mut self, state: &mut RedshankSurfaceState) -> Result<(), String> {
        if state.text_capture.is_some() {
            return Err("Save or cancel the current note first".into());
        }
        let anchor = self.session.capture(&self.runtime.snapshot())?;
        match self.session.model.settings.capture_playback {
            CapturePlaybackBehavior::Pause => self.send(PlaybackCommand::Pause)?,
            CapturePlaybackBehavior::Continue => {},
            CapturePlaybackBehavior::Duck => self.duck()?,
        }
        state.editing_note = None;
        state.text_capture = Some(TextCapture {
            anchor,
            draft: String::new(),
            end_offset_ms: None,
        });
        state.set_text_draft("");
        Ok(())
    }

    fn save_note(
        &mut self,
        state: &mut RedshankSurfaceState,
        anchor: CaptureAnchor,
        text: String,
    ) -> Result<(), String> {
        if text.trim().is_empty() {
            return Err("Write a note before saving".into());
        }
        if state
            .text_capture
            .as_ref()
            .is_none_or(|capture| capture.anchor != anchor)
        {
            return Err("The note's capture target changed; its draft was retained".into());
        }
        let id = state
            .editing_note
            .clone()
            .unwrap_or_else(|| self.next_annotation_id());
        if let Some(existing) = self.session.model.annotations.get(&id) {
            if existing.target != anchor {
                return Err("The edited note does not match this capture target".into());
            }
            self.session
                .model
                .update_text_annotation(&id, text.clone())
                .map_err(|e| format!("Could not edit note: {e:?}"))?;
        } else {
            self.session
                .model
                .add_text_annotation(id.clone(), anchor.clone(), text.clone(), now_ms())
                .map_err(|e| format!("Could not add note: {e:?}"))?;
        }
        state.editing_note = Some(id.clone());
        self.persistence.changed();
        self.saved_draft = Some(SavedDraft {
            revision: self.persistence.revision,
            id,
            anchor,
            text,
        });
        state.notice = Some("Saving noteâ€¦".into());
        Ok(())
    }

    fn begin_voice_note(&mut self, state: &mut RedshankSurfaceState) -> Result<(), String> {
        if state.text_capture.is_some() {
            return Err("Save or cancel the current text note first".into());
        }
        if self.voice_session.is_some() {
            return Err("A voice note is already recording".into());
        }
        let snapshot = self.runtime.snapshot();
        if snapshot.preview.as_ref().is_some_and(|preview| {
            matches!(preview.state, PreviewState::Loading | PreviewState::Playing)
        }) {
            return Err("Stop the playing voice note before recording another".into());
        }
        let anchor = self.session.capture(&snapshot)?;
        let resume_playback = match self.session.model.settings.capture_playback {
            CapturePlaybackBehavior::Pause => {
                let was_playing = snapshot.state == PlaybackState::Playing;
                self.send(PlaybackCommand::Pause)?;
                was_playing && self.session.model.settings.resume_after_capture
            },
            CapturePlaybackBehavior::Continue => false,
            CapturePlaybackBehavior::Duck => {
                self.duck()?;
                false
            },
        };
        if let Err(error) = self.voice_capture.begin_capture() {
            if resume_playback {
                let _ = self.send(PlaybackCommand::Play);
            }
            return Err(error);
        }
        self.voice_session = Some(VoiceSession {
            anchor,
            resume_playback,
            note_id: None,
        });
        state.compact.voice_capture_active = true;
        state.notice = Some("Recording voice noteâ€¦ release to save".into());
        Ok(())
    }

    fn finish_voice_note(&mut self, state: &mut RedshankSurfaceState) -> Result<(), String> {
        let Some(capture) = self.voice_session.as_ref() else {
            // A release queued before an automatic limit/save completion is
            // harmless once that exact capture has already finished.
            return Ok(());
        };
        let anchor = capture.anchor.clone();
        let previous_id = capture.note_id.clone();
        self.voice_capture.stop()?;
        state.compact.voice_capture_active = false;
        let resume_error = self.resume_after_voice_stop().err();
        self.settle_duck(state);
        let body = self
            .voice_capture
            .finish_capture()
            .map_err(|error| self.retained_voice_notice(&error))?;
        let id = previous_id.unwrap_or_else(|| self.next_annotation_id());
        if let Some(existing) = self.session.model.annotations.get(&id) {
            if existing.target != anchor || existing.body != body {
                return Err(self
                    .retained_voice_notice("The pending voice note changed before it was saved"));
            }
        } else {
            let privacy = self.session.model.settings.note_privacy;
            if let Err(error) = self.session.model.add_annotation(Annotation {
                id: id.clone(),
                target: anchor,
                body,
                created_at_ms: now_ms(),
                privacy,
            }) {
                return Err(
                    self.retained_voice_notice(&format!("Could not add voice note: {error:?}"))
                );
            }
            self.persistence.changed();
            self.voice_session
                .as_mut()
                .expect("capture remains owned")
                .note_id = Some(id);
        }
        self.voice_save_revision = Some(self.persistence.revision);
        self.persistence.failed = false;
        self.persistence
            .flush(&self.session.model)
            .map_err(|error| self.retained_voice_notice(&error))?;
        state.notice = Some(format!(
            "{}Saving voice note; captured audio stays here until saving succeeds.",
            self.voice_limit_notice()
        ));
        if let Some(error) = resume_error {
            state.notice = Some(format!(
                "{} Playback could not resume: {error}",
                state.notice.as_deref().unwrap_or_default()
            ));
        }
        Ok(())
    }

    fn resume_after_voice_stop(&mut self) -> Result<(), String> {
        let resume = self.voice_session.as_mut().and_then(|capture| {
            std::mem::take(&mut capture.resume_playback).then(|| capture.anchor.item_id.clone())
        });
        if resume
            .as_ref()
            .is_some_and(|item| self.session.selected.as_ref() == Some(item))
        {
            self.send(PlaybackCommand::Play)?;
        }
        Ok(())
    }

    fn voice_limit_notice(&self) -> String {
        self.voice_capture
            .progress()
            .filter(|progress| progress.limit_reached)
            .map_or_else(String::new, |progress| {
                format!(
                    "Recording stopped at the {} limit. ",
                    redshank_surfaces::format_time(progress.duration_ms())
                )
            })
    }

    fn retained_voice_notice(&self, error: &str) -> String {
        format!(
            "{}{error}. Captured audio and its original target are retained. Finish retries saving; Cancel discards this capture.",
            self.voice_limit_notice()
        )
    }

    /// Discard a recording without saving it, restoring playback if it paused.
    fn cancel_voice_note(&mut self, state: &mut RedshankSurfaceState) -> Result<(), String> {
        let Some(capture) = self.voice_session.take() else {
            return Ok(());
        };
        state.compact.voice_capture_active = false;
        let cancelled = self.voice_capture.cancel_capture();
        self.voice_save_revision = None;
        if let Some(id) = capture.note_id {
            let blob_id =
                self.session
                    .model
                    .annotations
                    .get(&id)
                    .and_then(|note| match &note.body {
                        NoteBody::Audio { blob_id, .. } => Some(blob_id.clone()),
                        _ => None,
                    });
            if self.session.model.annotations.contains_key(&id) {
                self.session
                    .model
                    .delete_annotation(&id)
                    .map_err(|error| format!("Could not discard voice note: {error:?}"))?;
                self.persistence.changed();
                if let Some(blob_id) = blob_id {
                    self.voice_removals.push(PendingVoiceRemoval {
                        revision: self.persistence.revision,
                        blob_id,
                    });
                }
            }
        }
        if capture.resume_playback
            && self.session.selected.as_ref() == Some(&capture.anchor.item_id)
        {
            self.send(PlaybackCommand::Play)?;
        }
        cancelled?;
        state.notice = Some("Voice note discarded".into());
        Ok(())
    }

    fn save_span_note(
        &mut self,
        state: &mut RedshankSurfaceState,
        anchor: CaptureAnchor,
        end_offset_ms: u64,
        text: String,
    ) -> Result<(), String> {
        if text.trim().is_empty() {
            return Err("Write a note before saving".into());
        }
        let id = self.next_annotation_id();
        self.session
            .model
            .add_span_annotation(
                id.clone(),
                anchor.clone(),
                end_offset_ms,
                text.clone(),
                now_ms(),
            )
            .map_err(|error| format!("Could not add span note: {error:?}"))?;
        self.persistence.changed();
        self.saved_draft = Some(SavedDraft {
            revision: self.persistence.revision,
            id,
            anchor,
            text,
        });
        state.text_capture = None;
        state.editing_note = None;
        state.set_text_draft("");
        state.notice = Some("Saving span note…".into());
        Ok(())
    }

    /// Write the selected item's annotations as W3C JSON, off the UI thread.
    fn export_annotations(&mut self, state: &mut RedshankSurfaceState) -> Result<(), String> {
        if self.export_pending {
            return Err("An annotation export is still running".into());
        }
        let id = self
            .session
            .selected
            .clone()
            .ok_or("Select a recording before exporting its notes")?;
        let profile = self.ontology.as_ref().map_err(Clone::clone)?;
        let page = self
            .session
            .model
            .export_annotations_with_profile(&id, profile);
        let json = serde_json::to_string_pretty(&page).map_err(|error| error.to_string())?;
        let path = self
            .data_root
            .join("exports")
            .join(format!("{}.json", export_stem(&id)));
        let sender = self.persistence.reply_sender.clone();
        let worker_path = path.clone();
        thread::Builder::new()
            .name("redshank-export".into())
            .spawn(move || {
                let result = write_annotation_export(&worker_path, json.as_bytes());
                let _ = sender.send(IoReply::Exported {
                    path: worker_path,
                    result,
                });
            })
            .map_err(|error| format!("Could not start annotation export: {error}"))?;
        self.export_pending = true;
        state.notice = Some("Exporting annotations…".into());
        Ok(())
    }

    fn open_note_target(
        &mut self,
        note: &Annotation,
        approximate: bool,
        play: bool,
        span: bool,
    ) -> Result<(), String> {
        self.pending_note_open = None;
        self.span_stop_ms = None;
        if self.session.selected.as_ref() != Some(&note.target.item_id) {
            self.pending_note_seek = None;
            // Load at zero, paused. Neither saved progress nor the old note
            // timestamp may be applied before we have this load's receipt.
            for mut command in self.session.select(
                note.target.item_id.clone(),
                &self.runtime.snapshot(),
                now_ms(),
            )? {
                if let PlaybackCommand::Load { resume_ms, .. } = &mut command {
                    *resume_ms = 0;
                }
                self.send(command)?;
            }
            self.session.resumed_from_ms = None;
            self.session.hold_progress = true;
            self.persistence.changed();
        }
        let request = PendingNoteOpen {
            token: self.session.token,
            id: note.id.clone(),
            approximate,
            play,
            span,
        };
        let snapshot = self.runtime.snapshot();
        if !self.session.matches(&snapshot) || snapshot.state == PlaybackState::Loading {
            self.pending_note_open = Some(request);
            Ok(())
        } else {
            self.finish_note_open(request, &snapshot)
        }
    }

    fn finish_note_open(
        &mut self,
        request: PendingNoteOpen,
        snapshot: &redshank_playback::PlaybackSnapshot,
    ) -> Result<(), String> {
        if request.token != self.session.token {
            return Err("The recording selection changed before the note opened".into());
        }
        let note = self
            .session
            .model
            .annotations
            .get(&request.id)
            .ok_or("That note no longer exists")?;
        let seek = self
            .session
            .note_seek(&note.target, snapshot, request.approximate)?;
        let stop = if request.span {
            Some(
                note.target
                    .end_offset_ms
                    .ok_or("That note covers a moment, not a span")?,
            )
        } else {
            None
        };
        let PlaybackCommand::Seek(position_ms) = seek else {
            unreachable!("note_seek returns a seek")
        };
        self.next_note_seek = self
            .next_note_seek
            .checked_add(1)
            .ok_or("Note seek identity exhausted")?;
        self.send(PlaybackCommand::SeekNote {
            token: request.token,
            request_id: self.next_note_seek,
            position_ms,
        })?;
        self.pending_note_seek = Some(self.next_note_seek);
        if request.play {
            self.send(PlaybackCommand::Play)?;
        }
        self.span_stop_ms = stop;
        Ok(())
    }

    fn command(
        &mut self,
        state: &mut RedshankSurfaceState,
        command: CompactCommand,
    ) -> Result<(), String> {
        if matches!(
            &command,
            CompactCommand::Play
                | CompactCommand::Pause
                | CompactCommand::Replay
                | CompactCommand::Seek(_)
                | CompactCommand::SkipBackward(_)
                | CompactCommand::SkipForward(_)
        ) {
            self.pending_note_open = None;
            self.pending_note_seek = None;
        }
        if matches!(
            &command,
            CompactCommand::BeginVoiceNote
                | CompactCommand::BeginTextNote
                | CompactCommand::AddTextNote
                | CompactCommand::PlayVoiceNote(_)
                | CompactCommand::BeginEditNote(_)
                | CompactCommand::DeleteNote(_)
        ) {
            self.pending_note_open = None;
        }
        if (self.recovery.copying || self.recovery.exit_requested)
            && self.persistence.recovery_error.is_some()
        {
            return Err("Wait for the recovery operation to finish".into());
        }
        match command {
            CompactCommand::SaveRecoveryCopy => self.choose_recovery_copy(state)?,
            CompactCommand::KeepWorking => self.keep_recovery()?,
            CompactCommand::ExitWithoutSaving => self.discard_recovery(state)?,
            CompactCommand::RealignNote(id) => {
                if self.alignment_pending.is_some() {
                    return Err("An audio search is already running".into());
                }
                self.session
                    .model
                    .settings
                    .validate_alignment_settings()
                    .map_err(|e| format!("Invalid alignment settings: {e:?}"))?;
                let target = self
                    .session
                    .model
                    .annotations
                    .get(&id)
                    .ok_or("That note no longer exists")?
                    .target
                    .clone();
                if target.fingerprint.is_none() {
                    return Err("This note has no captured audio fingerprint".into());
                }
                let (path, receipt) = match self
                    .session
                    .model
                    .library
                    .get(&target.item_id)
                    .map(|item| item.source())
                {
                    Some(MediaSource::Cached {
                        path,
                        representation,
                        ..
                    }) => (PathBuf::from(path), representation.as_ref().clone()),
                    _ => return Err("Download this episode to realign its notes".into()),
                };
                let settings = self.session.model.settings.clone();
                let sender = self.persistence.reply_sender.clone();
                let worker_id = id.clone();
                thread::Builder::new()
                    .name("redshank-alignment".into())
                    .spawn(move || {
                        let result =
                            redshank_playback::realign_local(&path, &receipt, &target, &settings)
                                .map(Box::new);
                        let _ = sender.send(IoReply::Aligned {
                            id: worker_id,
                            result,
                        });
                    })
                    .map_err(|e| e.to_string())?;
                self.alignment_pending = Some(id);
                state.notice =
                    Some("Searching downloaded audio for an estimated position...".into());
            },
            CompactCommand::OpenAlignedNote(id) => {
                self.pending_note_open = None;
                let snapshot = self.runtime.snapshot();
                let target = self.session.aligned_target(&id, &snapshot)?;
                self.next_note_seek = self
                    .next_note_seek
                    .checked_add(1)
                    .ok_or("Note seek identity exhausted")?;
                self.send(PlaybackCommand::SeekNote {
                    token: self.session.token,
                    request_id: self.next_note_seek,
                    position_ms: target.offset_ms,
                })?;
                self.pending_note_seek = Some(self.next_note_seek);
                self.span_stop_ms = None;
                self.send(PlaybackCommand::Play)?;
                state.notice = Some(
                    "Opened an aligned estimate. The original note target is unchanged.".into(),
                );
            },
            CompactCommand::SaveTranscript { item_id, resource } => {
                if self.transcript_pending.is_some() {
                    return Err("A transcript is still downloading".into());
                }
                let valid = self.session.model.library.get(&item_id).is_some_and(|item| {
                    matches!(item, LibraryItem::FeedEpisode { facts, .. } if facts.transcripts.contains(&resource))
                });
                if !valid {
                    return Err("Transcript is not advertised by this episode".into());
                }
                let pending_id = item_id.clone();
                let fetch = self.fetch.clone();
                let sender = self.persistence.reply_sender.clone();
                thread::Builder::new()
                    .name("redshank-transcript".into())
                    .spawn(move || {
                        let result = fetch_transcript(fetch.as_ref(), resource);
                        let _ = sender.send(IoReply::TranscriptFetched {
                            id: item_id,
                            result,
                        });
                    })
                    .map_err(|error| error.to_string())?;
                self.transcript_pending = Some(PendingTranscript {
                    id: pending_id,
                    removed: false,
                });
                state.notice = Some("Saving transcript for offline reading…".into());
            },
            CompactCommand::Play
            | CompactCommand::Pause
            | CompactCommand::SkipBackward(_)
            | CompactCommand::SkipForward(_) => {
                let snap = self.runtime.snapshot();
                self.session.capture(&snap)?;
                self.session.hold_progress = false;
                let command = match command {
                    CompactCommand::Play => {
                        if snap.state == PlaybackState::Ended {
                            self.send(PlaybackCommand::Seek(0))?;
                        }
                        PlaybackCommand::Play
                    },
                    CompactCommand::Pause => PlaybackCommand::Pause,
                    CompactCommand::SkipBackward(ms) => {
                        PlaybackCommand::Seek(snap.position_ms.saturating_sub(ms))
                    },
                    CompactCommand::SkipForward(ms) => {
                        PlaybackCommand::Seek(snap.position_ms.saturating_add(ms))
                    },
                    _ => unreachable!(),
                };
                self.send(command)?;
            },
            CompactCommand::SelectItem(id) => self.select(id)?,
            CompactCommand::OpenLocalFile => {
                if !self.dialog_pending {
                    let sender = self.persistence.reply_sender.clone();
                    thread::Builder::new()
                        .name("redshank-file-picker".into())
                        .spawn(move || {
                            let path = rfd::FileDialog::new()
                                .add_filter("Audio", &["mp3", "m4a", "aac"])
                                .pick_file();
                            let _ = sender.send(IoReply::Opened(path));
                        })
                        .map_err(|error| format!("Could not open file picker: {error}"))?;
                    self.dialog_pending = true;
                }
            },
            CompactCommand::CacheItem(id) => {
                if self.cache_pending.is_some() {
                    return Err("Another episode download is still running".into());
                }
                let url = self
                    .session
                    .model
                    .library
                    .get(&id)
                    .ok_or("That library item no longer exists")?
                    .source()
                    .enclosure_url()
                    .ok_or("Only remote audio can be downloaded")?
                    .to_owned();
                if self
                    .session
                    .model
                    .library
                    .get(&id)
                    .is_some_and(|item| item.source().is_cached())
                {
                    return Err("That recording is already available offline".into());
                }
                let cache = EpisodeCache::new(
                    self.data_root.join("cache"),
                    self.session.model.settings.cache_budget_bytes,
                    self.fetch.clone(),
                );
                let sender = self.persistence.reply_sender.clone();
                let request_id = id.clone();
                thread::Builder::new()
                    .name("redshank-cache".into())
                    .spawn(move || {
                        let result = cache.cache_url(&url).map_err(|error| error.to_string());
                        let _ = sender.send(IoReply::Cached {
                            id: request_id,
                            result,
                        });
                    })
                    .map_err(|error| format!("Could not start episode download: {error}"))?;
                self.cache_pending = Some(id);
                state.notice = Some("Downloading episode for offline listeningâ€¦".into());
            },
            CompactCommand::RemoveCachedItem(id) => {
                if self.cache_pending.as_ref() == Some(&id)
                    || self.cache_removals.iter().any(|removal| removal.id == id)
                {
                    return Err("That episode already has a cache operation running".into());
                }
                let item = self
                    .session
                    .model
                    .library
                    .get_mut(&id)
                    .ok_or("That library item no longer exists")?;
                let MediaSource::Cached {
                    path, origin_url, ..
                } = item.source().clone()
                else {
                    return Err("That recording is not available offline".into());
                };
                item.replace_source(MediaSource::Enclosure { url: origin_url });
                self.persistence.changed();
                self.cache_removals.push(PendingCacheRemoval {
                    revision: self.persistence.revision,
                    id,
                    path: PathBuf::from(path),
                });
                state.notice = Some("Saving cache removalâ€¦".into());
            },
            CompactCommand::Subscribe(url) => {
                if url.trim().is_empty() {
                    return Err("Enter a podcast feed URL first".into());
                }
                self.fetch_feed(state, url)?;
            },
            CompactCommand::RefreshSubscription(url) => self.fetch_feed(state, url)?,
            CompactCommand::BeginTextNote | CompactCommand::AddTextNote => {
                self.begin_note(state)?
            },
            CompactCommand::SaveTextNote { anchor, plain_text } => {
                self.save_note(state, anchor, plain_text)?
            },
            CompactCommand::BeginEditNote(id) => {
                if state.text_capture.is_some() {
                    return Err("Save or cancel the current note first".into());
                }
                let note = self
                    .session
                    .model
                    .annotations
                    .get(&id)
                    .ok_or("That note no longer exists")?
                    .clone();
                let NoteBody::Text { plain_text } = &note.body else {
                    return Err("Only text notes can be edited here".into());
                };
                state.text_capture = Some(TextCapture {
                    anchor: note.target.clone(),
                    draft: plain_text.clone(),
                    end_offset_ms: note.target.end_offset_ms,
                });
                state.set_text_draft(plain_text.clone());
                state.editing_note = Some(id);
            },
            CompactCommand::OpenVoiceNote(id) => {
                let note = self
                    .session
                    .model
                    .annotations
                    .get(&id)
                    .ok_or("That voice note no longer exists")?
                    .clone();
                if !matches!(note.body, NoteBody::Audio { .. }) {
                    return Err("That is not a voice note".into());
                }
                self.open_note_target(&note, false, false, false)?;
            },
            CompactCommand::PlayVoiceNote(id) => {
                let note = self
                    .session
                    .model
                    .annotations
                    .get(&id)
                    .ok_or("That voice note no longer exists")?;
                let NoteBody::Audio { blob_id, .. } = &note.body else {
                    return Err("That is not a voice note".into());
                };
                let path = LocalVoiceCapture::blob_path(&self.data_root, blob_id)?;
                if !path.is_file() {
                    return Err("The recorded voice-note audio is missing".into());
                }
                self.send(PlaybackCommand::StartPreview {
                    id: id.0,
                    source: MediaSource::Local {
                        path: path.to_string_lossy().into_owned(),
                    },
                })?;
                state.notice = Some("Playing voice noteâ€¦".into());
            },
            CompactCommand::StopVoiceNote(id) => {
                if self
                    .runtime
                    .snapshot()
                    .preview
                    .as_ref()
                    .is_some_and(|preview| preview.id == id.0)
                {
                    self.send(PlaybackCommand::StopPreview)?;
                }
            },
            CompactCommand::EditNote { id, plain_text } => {
                if state.editing_note.as_ref() != Some(&id) {
                    return Err("Open that note for editing first".into());
                }
                let anchor = state
                    .text_capture
                    .as_ref()
                    .ok_or("The note editor is closed")?
                    .anchor
                    .clone();
                self.save_note(state, anchor, plain_text)?;
            },
            CompactCommand::CancelTextNote => {
                state.text_capture = None;
                state.editing_note = None;
                state.set_text_draft("");
            },
            CompactCommand::Enqueue(id) => {
                self.session
                    .model
                    .enqueue(&id)
                    .map_err(|e| format!("Could not queue item: {e:?}"))?;
                self.persistence.changed();
            },
            CompactCommand::Dequeue(id) => {
                self.session
                    .model
                    .dequeue(&id)
                    .map_err(|e| format!("Could not remove queued item: {e:?}"))?;
                self.persistence.changed();
            },
            CompactCommand::RemoveLibraryItem(id) => {
                if self
                    .voice_session
                    .as_ref()
                    .is_some_and(|capture| capture.anchor.item_id == id)
                {
                    return Err(
                        "Finish or cancel the retained voice note before removing its recording"
                            .into(),
                    );
                }
                let was_selected = self.session.selected.as_ref() == Some(&id);
                let removed_voice_notes: Vec<_> = self
                    .session
                    .model
                    .annotations_for_item(&id)
                    .into_iter()
                    .filter_map(|note| match &note.body {
                        NoteBody::Audio { blob_id, .. } => {
                            Some((note.id.0.clone(), blob_id.clone()))
                        },
                        NoteBody::Text { .. } => None,
                    })
                    .collect();
                if self
                    .runtime
                    .snapshot()
                    .preview
                    .as_ref()
                    .is_some_and(|preview| {
                        removed_voice_notes
                            .iter()
                            .any(|(note_id, _)| note_id == &preview.id)
                    })
                {
                    self.send(PlaybackCommand::StopPreview)?;
                }
                if let Some(pending) = &mut self.transcript_pending
                    && pending.id == id
                {
                    pending.removed = true;
                }
                let item = self
                    .session
                    .model
                    .remove_item(&id)
                    .map_err(|e| format!("Could not remove library item: {e:?}"))?;
                if was_selected {
                    self.session.selected = None;
                    let _ = self.send(PlaybackCommand::Stop);
                }
                if state
                    .text_capture
                    .as_ref()
                    .is_some_and(|capture| capture.anchor.item_id == id)
                {
                    state.text_capture = None;
                    state.editing_note = None;
                    state.set_text_draft("");
                }
                let cached_path = match item.source() {
                    MediaSource::Cached { path, .. } => Some(PathBuf::from(path)),
                    _ => None,
                };
                self.persistence.changed();
                self.voice_removals
                    .extend(removed_voice_notes.into_iter().map(|(_, blob_id)| {
                        PendingVoiceRemoval {
                            revision: self.persistence.revision,
                            blob_id,
                        }
                    }));
                if let Some(path) = cached_path {
                    self.cache_removals.push(PendingCacheRemoval {
                        revision: self.persistence.revision,
                        id,
                        path,
                    });
                }
                state.notice = Some("Removed from library".into());
            },
            CompactCommand::MoveQueue { from, to } => {
                self.session
                    .model
                    .reorder_queue(from, to)
                    .map_err(|e| format!("Could not move queued item: {e:?}"))?;
                self.persistence.changed();
            },
            CompactCommand::DeleteNote(id) => {
                if self
                    .voice_session
                    .as_ref()
                    .and_then(|capture| capture.note_id.as_ref())
                    == Some(&id)
                {
                    return Err(
                        "Finish or cancel the pending voice capture before deleting its note"
                            .into(),
                    );
                }
                if state.editing_note.as_ref() == Some(&id) {
                    return Err("Close the note editor before deleting this note".into());
                }
                let voice_blob =
                    self.session
                        .model
                        .annotations
                        .get(&id)
                        .and_then(|note| match &note.body {
                            NoteBody::Audio { blob_id, .. } => Some(blob_id.clone()),
                            NoteBody::Text { .. } => None,
                        });
                if self
                    .runtime
                    .snapshot()
                    .preview
                    .as_ref()
                    .is_some_and(|preview| preview.id == id.0)
                {
                    self.send(PlaybackCommand::StopPreview)?;
                }
                self.session
                    .model
                    .delete_annotation(&id)
                    .map_err(|e| format!("Could not delete note: {e:?}"))?;
                self.persistence.changed();
                if let Some(blob_id) = voice_blob {
                    self.voice_removals.push(PendingVoiceRemoval {
                        revision: self.persistence.revision,
                        blob_id,
                    });
                }
            },
            CompactCommand::UpdateSettings(settings) => {
                settings
                    .validate_alignment_settings()
                    .map_err(|e| format!("Invalid alignment settings: {e:?}"))?;
                let rate = settings.playback_rate_percent;
                let volume = settings.volume_percent;
                self.session.model.settings = settings;
                self.persistence.changed();
                self.send(PlaybackCommand::SetRate(rate))?;
                self.send(PlaybackCommand::SetVolume(volume))?;
                if self.ducked {
                    // A capture is holding the duck; a new level applies to it now.
                    self.duck()?;
                }
            },
            CompactCommand::SetNotePrivacy { id, privacy } => {
                self.session
                    .model
                    .set_annotation_privacy(&id, privacy)
                    .map_err(|error| format!("Could not change the note's privacy: {error:?}"))?;
                self.persistence.changed();
            },
            CompactCommand::BeginVoiceNote => self.begin_voice_note(state)?,
            CompactCommand::FinishVoiceNote => self.finish_voice_note(state)?,
            CompactCommand::CancelVoiceNote => self.cancel_voice_note(state)?,
            CompactCommand::Replay => {
                let snap = self.runtime.snapshot();
                self.session.capture(&snap)?;
                self.session.hold_progress = false;
                let id = self.session.selected.clone().expect("matched selection");
                self.send(PlaybackCommand::Seek(0))?;
                self.send(PlaybackCommand::Play)?;
                // A replayed item is no longer completed.
                let _ = self.session.model.set_progress(
                    &id,
                    redshank_model::Progress {
                        position_ms: 0,
                        completed: false,
                        updated_at_ms: now_ms(),
                    },
                );
                self.span_stop_ms = None;
                self.persistence.changed();
            },
            CompactCommand::Seek(position) => {
                self.session.capture(&self.runtime.snapshot())?;
                self.session.hold_progress = false;
                self.span_stop_ms = None;
                self.send(PlaybackCommand::Seek(position))?;
            },
            CompactCommand::SetRate(percent) => {
                self.session.model.settings.playback_rate_percent = percent;
                self.persistence.changed();
                self.send(PlaybackCommand::SetRate(percent))?;
            },
            CompactCommand::SetVolume(percent) => {
                self.session.model.settings.volume_percent = percent;
                self.persistence.changed();
                self.send(PlaybackCommand::SetVolume(percent))?;
            },
            CompactCommand::SaveSpanNote {
                anchor,
                end_offset_ms,
                plain_text,
            } => self.save_span_note(state, anchor, end_offset_ms, plain_text)?,
            CompactCommand::OpenNote(id) => {
                let note = self
                    .session
                    .model
                    .annotations
                    .get(&id)
                    .ok_or("That note no longer exists")?
                    .clone();
                self.open_note_target(&note, false, true, false)?;
            },
            CompactCommand::OpenNoteApproximately(id) => {
                let note = self
                    .session
                    .model
                    .annotations
                    .get(&id)
                    .ok_or("That note no longer exists")?
                    .clone();
                self.open_note_target(&note, true, true, false)?;
                state.notice =
                    Some("Opening at the original timestamp; this position is approximate.".into());
            },
            CompactCommand::PlaySpan(id) => {
                let note = self
                    .session
                    .model
                    .annotations
                    .get(&id)
                    .ok_or("That note no longer exists")?
                    .clone();
                self.open_note_target(&note, false, true, true)?;
            },
            CompactCommand::RetryItem(id) => self.select(id)?,
            CompactCommand::PinItem(id) => {
                let title = self
                    .session
                    .model
                    .library
                    .get(&id)
                    .map_or_else(|| id.0.clone(), |item| item.title().to_owned());
                let pinned = self
                    .session
                    .model
                    .toggle_pin(&id)
                    .map_err(|e| format!("Could not pin item: {e:?}"))?;
                self.persistence.changed();
                state.notice = Some(if pinned {
                    format!("Pinned {title}")
                } else {
                    format!("Unpinned {title}")
                });
            },
            CompactCommand::SelectFeed(url) => state.selected_feed = url,
            CompactCommand::SelectTab(tab) => state.active_tab = tab,
            CompactCommand::SelectScene(scene) => state.scene = scene,
            CompactCommand::SetLayout(layout) => state.layout = layout,
            CompactCommand::SetNotesFilter(filter) => state.notes_filter = filter,
            CompactCommand::ToggleMenu(_)
            | CompactCommand::ToggleCluster(_)
            | CompactCommand::SelectListenPane(_) => {
                state.apply_presentation(&command);
            },
            CompactCommand::ExportAnnotations => self.export_annotations(state)?,
            CompactCommand::ExportNoteClip(id) => self.export_note_clip(state, &id)?,
        }
        Ok(())
    }

    fn dispatch(&mut self, state: &mut RedshankSurfaceState) {
        let commands: Vec<_> = state.drain_commands().collect();
        for command in commands {
            // Any other action shuts an open overflow menu, which is what an
            // outside click would do if the panel were a positioned overlay.
            if !matches!(command, CompactCommand::ToggleMenu(_)) {
                state.open_menu = None;
            }
            if let Err(error) = self.command(state, command) {
                state.notice = Some(error);
            }
        }
        self.settle_duck(state);
        let snapshot = self.runtime.snapshot();
        self.project(state, &snapshot);
        if self.persistence.recovery_error.is_none()
            && let Err(error) = self.persistence.flush(&self.session.model)
        {
            state.notice = Some(error);
        }
    }

    fn poll(&mut self, state: &mut RedshankSurfaceState) {
        while let Ok(reply) = self.persistence.replies.try_recv() {
            match reply {
                IoReply::RecoveryPicked(path) => {
                    if !self.recovery.copying || self.persistence.recovery_error.is_none() {
                        continue;
                    }
                    if let Some(path) = path {
                        if let Err(error) = self.start_recovery_copy(state, path) {
                            self.recovery.copying = false;
                            self.recovery.notice = Some(error);
                        }
                    } else {
                        self.recovery.copying = false;
                        self.recovery.notice =
                            Some("Recovery copy canceled; changes remain in memory".into());
                    }
                },
                IoReply::RecoveryCopied(result) => self.finish_recovery_copy(state, result),
                IoReply::Aligned { id, result } => {
                    if self.alignment_pending.as_ref() != Some(&id) {
                        continue;
                    }
                    self.alignment_pending = None;
                    let result = result.and_then(|derived| {
                        let receipt = self
                            .session
                            .model
                            .library
                            .get(&derived.original_target.item_id)
                            .and_then(|item| item.source().cached_representation())
                            .ok_or("The downloaded copy was removed while aligning")?;
                        if receipt.compare(&derived.destination)
                            != redshank_model::RepresentationIdentity::Same
                        {
                            return Err("The downloaded copy changed while aligning".into());
                        }
                        self.session
                            .model
                            .store_derived_position(&id, *derived)
                            .map_err(|e| format!("Alignment result was not saved: {e:?}"))
                    });
                    match result {
                        Ok(()) => {
                            self.persistence.changed();
                            state.notice = Some(
                                "Aligned estimate saved; the original target is unchanged.".into(),
                            );
                        },
                        Err(error) => {
                            state.notice = Some(format!(
                                "Could not realign: {error}. Open at approximate time is still available."
                            ))
                        },
                    }
                },
                IoReply::Opened(path) => {
                    self.dialog_pending = false;
                    if let Some(path) = path
                        && let Err(error) = self.open(path)
                    {
                        state.notice = Some(error);
                    }
                },
                IoReply::Cached { id, result } => {
                    self.cache_pending = None;
                    match result {
                        Err(error) => state.notice = Some(error),
                        Ok(source) => {
                            let origin = source.enclosure_url().map(str::to_owned);
                            let Some(item) = self.session.model.library.get_mut(&id) else {
                                state.notice = Some(
                                    "The download finished after its library item was removed"
                                        .into(),
                                );
                                continue;
                            };
                            if item.source().enclosure_url() != origin.as_deref() {
                                state.notice = Some(
                                    "The recording source changed while its download was running"
                                        .into(),
                                );
                                continue;
                            }
                            item.replace_source(source);
                            self.persistence.changed();
                            if self.session.selected.as_ref() == Some(&id)
                                && let Err(error) = self.select(id)
                            {
                                state.notice = Some(error);
                                continue;
                            }
                            state.notice = Some("Episode is available offline".into());
                        },
                    }
                },
                IoReply::TranscriptFetched { id, result } => {
                    let accept = self
                        .transcript_pending
                        .take()
                        .is_some_and(|pending| pending.id == id && !pending.removed);
                    match result {
                        Ok(saved) if accept && self.session.model.library.get(&id).is_some_and(|item| matches!(item, LibraryItem::FeedEpisode { facts, .. } if facts.transcripts.contains(&saved.resource))) => {
                            self.session.model.transcripts.insert(id, saved);
                            self.persistence.changed();
                            state.notice = Some("Transcript downloaded; saving locally".into());
                        },
                        Ok(_) => {},
                        Err(error) if accept => state.notice = Some(error),
                        Err(_) => {},
                    }
                },
                IoReply::FeedFetched {
                    requested_url,
                    result,
                } => {
                    if self.feed_pending.as_deref() == Some(requested_url.as_str()) {
                        self.feed_pending = None;
                    }
                    match result {
                        Err(error) => {
                            self.feed_failures.insert(requested_url, error.clone());
                            state.notice = Some(error);
                        },
                        Ok(imported) => {
                            self.feed_failures.remove(&requested_url);
                            self.feed_failures.remove(&imported.subscription.feed_url);
                            let title = imported.subscription.title.clone();
                            let mut added = 0_usize;
                            self.session
                                .model
                                .upsert_subscription(imported.subscription);
                            for episode in imported.episodes {
                                match self.session.model.upsert_feed_item(episode) {
                                    Ok(true) => added += 1,
                                    Ok(false) => {},
                                    Err(error) => {
                                        state.notice =
                                            Some(format!("Could not merge feed: {error:?}"));
                                        continue;
                                    },
                                }
                            }
                            self.persistence.changed();
                            state.feed_url_editor = Default::default();
                            state.notice = Some(format!("Refreshed {title}; {added} new episodes"));
                        },
                    }
                },
                IoReply::CacheRemoved { id, result } => {
                    self.cache_removals_in_flight = self.cache_removals_in_flight.saturating_sub(1);
                    state.notice = Some(match result {
                        Ok(true) => format!("Removed offline download for {}", id.0),
                        Ok(false) => format!("Offline download for {} was already absent", id.0),
                        Err(error) => error,
                    });
                },
                IoReply::Exported { path, result } => {
                    self.export_pending = false;
                    state.notice = Some(match result {
                        Ok(()) => format!("Exported to {}", path.display()),
                        Err(error) => error,
                    });
                },
                IoReply::VoiceRemoved(result) => {
                    self.voice_removals_in_flight = self.voice_removals_in_flight.saturating_sub(1);
                    if let Err(error) = result {
                        state.notice = Some(error);
                    }
                },
                IoReply::Saved {
                    revision,
                    result,
                    execution,
                } => {
                    if self.persistence.recovery_error.is_some() {
                        continue;
                    }
                    self.persistence
                        .acknowledge_with_cause(revision, &result, execution);
                    match result {
                        Err(error) => {
                            state.notice = Some(if self.voice_session.is_some() {
                                self.retained_voice_notice(&error)
                            } else {
                                error
                            });
                            self.closing = false;
                        },
                        Ok(()) => {
                            self.schedule_durable_cache_removals(revision, state);
                            self.schedule_durable_voice_removals(revision, state);
                            if self
                                .voice_save_revision
                                .is_some_and(|voice_revision| voice_revision <= revision)
                            {
                                self.voice_save_revision = None;
                                let limit = self.voice_limit_notice();
                                self.voice_session = None;
                                self.voice_capture.acknowledge_saved();
                                state.compact.voice_capture_active = false;
                                state.notice = Some(format!("{limit}Voice note saved"));
                            }
                            if self
                                .saved_draft
                                .as_ref()
                                .is_some_and(|draft| draft.revision <= revision)
                            {
                                let draft = self.saved_draft.take().expect("saved draft");
                                if state.editing_note.as_ref() == Some(&draft.id)
                                    && state
                                        .text_capture
                                        .as_ref()
                                        .is_some_and(|c| c.anchor == draft.anchor)
                                    && state.text_editor.text() == draft.text
                                {
                                    state.text_capture = None;
                                    state.editing_note = None;
                                    state.set_text_draft("");
                                    state.notice = Some("Note saved".into());
                                } else if self.closing && state.text_capture.is_some() {
                                    self.closing = false;
                                    state.notice = Some(
                                        "The draft changed while saving; it is still open".into(),
                                    );
                                }
                            }
                        },
                    }
                },
            }
        }
        if self
            .voice_capture
            .progress()
            .is_some_and(|progress| !progress.stopped && progress.limit_reached)
        {
            if let Err(error) = self.finish_voice_note(state) {
                state.notice = Some(error);
                self.closing = false;
            }
        } else if self
            .voice_capture
            .progress()
            .is_some_and(|progress| !progress.stopped)
            && let Some(error) = self.voice_capture.active_error()
        {
            let _ = self.voice_capture.stop();
            let _ = self.resume_after_voice_stop();
            state.compact.voice_capture_active = false;
            state.notice = Some(self.retained_voice_notice(&format!("Input stopped: {error}")));
        }
        let snapshot = self.runtime.snapshot();
        if self
            .pending_note_seek
            .is_some_and(|request_id| snapshot.completed_note_seek == Some(request_id))
            && self.session.matches(&snapshot)
        {
            self.pending_note_seek = None;
            self.session.hold_progress = false;
        }
        if self.pending_note_open.as_ref().is_some_and(|request| {
            request.token != self.session.token
                || (self.session.matches(&snapshot) && snapshot.state != PlaybackState::Loading)
        }) {
            let request = self.pending_note_open.take().expect("pending note open");
            if let Err(error) = self.finish_note_open(request, &snapshot) {
                state.notice = Some(error);
            }
        }
        if let Some(stop) = self.span_stop_ms
            && self.pending_note_seek.is_none()
            && snapshot.state == PlaybackState::Playing
            && snapshot.position_ms >= stop
        {
            self.span_stop_ms = None;
            if let Err(error) = self.send(PlaybackCommand::Pause) {
                state.notice = Some(error);
            }
        }
        if !self.recovery.exit_requested
            && (snapshot.state != PlaybackState::Playing
                || self.last_progress.elapsed() >= Duration::from_secs(5))
        {
            self.last_progress = Instant::now();
            if self.session.record_progress(&snapshot, now_ms()) {
                self.persistence.changed();
            }
        }
        self.settle_duck(state);
        self.project(state, &snapshot);
        if self.persistence.recovery_error.is_none()
            && let Err(error) = self.persistence.flush(&self.session.model)
        {
            state.notice = Some(if self.voice_session.is_some() {
                self.retained_voice_notice(&error)
            } else {
                error
            });
            self.persistence.failed = true;
            self.closing = false;
        }
    }

    fn close(&mut self, state: &mut RedshankSurfaceState) -> Result<(), String> {
        if self.persistence.recovery_error.is_some() {
            let result = self.close_recovery(state);
            self.project_recovery(state);
            return result;
        }
        self.pending_note_open = None;
        self.span_stop_ms = None;
        self.send(PlaybackCommand::Pause)?;
        if self.voice_session.is_some() {
            // Closing pauses the player; stopping this capture must not resume
            // it while the durable close barrier is still pending.
            self.voice_session.as_mut().unwrap().resume_playback = false;
            self.finish_voice_note(state)?;
        }
        if let Some(capture) = &state.text_capture {
            let text = state.text_editor.text().to_owned();
            if !text.trim().is_empty() {
                self.save_note(state, capture.anchor.clone(), text)?;
            }
        }
        // Persist queue order independently; the most recently selected item is
        // available in the library and each item retains its own progress.
        if self
            .session
            .record_progress(&self.runtime.snapshot(), now_ms())
            | self.session.close_listening(now_ms(), false)
        {
            self.persistence.changed();
        }
        self.persistence.failed = false;
        self.persistence.flush(&self.session.model)?;
        self.closing = true;
        Ok(())
    }
}

/// A filesystem-safe stem for an item id.
fn export_stem(id: &ItemId) -> String {
    let stem: String =
        id.0.chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() || character == '-' {
                    character
                } else {
                    '-'
                }
            })
            .take(48)
            .collect();
    let stem = stem.trim_matches('-').to_owned();
    let readable = if stem.is_empty() {
        "annotations"
    } else {
        &stem
    };
    format!("{readable}-{}", blake3::hash(id.0.as_bytes()).to_hex())
}

fn write_annotation_export(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let parent = path
        .parent()
        .ok_or("Annotation export has no parent directory")?;
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("Could not create annotation export directory: {error}"))?;
    let mut temporary = tempfile::Builder::new()
        .prefix(".annotations-")
        .tempfile_in(parent)
        .map_err(|error| format!("Could not prepare annotation export: {error}"))?;
    temporary
        .write_all(bytes)
        .and_then(|()| temporary.as_file().sync_all())
        .map_err(|error| format!("Could not write annotation export: {error}"))?;
    temporary
        .persist(path)
        .map_err(|error| format!("Could not publish annotation export: {}", error.error))?;
    Ok(())
}

/// An attribute of the focused text field's wrapper. The surfaces mark the
/// note editor with an id and the subscribe field with a class.
fn focused_text_attribute(runner: &AppRunner, attribute: &str) -> Option<String> {
    let node = runner.focus()?;
    let dom = runner.dom();
    let dom = dom.borrow();
    if !is_text_field(&*dom, node) {
        return None;
    }
    let namespace = layout_dom_api::Namespace::from("");
    let name = layout_dom_api::LocalName::from(attribute);
    let mut current = Some(node);
    while let Some(node) = current {
        if let Some(value) = dom.attribute(node, &namespace, &name) {
            return Some(value.to_owned());
        }
        current = dom.parent(node);
    }
    None
}

/// Cambium's application text fields are focusable divs with
/// `role="textbox"` and their committed text on `data-cambium-text-value`,
/// not native textareas (Mere `019e07a0`). The role alone also appears on
/// host wrappers, so the marker is what names the editing node. A native
/// textarea still counts, for a surface built against an older Cambium.
fn is_text_field<D: layout_dom_api::LayoutDom>(dom: &D, node: D::NodeId) -> bool {
    let namespace = layout_dom_api::Namespace::from("");
    let cambium_textbox = dom
        .attribute(node, &namespace, &layout_dom_api::LocalName::from("role"))
        .is_some_and(|role| role.eq_ignore_ascii_case("textbox"))
        && dom
            .attribute(
                node,
                &namespace,
                &layout_dom_api::LocalName::from("data-cambium-text-value"),
            )
            .is_some();
    cambium_textbox
        || dom
            .element_name(node)
            .is_some_and(|name| &*name.local == "textarea")
}

fn note_editor_focused(runner: &AppRunner) -> bool {
    focused_text_attribute(runner, "id").as_deref() == Some("redshank-text-editor")
}

fn feed_field_focused(runner: &AppRunner) -> bool {
    focused_text_attribute(runner, "class").is_some_and(|class| class.contains("redshank-feed-url"))
}

fn focused_text(runner: &AppRunner) -> Option<FocusedTextSlot<DesktopState>> {
    let node = runner.focus()?;
    {
        let dom = runner.dom();
        let dom = dom.borrow();
        if !is_text_field(&*dom, node) {
            return None;
        }
    }
    if runner.state().appearance.editor_open {
        let field = tabard_workshop::native_host::focused_field(
            &runner.dom(),
            node,
            &runner.state().appearance.workshop,
        )?;
        let key = field.clone();
        return Some(FocusedTextSlot {
            node,
            get: Box::new(move |state| {
                state
                    .appearance
                    .workshop
                    .text_field(&field)
                    .expect("focused workshop field")
            }),
            get_mut: Box::new(move |state| {
                state
                    .appearance
                    .workshop
                    .text_field_mut(&key)
                    .expect("focused workshop field")
            }),
        });
    }
    if feed_field_focused(runner) {
        return Some(FocusedTextSlot {
            node,
            get: Box::new(|state| &state.surface.feed_url_editor),
            get_mut: Box::new(|state| &mut state.surface.feed_url_editor),
        });
    }
    Some(FocusedTextSlot {
        node,
        get: Box::new(|state| &state.surface.text_editor),
        get_mut: Box::new(|state| &mut state.surface.text_editor),
    })
}

fn key_intercept(runner: &mut AppRunner, key: &KeyPress) -> bool {
    if runner.state().appearance.editor_open {
        return false;
    }
    let note_editor_focused = note_editor_focused(runner);
    let state = &runner.state().surface;
    let command = if key.modifiers.is_command_chord() {
        match &key.key {
            Key::Character(c) if c.eq_ignore_ascii_case("o") => Some(CompactCommand::OpenLocalFile),
            Key::Character(c) if c.eq_ignore_ascii_case("e") => {
                Some(CompactCommand::ExportAnnotations)
            },
            Key::Named(NamedKey::Enter) if note_editor_focused => {
                state.text_capture.as_ref().map(|capture| {
                    if let Some(id) = &state.editing_note {
                        CompactCommand::EditNote {
                            id: id.clone(),
                            plain_text: state.text_editor.text().into(),
                        }
                    } else {
                        CompactCommand::SaveTextNote {
                            anchor: capture.anchor.clone(),
                            plain_text: state.text_editor.text().into(),
                        }
                    }
                })
            },
            _ => None,
        }
    } else if focused_text(runner).is_some() || key.modifiers.alt {
        None
    } else if matches!(
        state.compact.transport,
        TransportState::Playing | TransportState::Paused
    ) {
        match &key.key {
            Key::Named(NamedKey::Space) => {
                Some(if state.compact.transport == TransportState::Playing {
                    CompactCommand::Pause
                } else {
                    CompactCommand::Play
                })
            },
            Key::Named(NamedKey::ArrowLeft) => Some(CompactCommand::SkipBackward(
                state.settings.skip_backward_ms,
            )),
            Key::Named(NamedKey::ArrowRight) => {
                Some(CompactCommand::SkipForward(state.settings.skip_forward_ms))
            },
            Key::Character(c) if c.eq_ignore_ascii_case("n") => Some(CompactCommand::BeginTextNote),
            Key::Character(c) if c.eq_ignore_ascii_case("r") => Some(
                if state.compact.voice_capture_active || state.compact.recording.is_some() {
                    CompactCommand::FinishVoiceNote
                } else {
                    CompactCommand::BeginVoiceNote
                },
            ),
            _ => None,
        }
    } else {
        None
    };
    if let Some(command) = command {
        runner.update(|state| state.surface.request(command));
        true
    } else {
        false
    }
}

/// Family B takes the tablet-landscape band; every other size takes the dock.
fn layout_for((width, height): (f32, f32)) -> Layout {
    if (700.0..900.0).contains(&width) && width > height * 1.15 {
        Layout::Rail
    } else {
        Layout::Dock
    }
}

fn hooks(
    desktop: Rc<RefCell<Desktop>>,
    lane: Rc<RefCell<Option<scenario::ScenarioLane>>>,
) -> HostHooks<DesktopState, Logic, Child> {
    let frame = Rc::clone(&desktop);
    let dispatch = Rc::clone(&desktop);
    let wake = Rc::clone(&desktop);
    let scenario_frame = Rc::clone(&lane);
    let scenario_busy = Rc::clone(&lane);
    let scenario_desktop = Rc::clone(&desktop);
    let mut previews = appearance_host::PreviewBindings::default();
    HostHooks {
        prepare_presentation: Box::new(|_, _| None),
        frame: Box::new(move |ctx: &mut Context<'_>| {
            previews.frame(ctx);
            let scenario_running = scenario_busy
                .borrow()
                .as_ref()
                .is_some_and(|lane| !lane.finished());
            let mut desktop = frame.borrow_mut();
            if desktop.last_size != Some(ctx.logical_size) {
                desktop.last_size = Some(ctx.logical_size);
                let layout = layout_for(ctx.logical_size);
                if ctx.runner.state().surface.layout != layout {
                    ctx.runner.update(|state| state.surface.layout = layout);
                }
            }
            // Named scenario commands enter the ordinary queue after a frame.
            // Dispatch them before the next presented frame, including the
            // tick that finishes the script, rather than behind the idle throttle.
            if desktop.last_projection.elapsed() >= Duration::from_millis(100)
                || desktop.closing
                || scenario_running
            {
                desktop.last_projection = Instant::now();
                let mut next = ctx.runner.state().surface.clone();
                desktop.dispatch(&mut next);
                desktop.poll(&mut next);
                if &next != &ctx.runner.state().surface {
                    ctx.runner.update(|state| state.surface = next);
                }
            }
            if let Some(mut receipt) = desktop.receipt.take() {
                let mut next = ctx.runner.state().surface.clone();
                if let Err(error) = receipt.drive(&mut desktop, &mut next) {
                    receipt.fail(error);
                    *ctx.close = true;
                }
                if &next != &ctx.runner.state().surface {
                    ctx.runner.update(|state| state.surface = next);
                }
                desktop.receipt = Some(receipt);
            }
            if desktop.ready_to_close() {
                let mut admitted = false;
                ctx.runner
                    .update(|state| admitted = appearance_host::prepare_close(state));
                if admitted {
                    *ctx.close = true;
                } else {
                    desktop.closing = false;
                    desktop.recovery.exit_requested = false;
                }
            }
            // Worker changes need polling until playback and persistence settle.
            appearance_host::refresh_stylesheet(ctx);
            let snap = desktop.runtime.snapshot();
            desktop.closing
                || desktop.dialog_pending
                || desktop.recovery.copying
                || desktop.alignment_pending.is_some()
                || desktop.export_pending
                || desktop.cache_pending.is_some()
                || (desktop.persistence.recovery_error.is_none()
                    && !desktop.cache_removals.is_empty())
                || desktop.cache_removals_in_flight > 0
                || desktop.voice_session.is_some()
                || (desktop.persistence.recovery_error.is_none()
                    && !desktop.voice_removals.is_empty())
                || desktop.voice_removals_in_flight > 0
                || desktop.feed_pending.is_some()
                || desktop.transcript_pending.is_some()
                || desktop.persistence.in_flight.is_some()
                || desktop.receipt.as_ref().is_some_and(HeadedReceipt::active)
                || scenario_running
                || !desktop.session.matches(&snap) && desktop.session.selected.is_some()
                || matches!(snap.state, PlaybackState::Loading | PlaybackState::Playing)
        }),
        after_dispatch: Box::new(move |ctx: &mut Context<'_>| {
            let (data_root, media) = {
                let desktop = dispatch.borrow();
                let media = desktop
                    .session
                    .model
                    .library
                    .values()
                    .filter_map(|item| match item.source() {
                        MediaSource::Local { path } | MediaSource::Cached { path, .. } => {
                            Some(PathBuf::from(path))
                        },
                        _ => None,
                    })
                    .collect();
                (desktop.data_root.clone(), media)
            };
            ctx.runner.update(|state| {
                state
                    .appearance
                    .workshop
                    .set_protected_export_directories(vec![data_root]);
                state.appearance.protect_media(media);
            });
            appearance_host::after_dispatch(ctx);
            ctx.runner.update(|state| {
                if !state.appearance.editor_open && std::mem::take(&mut state.appearance.close_app)
                {
                    if let Err(error) = dispatch.borrow_mut().close(&mut state.surface) {
                        state.surface.notice = Some(error);
                    }
                }
                dispatch.borrow_mut().dispatch(&mut state.surface);
            });
        }),
        after_frame: Box::new(move |ctx: &mut Context<'_>| {
            if let Some(lane) = scenario_frame.borrow_mut().as_mut() {
                scenario::drive(lane, ctx, scenario_desktop.borrow().scenario_busy());
            }
        }),
        after_wake: Box::new(move |ctx| {
            let mut desktop = wake.borrow_mut();
            let mut next = ctx.runner.state().surface.clone();
            desktop.poll(&mut next);
            if &next != &ctx.runner.state().surface {
                ctx.runner.update(|state| state.surface = next);
            }
        }),
        close_request: Box::new(move |ctx, _| {
            ctx.runner.update(|state| {
                if !appearance_host::prepare_close(state) {
                    return;
                }
                if let Err(error) = desktop.borrow_mut().close(&mut state.surface) {
                    state.surface.notice = Some(error);
                }
            });
            let mut sheet = None;
            ctx.runner
                .update(|state| sheet = state.appearance.take_stylesheet_change(&state.surface));
            if let Some(sheet) = sheet {
                *ctx.set_sheet = Some(sheet);
            }
            CloseDisposition::KeepVisible
        }),
        focused_text: Box::new(focused_text),
        key_intercept: Box::new(key_intercept),
    }
}

/// The bundled Plex faces in the host's vocabulary. The sheet names both
/// families, so neither can be left to whatever the machine happens to have.
fn plex_fonts() -> Vec<HostFont> {
    FONTS
        .iter()
        .map(|(family, bytes)| HostFont {
            family: Some((*family).to_owned()),
            bytes: bytes.to_vec(),
        })
        .collect()
}
fn main() {
    let receipt = HeadedReceipt::from_environment().expect("configure headed receipt");
    let data_root = data_directory();
    let store = JsonDirectoryStore::new(&data_root);
    let (model, persistence) = Persistence::restore(store);
    let fetch = own_fetch();
    let mut desktop = Desktop {
        fetch: fetch.clone(),
        session: Session::new(model),
        runtime: PlaybackRuntime::start_with(fetch),
        persistence,
        dialog_pending: false,
        cache_pending: None,
        cache_removals: Vec::new(),
        cache_removals_in_flight: 0,
        voice_capture: LocalVoiceCapture::new(&data_root),
        voice_session: None,
        ducked: false,
        voice_save_revision: None,
        voice_removals: Vec::new(),
        voice_removals_in_flight: 0,
        feed_pending: None,
        feed_failures: Default::default(),
        transcript_pending: None,
        span_stop_ms: None,
        pending_note_open: None,
        pending_note_seek: None,
        next_note_seek: 0,
        alignment_pending: None,
        microphone_label: LocalVoiceCapture::label(),
        ontology: redshank_model::ontology::load(
            std::env::var_os("REDSHANK_ONTOLOGY_DIR")
                .as_deref()
                .map(std::path::Path::new),
        ),
        export_pending: false,
        data_root,
        closing: false,
        recovery: recovery::Recovery::default(),
        saved_draft: None,
        receipt,
        last_progress: Instant::now(),
        last_size: None,
        last_projection: Instant::now(),
        projected_item: None,
    };
    let mut state = RedshankSurfaceState::default();
    desktop.project_recovery(&mut state);
    state.compact.voice_capture_available = LocalVoiceCapture::is_available();
    // An optional local path or direct URL supports associations and reproducible receipts.
    let initial = std::env::args_os().nth(1);
    let restored = desktop
        .session
        .model
        .selected_item
        .clone()
        .filter(|id| desktop.session.model.library.contains_key(id))
        .or_else(|| desktop.session.model.queue.first().cloned());
    let result = if let Some(source) = initial {
        match source.to_str() {
            Some(url) if url.starts_with("http://") || url.starts_with("https://") => {
                desktop.open_url(url.to_owned())
            },
            _ => desktop.open(PathBuf::from(source)),
        }
    } else if let Some(id) = restored {
        desktop.select(id)
    } else {
        Ok(())
    };
    if let Err(error) = result {
        state.notice = Some(error);
    }
    for command in [
        PlaybackCommand::SetRate(desktop.session.model.settings.playback_rate_percent),
        PlaybackCommand::SetVolume(desktop.session.model.settings.volume_percent),
    ] {
        if let Err(error) = desktop.send(command) {
            state.notice = Some(error);
        }
    }
    let snapshot = desktop.runtime.snapshot();
    desktop.project(&mut state, &snapshot);
    let wake_runtime = desktop.runtime.clone();
    let desktop = Rc::new(RefCell::new(desktop));
    // The self-drive lane, armed only by REDSHANK_SCENARIO.
    let diagnostics = desktop.borrow().persistence.diagnostics.clone();
    let lane = Rc::new(RefCell::new(scenario::from_env(
        diagnostics,
        desktop.clone(),
    )));
    let mut state = DesktopState {
        window_commands: Default::default(),
        surface: state,
        appearance: Default::default(),
    };
    appearance_host::load(&mut state, &desktop.borrow().data_root);
    let initial_sheet = state
        .appearance
        .take_stylesheet_change(&state.surface)
        .expect("initial app stylesheet");
    run(
        HostOptions {
            title: "Redshank".into(),
            initial_logical_size: (860.0, 680.0),
            window_frame: WindowFrame::App,
            // Reproducible receipts: the driver chooses the artboard width.
            size_env: Some(("REDSHANK_WIDTH".into(), "REDSHANK_HEIGHT".into())),
            ..HostOptions::default()
        },
        move |_, commands, wake| {
            state.window_commands = commands.clone();
            wake_runtime.set_wake(wake.callback());
            wake.wake();
            Init {
                state,
                logic: appearance::root as Logic,
                sheet: initial_sheet,
                fonts: plex_fonts(),
                images: Vec::new(),
            }
        },
        hooks(Rc::clone(&desktop), Rc::clone(&lane)),
    )
    .expect("run Redshank");
    if let Some(receipt) = desktop.borrow().receipt.as_ref() {
        println!("{}", receipt.result().expect("complete headed receipt"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        io::{Read as _, Write as _},
        net::TcpListener,
    };

    fn transcript_fixture() -> (LibraryItem, redshank_model::SavedTranscript) {
        let resource = redshank_model::FeedTranscript {
            url: "https://example.test/words.vtt".into(),
            media_type: Some("text/vtt".into()),
            ..Default::default()
        };
        let item = LibraryItem::FeedEpisode {
            id: ItemId("a".into()),
            feed_url: "https://example.test/feed".into(),
            guid: "a".into(),
            title: "A".into(),
            source: MediaSource::Enclosure {
                url: "https://example.test/audio.mp3".into(),
            },
            facts: Box::new(redshank_model::FeedEpisodeFacts {
                transcripts: vec![resource.clone()],
                ..Default::default()
            }),
        };
        let saved = redshank_model::SavedTranscript {
            final_url: resource.url.clone(),
            resource,
            retrieved_at_ms: 0,
            source: "WEBVTT\n\n00:01.000 --> 00:02.000\nA".into(),
        };
        (item, saved)
    }

    #[test]
    fn annotation_export_stems_keep_complete_identity_and_bounded_filenames() {
        let first = ItemId("local:/takes/a/b.wav".into());
        let second = ItemId("local:/takes/a-b.wav".into());
        assert_ne!(
            export_stem(&first),
            export_stem(&second),
            "sanitizer collisions must not overwrite another item's export"
        );
        for id in [first, second, ItemId("/🔥?".repeat(600))] {
            let stem = export_stem(&id);
            assert!(stem.len() <= 128, "export filename must stay bounded");
            assert!(
                stem.chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
            );
            assert!(
                stem.ends_with(blake3::hash(id.0.as_bytes()).to_hex().as_str()),
                "destination includes complete ItemId digest"
            );
        }
    }

    #[test]
    fn transcript_response_belongs_to_requested_item_after_selection_changes() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = desktop(directory.path());
        let (item, saved) = transcript_fixture();
        let id = item.id().clone();
        desktop.session.model.library.insert(id.clone(), item);
        desktop.transcript_pending = Some(PendingTranscript {
            id: id.clone(),
            removed: false,
        });
        desktop.session.selected = None;
        let mut state = RedshankSurfaceState::default();
        desktop
            .persistence
            .reply_sender
            .send(IoReply::TranscriptFetched {
                id: id.clone(),
                result: Ok(saved),
            })
            .unwrap();
        desktop.poll(&mut state);
        assert!(desktop.session.model.transcripts.contains_key(&id));
        assert!(state.transcript.is_none());
    }

    #[test]
    fn transcript_response_cannot_restore_deleted_then_readded_item() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = desktop(directory.path());
        let (item, saved) = transcript_fixture();
        let id = item.id().clone();
        desktop
            .session
            .model
            .library
            .insert(id.clone(), item.clone());
        desktop.transcript_pending = Some(PendingTranscript {
            id: id.clone(),
            removed: false,
        });
        let mut state = RedshankSurfaceState::default();
        desktop
            .command(&mut state, CompactCommand::RemoveLibraryItem(id.clone()))
            .unwrap();
        desktop.session.model.add_item(item).unwrap();
        desktop
            .persistence
            .reply_sender
            .send(IoReply::TranscriptFetched {
                id: id.clone(),
                result: Ok(saved),
            })
            .unwrap();
        desktop.poll(&mut state);
        assert!(!desktop.session.model.transcripts.contains_key(&id));
        assert!(desktop.transcript_pending.is_none());
    }

    #[test]
    fn transcript_fetch_rejects_oversized_response() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 2048];
            let _ = stream.read(&mut request).unwrap();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                MAX_TRANSCRIPT_BYTES + 1
            )
            .unwrap();
            // Deliver the declared body: a truncated response exercises transport
            // failure, not the Fetch response-size gate.
            let _ = stream.write_all(&vec![b'x'; MAX_TRANSCRIPT_BYTES as usize + 1]);
        });
        let resource = redshank_model::FeedTranscript {
            url: format!("http://{address}/large.vtt"),
            ..Default::default()
        };
        let error = fetch_transcript(own_fetch().as_ref(), resource).unwrap_err();
        assert!(
            error.contains("body exceeds the 4194304-byte limit"),
            "{error}"
        );
        server.join().unwrap();
    }

    #[test]
    fn transcript_fetch_survives_offline_store_reopen() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 2048];
            let _ = stream.read(&mut request).unwrap();
            let body = "WEBVTT\n\n00:01.000 --> 00:03.000\nA saved sentence";
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/vtt\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        let resource = redshank_model::FeedTranscript {
            url: format!("http://{address}/transcript.vtt"),
            media_type: Some("text/vtt".into()),
            language: Some("en".into()),
            relation: None,
        };
        let saved = fetch_transcript(own_fetch().as_ref(), resource).unwrap();
        server.join().unwrap(); // There is no live origin during reopen.
        let directory = tempfile::tempdir().unwrap();
        let store = JsonDirectoryStore::new(directory.path());
        let id = ItemId("episode".into());
        let mut model = RedshankModel::default();
        model.transcripts.insert(id.clone(), saved);
        store.save(&model).unwrap();
        let reopened = store.load().unwrap().unwrap();
        let transcript = &reopened.transcripts[&id];
        assert_eq!(transcript.resource.language.as_deref(), Some("en"));
        let parsed = timed_text::parse(&transcript.source).unwrap();
        assert_eq!(parsed.cues[0].text, "A saved sentence");
        assert!(parsed.cues[0].active_at(1000));
        assert!(!parsed.cues[0].active_at(3000));
    }

    #[test]
    fn standalone_feed_fetch_retains_final_parser_facts() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 2048];
            let _ = stream.read(&mut request).unwrap();
            let body = r#"<rss version="2.0"><channel><title>Local Feed</title><item><guid>one</guid><title>One</title><enclosure url="episode.mp3" type="audio/mpeg" length="3"/></item></channel></rss>"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/rss+xml\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        let url = format!("http://{address}/feed.xml");
        let imported =
            fetch_and_import_feed(own_fetch().as_ref(), &url, &Default::default()).unwrap();
        server.join().unwrap();
        assert_eq!(imported.subscription.title, "Local Feed");
        assert_eq!(imported.episodes.len(), 1);
        assert_eq!(
            imported.episodes[0].source().enclosure_url(),
            Some(format!("http://{address}/episode.mp3").as_str())
        );
    }

    #[test]
    fn feed_fetch_accepts_large_rss_and_enforces_the_configured_stream_limit() {
        // No Content-Length: the bound must apply while reading, not just to a header.
        // A valid large XML comment stands in for a feed's accumulated back catalogue.
        let body = format!(
            "<rss version=\"2.0\"><channel><title>Large Feed</title><!--{}--><item><guid>one</guid><title>One</title><enclosure url=\"episode.mp3\" type=\"audio/mpeg\" length=\"3\"/></item></channel></rss>",
            "x".repeat(5 * 1024 * 1024)
        );
        for limit_mib in [8, 4] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let body = body.clone();
            let server = thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0_u8; 2048];
                let _ = stream.read(&mut request).unwrap();
                stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/rss+xml\r\nConnection: close\r\n\r\n").unwrap();
                // The bounded client may close the connection before the body ends.
                let _ = stream.write_all(body.as_bytes());
            });
            let settings = redshank_model::ListenerSettings {
                feed_max_bytes: limit_mib * 1024 * 1024,
                ..Default::default()
            };
            let result = fetch_and_import_feed(
                own_fetch().as_ref(),
                &format!("http://{address}/feed.xml"),
                &settings,
            );
            server.join().unwrap();
            if limit_mib == 8 {
                let imported = result.unwrap();
                assert_eq!(imported.subscription.title, "Large Feed");
                assert_eq!(imported.episodes.len(), 1);
            } else {
                assert_eq!(
                    result.unwrap_err(),
                    "Podcast feed exceeds the 4 MiB feed size limit; adjust it in Settings"
                );
            }
        }
    }

    #[test]
    fn cache_object_is_removed_only_after_its_model_revision_is_durable() {
        let directory = tempfile::tempdir().unwrap();
        let cache_root = directory.path().join("cache");
        fs::create_dir_all(&cache_root).unwrap();
        let cached_path = cache_root.join("complete.audio");
        fs::write(&cached_path, b"complete").unwrap();
        let id = ItemId("cached".into());
        let mut desktop = desktop(directory.path());
        desktop
            .session
            .model
            .add_item(LibraryItem::DirectAudio {
                id: id.clone(),
                title: "Cached".into(),
                source: MediaSource::Cached {
                    path: cached_path.to_string_lossy().into_owned(),
                    origin_url: "https://example.test/cached.mp3".into(),
                    representation: Box::default(),
                },
            })
            .unwrap();
        let mut state = RedshankSurfaceState::default();
        desktop
            .command(&mut state, CompactCommand::RemoveCachedItem(id.clone()))
            .unwrap();
        assert!(cached_path.exists());
        assert!(matches!(
            desktop.session.model.library[&id].source(),
            MediaSource::Enclosure { .. }
        ));

        desktop
            .persistence
            .reply_sender
            .send(IoReply::Saved {
                revision: desktop.persistence.revision,
                result: Err("disk full".into()),
                execution: None,
            })
            .unwrap();
        desktop.poll(&mut state);
        assert!(cached_path.exists());
        assert_eq!(desktop.cache_removals.len(), 1);

        desktop
            .persistence
            .reply_sender
            .send(IoReply::Saved {
                revision: desktop.persistence.revision,
                result: Ok(()),
                execution: None,
            })
            .unwrap();
        for _ in 0..100 {
            desktop.poll(&mut state);
            if desktop.cache_removals_in_flight == 0 {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!cached_path.exists());
        assert_eq!(desktop.cache_removals_in_flight, 0);
    }

    #[test]
    fn voice_blob_is_removed_only_after_note_deletion_is_durable() {
        let directory = tempfile::tempdir().unwrap();
        let digest = "a".repeat(64);
        let blob_id = format!("voice:{digest}");
        let voice_root = directory.path().join("voice");
        fs::create_dir_all(&voice_root).unwrap();
        let blob_path = voice_root.join(format!("{digest}.wav"));
        fs::write(&blob_path, b"voice").unwrap();
        let mut desktop = desktop(directory.path());
        let id = AnnotationId("voice-note".into());
        desktop
            .session
            .model
            .add_annotation(Annotation {
                id: id.clone(),
                target: CaptureAnchor {
                    fingerprint: None,
                    item_id: ItemId("a".into()),
                    offset_ms: 321,
                    end_offset_ms: None,
                    pressed_offset_ms: None,
                    representation: Default::default(),
                },
                body: NoteBody::Audio {
                    blob_id,
                    media_type: "audio/wav".into(),
                    duration_ms: 500,
                },
                created_at_ms: 1,
                privacy: Default::default(),
            })
            .unwrap();
        let mut state = RedshankSurfaceState::default();
        desktop
            .command(&mut state, CompactCommand::DeleteNote(id))
            .unwrap();
        assert!(blob_path.exists());

        desktop
            .persistence
            .reply_sender
            .send(IoReply::Saved {
                revision: desktop.persistence.revision,
                result: Ok(()),
                execution: None,
            })
            .unwrap();
        for _ in 0..100 {
            desktop.poll(&mut state);
            if desktop.voice_removals_in_flight == 0 && desktop.voice_removals.is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!blob_path.exists());
    }

    #[test]
    fn removing_selected_library_item_clears_player_queue_and_editor() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = desktop(directory.path());
        let id = ItemId("a".into());
        desktop.session.selected = Some(id.clone());
        desktop.session.model.selected_item = Some(id.clone());
        desktop.session.model.enqueue(&id).unwrap();
        let mut state = RedshankSurfaceState::default();
        state.text_capture = Some(TextCapture {
            anchor: CaptureAnchor {
                fingerprint: None,
                item_id: id.clone(),
                offset_ms: 321,
                end_offset_ms: None,
                pressed_offset_ms: None,
                representation: Default::default(),
            },
            draft: "draft".into(),
            end_offset_ms: None,
        });
        state.editing_note = Some(AnnotationId("draft".into()));
        state.set_text_draft("draft");

        desktop
            .command(&mut state, CompactCommand::RemoveLibraryItem(id.clone()))
            .unwrap();

        assert!(!desktop.session.model.library.contains_key(&id));
        assert!(desktop.session.model.queue.is_empty());
        assert_eq!(desktop.session.selected, None);
        assert_eq!(desktop.session.model.selected_item, None);
        assert!(state.text_capture.is_none());
        assert!(state.editing_note.is_none());
        assert_eq!(state.text_editor.text(), "");
        assert_eq!(state.notice.as_deref(), Some("Removed from library"));
    }

    #[test]
    fn host_routes_typing_to_editor_and_command_enter_to_note_save() {
        let directory = tempfile::tempdir().unwrap();
        let desktop = Rc::new(RefCell::new(desktop(directory.path())));
        let anchor = CaptureAnchor {
            fingerprint: None,
            item_id: ItemId("a".into()),
            offset_ms: 321,
            end_offset_ms: None,
            pressed_offset_ms: None,
            representation: Default::default(),
        };
        let mut state = RedshankSurfaceState::default();
        state.text_capture = Some(TextCapture {
            anchor: anchor.clone(),
            draft: String::new(),
            end_offset_ms: None,
        });
        let mut state = DesktopState {
            window_commands: Default::default(),
            surface: state,
            appearance: Default::default(),
        };
        let app_sheet = state
            .appearance
            .take_stylesheet_change(&state.surface)
            .unwrap();
        let mut host = cambium_genet_winit_host::Harness::with_hooks(
            Init {
                state,
                logic: appearance::root as Logic,
                sheet: app_sheet,
                // Headless focus routing; no face has to be registered for it.
                fonts: Vec::new(),
                images: Vec::new(),
            },
            hooks(Rc::clone(&desktop), Rc::new(RefCell::new(None))),
        );
        host.layout_at(860.0, 680.0);
        for _ in 0..40 {
            if note_editor_focused(host.runner()) {
                break;
            }
            host.tab(true);
        }
        assert!(
            note_editor_focused(host.runner()),
            "keyboard must reach the note editor"
        );
        host.key_char("n");
        host.key_injected("ote");
        assert_eq!(host.state().surface.text_editor.text(), "note");
        host.press_key(&KeyPress {
            key: Key::Named(NamedKey::Enter),
            text: None,
            modifiers: cambium_genet_winit_host::Modifiers {
                ctrl: true,
                ..Default::default()
            },
            repeat: false,
        });
        assert_eq!(desktop.borrow().session.model.annotations.len(), 1);
        let note = desktop
            .borrow()
            .session
            .model
            .annotations
            .values()
            .next()
            .unwrap()
            .clone();
        assert_eq!(note.target, anchor);
        assert_eq!(
            note.body,
            NoteBody::Text {
                plain_text: "note".into()
            }
        );
    }

    #[test]
    fn capture_projection_seals_redacted_ui_and_actual_persistence() {
        let directory = tempfile::tempdir().unwrap();
        let desktop = Rc::new(RefCell::new(desktop(directory.path())));
        {
            let mut owner = desktop.borrow_mut();
            owner.persistence.revision = 8;
            owner.persistence.durable = 3;
            owner.persistence.in_flight = Some(7);
            owner.persistence.failed = true;
        }
        let capture = diagnostics::CaptureContext::new(true, desktop.clone()).unwrap();
        let mut state = RedshankSurfaceState::default();
        let secret = "private-file-feed-title-token";
        state.selected_feed = Some(secret.into());
        state.notice = Some(secret.into());
        state.compact.transport = redshank_surfaces::TransportState::Unavailable(secret.into());
        state.set_text_draft(secret);
        state.compact.now_playing = Some(redshank_surfaces::NowPlaying {
            item_id: ItemId(secret.into()),
            title: secret.into(),
            feed_title: Some(secret.into()),
            face: redshank_surfaces::Face::Artwork(secret.into()),
            source: redshank_surfaces::SourceKind::Local,
            position_ms: 42,
            duration_ms: None,
            resumed_from_ms: None,
            buffered_percent: 100,
            markers: Vec::new(),
        });
        let projection = capture.seal(&state).unwrap();
        let encoded = serde_json::to_string(&projection.product).unwrap();
        assert!(!encoded.contains(secret));
        assert!(encoded.len() < 4096);
        assert_eq!(projection.fields["transport"], "UNAVAILABLE");
        assert_eq!(
            projection.product["persistence_at_seal"]["dirty_revision"],
            8
        );
        assert_eq!(
            projection.product["persistence_at_seal"]["durable_revision"],
            3
        );
        assert_eq!(
            projection.product["persistence_at_seal"]["in_flight_revision"],
            7
        );
        assert_eq!(projection.product["persistence_at_seal"]["failed"], true);
        assert!(projection.product["diagnostic_admission_cut"].is_null());
        assert!(projection.product["semantic_revision"].is_null());
        assert!(projection.product["operation_cause"].is_null());
        state.active_tab = redshank_surfaces::SurfaceTab::Notes;
        desktop.borrow_mut().persistence.durable = 8;
        assert_eq!(projection.product["rendered_ui"]["tab"], "Listen");
        assert_eq!(
            projection.product["persistence_at_seal"]["durable_revision"],
            3
        );
        let later = capture.seal(&state).unwrap();
        assert_eq!(later.product["rendered_ui"]["tab"], "Notes");
        assert_eq!(later.product["persistence_at_seal"]["durable_revision"], 8);
    }

    #[test]
    fn capture_projection_is_opt_in_and_uses_a_fixed_fresh_run() {
        let directory = tempfile::tempdir().unwrap();
        let desktop = Rc::new(RefCell::new(desktop(directory.path())));
        assert!(diagnostics::CaptureContext::new(false, desktop.clone()).is_none());
        let first = diagnostics::CaptureContext::new(true, desktop.clone()).unwrap();
        let second = diagnostics::CaptureContext::new(true, desktop).unwrap();
        assert_eq!(first.observer().run, first.observer().run);
        assert_ne!(first.observer().run, second.observer().run);
        assert!(first.observer().run.len() <= 128);
    }

    #[test]
    fn capture_projection_fails_on_an_owner_borrow_conflict() {
        let directory = tempfile::tempdir().unwrap();
        let desktop = Rc::new(RefCell::new(desktop(directory.path())));
        let capture = diagnostics::CaptureContext::new(true, desktop.clone()).unwrap();
        let guard = desktop.borrow_mut();
        assert!(capture.seal(&RedshankSurfaceState::default()).is_err());
        drop(guard);
        assert!(capture.seal(&RedshankSurfaceState::default()).is_ok());
    }

    pub(super) fn desktop(directory: &std::path::Path) -> Desktop {
        let mut model = RedshankModel::default();
        model
            .add_item(LibraryItem::LocalAudio {
                id: ItemId("a".into()),
                title: "A".into(),
                source: MediaSource::Local {
                    path: "a.mp3".into(),
                },
            })
            .unwrap();
        let fetch = own_fetch();
        Desktop {
            fetch: fetch.clone(),
            session: Session::new(model),
            runtime: PlaybackRuntime::start_with(fetch),
            persistence: Persistence::start(JsonDirectoryStore::new(directory)),
            dialog_pending: false,
            cache_pending: None,
            cache_removals: Vec::new(),
            cache_removals_in_flight: 0,
            voice_capture: LocalVoiceCapture::new(directory),
            voice_session: None,
            ducked: false,
            voice_save_revision: None,
            voice_removals: Vec::new(),
            voice_removals_in_flight: 0,
            feed_pending: None,
            feed_failures: Default::default(),
            transcript_pending: None,
            span_stop_ms: None,
            pending_note_open: None,
            pending_note_seek: None,
            next_note_seek: 0,
            alignment_pending: None,
            microphone_label: None,
            ontology: redshank_model::ontology::load(None),
            export_pending: false,
            data_root: directory.to_owned(),
            closing: false,
            recovery: recovery::Recovery::default(),
            saved_draft: None,
            receipt: None,
            last_progress: Instant::now(),
            last_size: None,
            last_projection: Instant::now(),
            projected_item: None,
        }
    }

    #[test]
    fn feed_failures_are_separate_from_import_diagnostics_and_clear_on_success() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = desktop(directory.path());
        let canonical = "https://example.test/canonical.xml";
        let requested = "https://example.test/feed";
        let imported = redshank_feed::import(
            r#"<rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel><title>Feed</title><item><guid>one</guid><title>One</title><content:encoded>extra</content:encoded><enclosure url="episode.mp3" type="audio/mpeg"/></item></channel></rss>"#,
            canonical,
            10,
        ).unwrap();
        assert!(!imported.subscription.diagnostics.is_empty());
        desktop
            .session
            .model
            .upsert_subscription(imported.subscription.clone());
        let mut state = RedshankSurfaceState::default();
        desktop.project(&mut state, &Default::default());
        assert_eq!(state.feed(canonical).unwrap().failure, None);
        desktop.feed_pending = Some(canonical.into());
        desktop
            .persistence
            .reply_sender
            .send(IoReply::FeedFetched {
                requested_url: canonical.into(),
                result: Err("refresh timed out".into()),
            })
            .unwrap();
        desktop.poll(&mut state);
        assert_eq!(
            state.feed(canonical).unwrap().failure.as_deref(),
            Some("refresh timed out")
        );
        assert!(desktop.feed_pending.is_none());
        desktop
            .feed_failures
            .insert(requested.into(), "earlier alias failure".into());
        desktop
            .feed_failures
            .insert("https://other.test/feed".into(), "unrelated failure".into());
        desktop.feed_pending = Some(requested.into());
        desktop
            .persistence
            .reply_sender
            .send(IoReply::FeedFetched {
                requested_url: requested.into(),
                result: Ok(imported),
            })
            .unwrap();
        desktop.poll(&mut state);
        assert_eq!(state.feed(canonical).unwrap().failure, None);
        assert!(!desktop.feed_failures.contains_key(requested));
        assert!(!desktop.feed_failures.contains_key(canonical));
        assert_eq!(desktop.feed_failures.len(), 1);
        assert!(
            !desktop.session.model.subscriptions[canonical]
                .diagnostics
                .is_empty()
        );
    }

    #[test]
    fn scenario_wait_covers_asynchronous_product_work() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = desktop(directory.path());
        assert!(!desktop.scenario_busy());
        desktop.transcript_pending = Some(PendingTranscript {
            id: ItemId("a".into()),
            removed: false,
        });
        assert!(desktop.scenario_busy());
        desktop.transcript_pending = None;
        desktop.alignment_pending = Some(AnnotationId("note".into()));
        assert!(desktop.scenario_busy());
        desktop.alignment_pending = None;
        desktop.export_pending = true;
        assert!(desktop.scenario_busy());
        desktop.export_pending = false;
        desktop.dialog_pending = true;
        assert!(desktop.scenario_busy());
        desktop.dialog_pending = false;
        desktop.pending_note_seek = Some(1);
        assert!(desktop.scenario_busy());
        desktop.pending_note_seek = None;
        desktop.persistence.in_flight = Some(1);
        assert!(desktop.scenario_busy());
        desktop.persistence.in_flight = None;
        assert!(!desktop.scenario_busy());
    }

    fn wait_for_duck(desktop: &Desktop, expected: Option<u8>) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while desktop.runtime.snapshot().duck_percent != expected {
            assert!(Instant::now() < deadline, "duck never reached {expected:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_capture_ducks_the_output_and_the_lift_follows_the_last_open_capture() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = desktop(directory.path());
        desktop.session.model.settings.capture_playback = CapturePlaybackBehavior::Duck;
        desktop.session.model.settings.duck_volume_percent = 10;
        let mut state = RedshankSurfaceState::default();
        state.text_capture = Some(TextCapture {
            anchor: CaptureAnchor {
                fingerprint: None,
                item_id: ItemId("a".into()),
                offset_ms: 321,
                end_offset_ms: None,
                pressed_offset_ms: None,
                representation: Default::default(),
            },
            draft: String::new(),
            end_offset_ms: None,
        });
        desktop.duck().unwrap();
        wait_for_duck(&desktop, Some(10));

        // The level follows the setting while the capture is still open.
        let mut settings = desktop.session.model.settings.clone();
        settings.duck_volume_percent = 30;
        desktop
            .command(&mut state, CompactCommand::UpdateSettings(settings))
            .unwrap();
        wait_for_duck(&desktop, Some(30));

        // Still held while the text capture is open, however often we settle.
        desktop.settle_duck(&state);
        assert!(desktop.ducked);

        // Lifted once nothing is capturing.
        state.text_capture = None;
        desktop.settle_duck(&state);
        assert!(!desktop.ducked);
        wait_for_duck(&desktop, None);
        // The listener's own volume never moved.
        assert_eq!(
            desktop.runtime.snapshot().volume_percent,
            desktop.session.model.settings.volume_percent
        );
    }

    #[test]
    fn note_draft_survives_failed_save_and_later_typing_survives_success() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = desktop(directory.path());
        let mut state = RedshankSurfaceState::default();
        let anchor = CaptureAnchor {
            fingerprint: None,
            item_id: ItemId("a".into()),
            offset_ms: 123,
            end_offset_ms: None,
            pressed_offset_ms: None,
            representation: Default::default(),
        };
        state.text_capture = Some(TextCapture {
            anchor: anchor.clone(),
            draft: String::new(),
            end_offset_ms: None,
        });
        state.set_text_draft("first version");
        desktop
            .save_note(&mut state, anchor.clone(), "first version".into())
            .unwrap();
        let id = state.editing_note.clone().unwrap();
        desktop
            .persistence
            .reply_sender
            .send(IoReply::Saved {
                revision: 1,
                result: Err("disk full".into()),
                execution: None,
            })
            .unwrap();
        desktop.poll(&mut state);
        assert_eq!(state.text_editor.text(), "first version");
        assert!(state.text_capture.is_some());
        assert_eq!(desktop.persistence.durable, 0);
        state.set_text_draft("second version");
        desktop.closing = true;
        desktop
            .persistence
            .reply_sender
            .send(IoReply::Saved {
                revision: 1,
                result: Ok(()),
                execution: None,
            })
            .unwrap();
        desktop.poll(&mut state);
        assert_eq!(state.text_editor.text(), "second version");
        assert!(!desktop.closing);
        desktop
            .save_note(&mut state, anchor.clone(), "second version".into())
            .unwrap();
        assert_eq!(desktop.session.model.annotations.len(), 1);
        assert_eq!(desktop.session.model.annotations[&id].target, anchor);
        assert_eq!(
            desktop.session.model.annotations[&id].body,
            NoteBody::Text {
                plain_text: "second version".into()
            }
        );
    }

    #[test]
    fn failed_restoration_never_dispatches_writes_after_edits_or_retry() {
        for io_failure in [false, true] {
            let directory = tempfile::tempdir().unwrap();
            let generation = directory.path().join("state-00000000000000000001.json");
            let evidence = if io_failure {
                fs::create_dir(&generation).unwrap();
                generation.join("evidence")
            } else {
                generation.clone()
            };
            fs::write(&evidence, b"original listener evidence").unwrap();
            let (mut model, mut persistence) =
                Persistence::restore(JsonDirectoryStore::new(directory.path()));
            let notice = persistence.recovery_error.clone().unwrap();
            assert!(notice.contains("Not saved"));
            assert!(persistence.requests.is_none());
            // Refusal applies even at revision 0, before any persistent action.
            assert_eq!(persistence.flush(&model), Err(notice.clone()));
            for offset in [10_000, 20_000, 30_000] {
                model.settings.skip_forward_ms = offset;
                persistence.changed();
                persistence.failed = false; // Existing close/retry behavior.
                assert_eq!(persistence.flush(&model), Err(notice.clone()));
                assert!(persistence.in_flight.is_none());
                assert_eq!(persistence.durable, 0);
                assert!(persistence.replies.try_recv().is_err());
                assert_eq!(fs::read(&evidence).unwrap(), b"original listener evidence");
                assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
            }
            // Even a later readable store cannot silently reauthorize this
            // in-memory replacement session: it needs an explicit safe reopen.
            let repaired = directory.path().join("state-00000000000000000002.json");
            fs::write(
                &repaired,
                serde_json::to_vec(&RedshankModel::default()).unwrap(),
            )
            .unwrap();
            persistence.changed();
            assert_eq!(persistence.flush(&model), Err(notice));
            assert_eq!(fs::read(&evidence).unwrap(), b"original listener evidence");
            assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 2);
            persistence.acknowledge(persistence.revision, &Ok(()));
            assert_eq!(persistence.durable, 0);
        }
    }

    pub(super) fn recovery_desktop(directory: &std::path::Path) -> Desktop {
        fs::write(
            directory.join("state-00000000000000000001.json"),
            b"unrecoverable listener",
        )
        .unwrap();
        let (model, persistence) = Persistence::restore(JsonDirectoryStore::new(directory));
        let mut desktop = desktop(directory);
        desktop.session = Session::new(model);
        desktop.persistence = persistence;
        desktop
    }

    #[test]
    fn unchanged_recovery_closes_without_attempting_persistence() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = recovery_desktop(directory.path());
        let mut state = RedshankSurfaceState::default();
        desktop.close(&mut state).unwrap();
        assert!(desktop.ready_to_close());
        desktop.poll(&mut state);
        assert!(desktop.ready_to_close());
        assert!(desktop.persistence.requests.is_none());
        assert_eq!(desktop.persistence.durable, 0);
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
        assert_eq!(
            fs::read(directory.path().join("state-00000000000000000001.json")).unwrap(),
            b"unrecoverable listener"
        );
    }

    #[test]
    fn recovery_close_keeps_work_and_transient_notices_until_explicit_discard() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = recovery_desktop(directory.path());
        let mut state = RedshankSurfaceState::default();
        desktop
            .command(&mut state, CompactCommand::SetRate(125))
            .unwrap();
        state.notice = Some("temporary action notice".into());
        desktop.project(&mut state, &Default::default());
        assert_eq!(state.notice.as_deref(), Some("temporary action notice"));
        assert!(state.recovery.as_ref().unwrap().error.contains("Not saved"));
        let model = desktop.session.model.clone();
        desktop.close(&mut state).unwrap();
        assert!(!desktop.ready_to_close());
        assert!(state.recovery.as_ref().unwrap().close_requested);
        desktop
            .command(&mut state, CompactCommand::KeepWorking)
            .unwrap();
        assert_eq!(desktop.session.model, model);
        assert!(!desktop.recovery.close_requested);
        desktop.close(&mut state).unwrap();
        desktop.export_pending = true;
        assert!(
            desktop
                .command(&mut state, CompactCommand::ExitWithoutSaving)
                .is_err()
        );
        assert!(!desktop.ready_to_close());
        desktop.export_pending = false;
        desktop
            .command(&mut state, CompactCommand::ExitWithoutSaving)
            .unwrap();
        desktop.poll(&mut state);
        assert!(desktop.ready_to_close());
        assert!(desktop.persistence.requests.is_none());
        assert_eq!(desktop.persistence.durable, 0);
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn revision_zero_recovery_draft_is_retained_by_keep_working() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = recovery_desktop(directory.path());
        let mut state = RedshankSurfaceState::default();
        let capture = TextCapture {
            anchor: CaptureAnchor {
                item_id: ItemId("draft-only".into()),
                offset_ms: 12,
                end_offset_ms: None,
                pressed_offset_ms: None,
                representation: Default::default(),
                fingerprint: None,
            },
            draft: "important text".into(),
            end_offset_ms: None,
        };
        state.text_capture = Some(capture.clone());
        state.set_text_draft("important text");
        desktop.close(&mut state).unwrap();
        assert_eq!(desktop.persistence.revision, 0);
        assert!(!desktop.ready_to_close());
        assert!(state.recovery.as_ref().unwrap().dirty);
        desktop
            .command(&mut state, CompactCommand::KeepWorking)
            .unwrap();
        assert_eq!(state.text_capture, Some(capture));
        assert_eq!(state.text_editor.text(), "important text");
        assert!(desktop.session.model.annotations.is_empty());
        assert_eq!(desktop.persistence.revision, 0);
    }

    #[test]
    fn canceled_and_failed_recovery_copy_keep_session_nonwriting() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = recovery_desktop(directory.path());
        let mut state = RedshankSurfaceState::default();
        desktop
            .command(&mut state, CompactCommand::SetRate(125))
            .unwrap();
        desktop.close(&mut state).unwrap();
        desktop.recovery.copying = true;
        desktop
            .persistence
            .reply_sender
            .send(IoReply::RecoveryPicked(None))
            .unwrap();
        desktop.poll(&mut state);
        assert!(
            desktop
                .recovery
                .notice
                .as_ref()
                .unwrap()
                .contains("canceled")
        );
        assert!(!desktop.ready_to_close());
        desktop.recovery.copying = true;
        desktop
            .start_recovery_copy(&mut state, directory.path().to_owned())
            .unwrap();
        for _ in 0..1000 {
            desktop.poll(&mut state);
            if !desktop.recovery.copying {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert!(!desktop.recovery.copying);
        let failure = desktop.recovery.notice.as_ref().unwrap();
        assert!(failure.contains("failed"));
        assert!(failure.contains("outside the original Redshank data directory"));
        assert!(!failure.contains("Io("));
        assert!(!desktop.ready_to_close());
        assert!(desktop.persistence.requests.is_none());
        assert_eq!(desktop.persistence.durable, 0);
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    #[test]
    fn successful_recovery_copy_reopens_and_closes_without_original_durability() {
        let parent = tempfile::tempdir().unwrap();
        let original = parent.path().join("original");
        fs::create_dir(&original).unwrap();
        let mut desktop = recovery_desktop(&original);
        let mut state = RedshankSurfaceState::default();
        desktop
            .command(&mut state, CompactCommand::SetRate(125))
            .unwrap();
        desktop.close(&mut state).unwrap();
        desktop.recovery.copying = true;
        let copy = parent.path().join("copy");
        desktop
            .start_recovery_copy(&mut state, copy.clone())
            .unwrap();
        assert!(
            desktop
                .command(&mut state, CompactCommand::ExitWithoutSaving)
                .is_err()
        );
        for _ in 0..1000 {
            desktop.poll(&mut state);
            if !desktop.recovery.copying {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert!(desktop.ready_to_close());
        let (model, persistence) = Persistence::restore(JsonDirectoryStore::new(&copy));
        assert_eq!(model.settings.playback_rate_percent, 125);
        assert!(persistence.recovery_error.is_none());
        assert!(persistence.requests.is_some());
        assert!(desktop.persistence.requests.is_none());
        assert_eq!(desktop.persistence.durable, 0);
        assert_eq!(fs::read_dir(&original).unwrap().count(), 1);
        assert_eq!(
            fs::read(original.join("state-00000000000000000001.json")).unwrap(),
            b"unrecoverable listener"
        );
    }

    #[test]
    fn successful_restoration_admits_empty_or_older_valid_state() {
        let directory = tempfile::tempdir().unwrap();
        let (model, persistence) = Persistence::restore(JsonDirectoryStore::new(directory.path()));
        assert_eq!(model, RedshankModel::default());
        assert!(persistence.requests.is_some());
        assert!(persistence.recovery_error.is_none());
        drop(persistence);

        let mut expected = model;
        expected.settings.skip_forward_ms = 45_000;
        JsonDirectoryStore::new(directory.path())
            .save(&expected)
            .unwrap();
        let corrupt = directory.path().join("state-00000000000000000002.json");
        fs::write(&corrupt, b"invalid newer state").unwrap();
        let (model, mut persistence) =
            Persistence::restore(JsonDirectoryStore::new(directory.path()));
        assert_eq!(model, expected);
        assert!(persistence.recovery_error.is_none());
        assert_eq!(fs::read(corrupt).unwrap(), b"invalid newer state");
        persistence.changed();
        persistence.flush(&model).unwrap();
        let IoReply::Saved {
            revision, result, ..
        } = persistence
            .replies
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
        else {
            panic!("wrong reply")
        };
        assert!(result.is_ok());
        persistence.acknowledge(revision, &result);
        assert_eq!(persistence.durable, 1);
        assert_eq!(
            JsonDirectoryStore::new(directory.path()).load().unwrap(),
            Some(expected)
        );
    }

    #[test]
    fn failed_save_preserves_dirty_revision_and_can_retry() {
        let directory = tempfile::tempdir().unwrap();
        let mut persistence = Persistence::start(JsonDirectoryStore::new(directory.path()));
        persistence.changed();
        persistence.in_flight = Some(1);
        persistence.acknowledge(1, &Err("disk full".into()));
        assert_eq!(persistence.durable, 0);
        assert_eq!(persistence.revision, 1);
        persistence.failed = false;
        persistence.flush(&RedshankModel::default()).unwrap();
        let IoReply::Saved {
            revision, result, ..
        } = persistence
            .replies
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
        else {
            panic!("wrong reply")
        };
        persistence.acknowledge(revision, &result);
        assert_eq!(persistence.durable, 1);
        assert!(
            JsonDirectoryStore::new(directory.path())
                .load()
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn later_mutation_remains_dirty_after_earlier_save_ack() {
        let directory = tempfile::tempdir().unwrap();
        let mut persistence = Persistence::start(JsonDirectoryStore::new(directory.path()));
        persistence.changed();
        persistence.flush(&RedshankModel::default()).unwrap();
        persistence.changed();
        let IoReply::Saved {
            revision, result, ..
        } = persistence
            .replies
            .recv_timeout(Duration::from_secs(5))
            .unwrap()
        else {
            panic!("wrong reply")
        };
        persistence.acknowledge(revision, &result);
        assert_eq!(persistence.durable, 1);
        assert_eq!(persistence.revision, 2);
    }

    fn pending_note_request(token: u64) -> PendingNoteOpen {
        PendingNoteOpen {
            token,
            id: AnnotationId("pending-note".into()),
            approximate: false,
            play: false,
            span: false,
        }
    }

    #[test]
    fn changing_tabs_or_volume_keeps_the_pending_note_open() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = desktop(directory.path());
        let mut state = RedshankSurfaceState::default();
        desktop.pending_note_open = Some(pending_note_request(7));

        for command in [
            CompactCommand::SelectTab(redshank_surfaces::SurfaceTab::Notes),
            CompactCommand::SetVolume(35),
        ] {
            desktop.command(&mut state, command).unwrap();
            let pending = desktop.pending_note_open.as_ref().unwrap();
            assert_eq!(pending.token, 7);
            assert_eq!(pending.id, AnnotationId("pending-note".into()));
            assert!(!pending.approximate);
            assert!(!pending.play);
            assert!(!pending.span);
        }
        assert_eq!(state.active_tab, redshank_surfaces::SurfaceTab::Notes);
        assert_eq!(desktop.session.model.settings.volume_percent, 35);
    }

    #[test]
    fn a_new_note_action_cancels_a_pending_open_even_when_it_fails() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = desktop(directory.path());
        let mut state = RedshankSurfaceState::default();
        for command in [
            CompactCommand::BeginTextNote,
            CompactCommand::PlayVoiceNote(AnnotationId("missing-voice-note".into())),
        ] {
            desktop.pending_note_open = Some(pending_note_request(7));
            assert!(desktop.command(&mut state, command).is_err());
            assert!(desktop.pending_note_open.is_none());
            assert!(state.text_capture.is_none());
        }
    }

    #[test]
    fn closing_cancels_a_pending_note_open() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = desktop(directory.path());
        let mut state = RedshankSurfaceState::default();
        desktop.pending_note_open = Some(pending_note_request(7));
        desktop.span_stop_ms = Some(12_000);
        desktop.close(&mut state).unwrap();
        assert!(desktop.pending_note_open.is_none());
        assert!(desktop.span_stop_ms.is_none());
        assert!(desktop.closing);
    }

    #[test]
    fn failed_transport_commands_do_not_release_the_note_progress_hold() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = desktop(directory.path());
        let mut state = RedshankSurfaceState::default();
        assert_eq!(desktop.runtime.snapshot().state, PlaybackState::Empty);

        for command in [CompactCommand::Play, CompactCommand::Pause] {
            desktop.pending_note_open = Some(pending_note_request(7));
            desktop.session.hold_progress = true;
            assert!(desktop.command(&mut state, command).is_err());
            assert!(desktop.session.hold_progress);
            assert!(desktop.pending_note_open.is_none());
            assert!(desktop.session.model.progress.is_empty());
        }
    }

    #[test]
    fn a_refused_replacement_note_keeps_the_accepted_seeks_progress_ack() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = desktop(directory.path());
        desktop.session.selected = Some(ItemId("a".into()));
        desktop.session.token = 7;
        desktop.session.hold_progress = true;
        desktop.pending_note_seek = Some(41);
        let id = AnnotationId("unproven-note".into());
        let target = CaptureAnchor {
            fingerprint: None,
            item_id: ItemId("a".into()),
            offset_ms: 4_000,
            end_offset_ms: None,
            pressed_offset_ms: None,
            representation: Default::default(),
        };
        desktop
            .session
            .model
            .add_text_annotation(id.clone(), target, "note".into(), 1)
            .unwrap();
        let note = desktop.session.model.annotations[&id].clone();
        // The earlier accepted approximate seek is still in flight. A new
        // exact open waits for a ready snapshot and then refuses its evidence.
        desktop.open_note_target(&note, false, true, false).unwrap();
        assert_eq!(desktop.pending_note_seek, Some(41));
        let ready = redshank_playback::PlaybackSnapshot {
            load_token: Some(7),
            state: PlaybackState::Paused,
            ..Default::default()
        };
        let request = desktop.pending_note_open.take().unwrap();
        assert!(desktop.finish_note_open(request, &ready).is_err());
        assert_eq!(desktop.pending_note_seek, Some(41));
        assert!(desktop.session.hold_progress);
    }

    #[test]
    fn editing_an_old_text_note_preserves_its_target_without_loading_audio() {
        let directory = tempfile::tempdir().unwrap();
        let mut desktop = desktop(directory.path());
        let mut state = RedshankSurfaceState::default();
        let id = AnnotationId("old-note".into());
        let target = CaptureAnchor {
            fingerprint: None,
            item_id: ItemId("a".into()),
            offset_ms: 42_000,
            end_offset_ms: Some(45_000),
            pressed_offset_ms: Some(42_500),
            representation: redshank_model::RepresentationReceipt {
                complete_digest: Some("blake3:old-copy".into()),
                ..Default::default()
            },
        };
        desktop
            .session
            .model
            .add_text_annotation(id.clone(), target.clone(), "original wording".into(), 1)
            .unwrap();
        let before = desktop.runtime.snapshot();
        let token = desktop.session.token;
        desktop.pending_note_open = Some(pending_note_request(7));

        desktop
            .command(&mut state, CompactCommand::BeginEditNote(id.clone()))
            .unwrap();

        assert_eq!(state.editing_note.as_ref(), Some(&id));
        assert_eq!(state.text_capture.as_ref().unwrap().anchor, target);
        assert_eq!(
            state.text_capture.as_ref().unwrap().end_offset_ms,
            Some(45_000)
        );
        assert_eq!(state.text_editor.text(), "original wording");
        assert_eq!(desktop.session.model.annotations[&id].target, target);
        assert_eq!(desktop.runtime.snapshot(), before);
        assert_eq!(desktop.session.token, token);
        assert!(desktop.session.selected.is_none());
        assert!(desktop.pending_note_open.is_none());
    }
}
