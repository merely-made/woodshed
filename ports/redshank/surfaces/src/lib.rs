#![forbid(unsafe_code)]

pub mod dock;
pub mod rail;
pub mod scene;
pub mod shell;
pub mod surface_api;
pub mod tabs;
pub mod theme;

use cambium::{AnyView, GenetCtx, GenetElement, TextInput};
use redshank_model::{
    AnnotationId, CaptureAnchor, FeedSubscription, ItemId, LibraryItem, ListenerSettings,
    NotePrivacy,
};

pub use surface_api::{CompactDock, compact_descriptor, compact_session};
pub use theme::{FONTS, sheet};

pub type CompactView = Box<dyn AnyView<CompactPlayerState, (), GenetCtx, GenetElement>>;
pub type FullView = Box<dyn AnyView<RedshankSurfaceState, (), GenetCtx, GenetElement>>;

pub use dock::{capture_surface, compact_surface, player_surface};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TransportState {
    Empty,
    Paused,
    Playing,
    Buffering,
    Completed,
    Unavailable(String),
}

impl TransportState {
    pub fn spoken_status(&self) -> &str {
        match self {
            Self::Empty => "Nothing loaded",
            Self::Paused => "Paused",
            Self::Playing => "Playing",
            Self::Buffering => "Buffering",
            Self::Completed => "Completed",
            Self::Unavailable(message) => message,
        }
    }

    pub fn micro_word(&self) -> &str {
        match self {
            Self::Empty => "IDLE",
            Self::Paused => "PAUSED",
            Self::Playing => "PLAYING",
            Self::Buffering => "BUFFERING",
            Self::Completed => "COMPLETED",
            Self::Unavailable(_) => "UNAVAILABLE",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SourceKind {
    #[default]
    Local,
    Cloud,
    Offline,
    HostBlob,
}

impl SourceKind {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Local => "LOCAL",
            Self::Cloud => "CLOUD",
            Self::Offline => "OFFLINE",
            Self::HostBlob => "HOST",
        }
    }

    pub fn from_item(item: &LibraryItem) -> Self {
        match item.source() {
            redshank_model::MediaSource::Local { .. } => Self::Local,
            redshank_model::MediaSource::Enclosure { .. } => Self::Cloud,
            redshank_model::MediaSource::Cached { .. } => Self::Offline,
            redshank_model::MediaSource::HostBlob { .. } => Self::HostBlob,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Face {
    Artwork(String),
    Tag(String),
}

impl Default for Face {
    fn default() -> Self {
        Self::Tag(String::new())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NoteMarker {
    pub id: AnnotationId,
    pub offset_ms: u64,
    pub end_offset_ms: Option<u64>,
    pub kind: NoteKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoteKind {
    Text,
    Voice,
}

impl NoteKind {
    pub fn micro_word(self) -> &'static str {
        match self {
            Self::Text => "TEXT",
            Self::Voice => "VOICE",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NowPlaying {
    pub item_id: ItemId,
    pub title: String,
    pub feed_title: Option<String>,
    pub face: Face,
    pub source: SourceKind,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub resumed_from_ms: Option<u64>,
    pub buffered_percent: u8,
    pub markers: Vec<NoteMarker>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Recording {
    pub elapsed_ms: u64,
    pub anchor_ms: u64,
    pub paused_for_capture: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SurfaceTab {
    #[default]
    Listen,
    Library,
    Notes,
    Overview,
    Settings,
}

impl SurfaceTab {
    pub const ALL: [Self; 5] = [
        Self::Listen,
        Self::Library,
        Self::Notes,
        Self::Overview,
        Self::Settings,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Listen => "Listen",
            Self::Library => "Library",
            Self::Notes => "Notes",
            Self::Overview => "Overview",
            Self::Settings => "Settings",
        }
    }

    pub fn panel_id(self) -> &'static str {
        match self {
            Self::Listen => "redshank-listen-panel",
            Self::Library => "redshank-library-panel",
            Self::Notes => "redshank-notes-panel",
            Self::Overview => "redshank-overview-panel",
            Self::Settings => "redshank-settings-panel",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Layout {
    #[default]
    Dock,
    Rail,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Scene {
    #[default]
    Chain,
    Orrery,
    Trail,
}

impl Scene {
    pub const ALL: [Self; 3] = [Self::Chain, Self::Orrery, Self::Trail];

    pub fn label(self) -> &'static str {
        match self {
            Self::Chain => "chain",
            Self::Orrery => "orrery",
            Self::Trail => "trail",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NotesFilter {
    #[default]
    ThisEpisode,
    AllNotes,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ListenPane {
    #[default]
    Queue,
    Notes,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MenuTarget {
    Queue(ItemId),
    Note(AnnotationId),
    Feed(String),
    Episode(ItemId),
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RepresentationSummary {
    pub retrieved_at_ms: Option<u64>,
    pub short_digest: Option<String>,
    pub matches: Option<bool>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CompactCommand {
    SaveTranscript {
        item_id: ItemId,
        resource: redshank_model::FeedTranscript,
    },
    Play,
    Pause,
    Replay,
    Seek(u64),
    SkipBackward(u64),
    SkipForward(u64),
    SetRate(u16),
    SetVolume(u8),
    AddTextNote,
    BeginVoiceNote,
    FinishVoiceNote,
    CancelVoiceNote,
    OpenVoiceNote(AnnotationId),
    PlayVoiceNote(AnnotationId),
    StopVoiceNote(AnnotationId),
    BeginTextNote,
    CancelTextNote,
    SaveTextNote {
        anchor: CaptureAnchor,
        plain_text: String,
    },
    SaveSpanNote {
        anchor: CaptureAnchor,
        end_offset_ms: u64,
        plain_text: String,
    },
    OpenNote(AnnotationId),
    OpenNoteApproximately(AnnotationId),
    RealignNote(AnnotationId),
    OpenAlignedNote(AnnotationId),
    PlaySpan(AnnotationId),
    SelectItem(ItemId),
    Enqueue(ItemId),
    Dequeue(ItemId),
    RemoveLibraryItem(ItemId),
    MoveQueue {
        from: usize,
        to: usize,
    },
    DeleteNote(AnnotationId),
    SetNotePrivacy {
        id: AnnotationId,
        privacy: NotePrivacy,
    },
    EditNote {
        id: AnnotationId,
        plain_text: String,
    },
    BeginEditNote(AnnotationId),
    OpenLocalFile,
    CacheItem(ItemId),
    RemoveCachedItem(ItemId),
    RetryItem(ItemId),
    PinItem(ItemId),
    Subscribe(String),
    RefreshSubscription(String),
    SelectFeed(Option<String>),
    SelectTab(SurfaceTab),
    SelectScene(Scene),
    SetLayout(Layout),
    SetNotesFilter(NotesFilter),
    ToggleMenu(Option<MenuTarget>),
    ToggleCluster(u64),
    SelectListenPane(ListenPane),
    ExportAnnotations,
    ExportNoteClip(AnnotationId),
    UpdateSettings(ListenerSettings),
    SaveRecoveryCopy,
    KeepWorking,
    ExitWithoutSaving,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NoteOpenWarning {
    pub id: AnnotationId,
    pub message: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompactPlayerState {
    pub transport: TransportState,
    pub now_playing: Option<NowPlaying>,
    pub skip_backward_ms: u64,
    pub skip_forward_ms: u64,
    pub rate_percent: u16,
    pub volume_percent: u8,
    pub text_capture_available: Option<bool>,
    pub voice_capture_available: bool,
    pub voice_capture_active: bool,
    pub recording: Option<Recording>,
    pub note_warning: Option<NoteOpenWarning>,
    commands: Vec<CompactCommand>,
}

impl Default for CompactPlayerState {
    fn default() -> Self {
        Self {
            transport: TransportState::Empty,
            now_playing: None,
            skip_backward_ms: 15_000,
            skip_forward_ms: 30_000,
            rate_percent: 100,
            volume_percent: 80,
            text_capture_available: None,
            voice_capture_available: false,
            voice_capture_active: false,
            recording: None,
            note_warning: None,
            commands: Vec::new(),
        }
    }
}

impl CompactPlayerState {
    pub fn drain_commands(&mut self) -> impl Iterator<Item = CompactCommand> + '_ {
        self.commands.drain(..)
    }

    pub fn request(&mut self, command: CompactCommand) {
        self.commands.push(command);
    }

    pub fn transport_enabled(&self) -> bool {
        self.now_playing.is_some()
            && !matches!(
                self.transport,
                TransportState::Empty | TransportState::Buffering | TransportState::Unavailable(_)
            )
    }

    pub fn text_capture_enabled(&self) -> bool {
        self.now_playing.is_some()
            && self
                .text_capture_available
                .unwrap_or_else(|| self.transport_enabled())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TextCapture {
    pub anchor: CaptureAnchor,
    pub draft: String,
    pub end_offset_ms: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NoteSummaryBody {
    Text(String),
    Voice {
        duration_ms: u64,
        preview: VoiceNotePreview,
    },
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum VoiceNotePreview {
    #[default]
    Idle,
    Loading,
    Playing {
        position_ms: u64,
    },
    Ended,
    Unavailable(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NoteSummary {
    pub id: AnnotationId,
    pub item_id: ItemId,
    pub offset_ms: u64,
    pub end_offset_ms: Option<u64>,
    pub body: NoteSummaryBody,
    pub private: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NoteRowActions {
    #[default]
    Full,
    PrivacyOnly,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NoteAlignment {
    Unavailable(String),
    Download,
    Ready,
    Running,
    Aligned {
        position_ms: u64,
        score_per_mille: u16,
    },
}

impl NoteSummary {
    pub fn kind(&self) -> NoteKind {
        match self.body {
            NoteSummaryBody::Text(_) => NoteKind::Text,
            NoteSummaryBody::Voice { .. } => NoteKind::Voice,
        }
    }

    pub fn marker(&self) -> NoteMarker {
        NoteMarker {
            id: self.id.clone(),
            offset_ms: self.offset_ms,
            end_offset_ms: self.end_offset_ms,
            kind: self.kind(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ItemRow {
    pub id: ItemId,
    pub title: String,
    pub feed_url: Option<String>,
    pub feed_title: Option<String>,
    pub face: Face,
    pub source: SourceKind,
    pub duration_ms: Option<u64>,
    pub position_ms: u64,
    pub completed: bool,
    pub published: Option<String>,
    pub cached_bytes: Option<u64>,
    pub note_count: usize,
    pub unavailable: Option<String>,
    pub pinned: bool,
    pub representation: Option<RepresentationSummary>,
}

impl ItemRow {
    pub fn listened(&self) -> f32 {
        if self.completed {
            return 1.0;
        }
        match self.duration_ms {
            Some(duration) if duration > 0 => {
                (self.position_ms as f32 / duration as f32).clamp(0.0, 1.0)
            },
            _ => 0.0,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FeedRow {
    pub feed_url: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub face: Face,
    pub episode_count: usize,
    pub unplayed_count: usize,
    pub offline_bytes: u64,
    pub last_refreshed_ms: Option<u64>,
    pub failure: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListeningSessionRow {
    pub item_id: ItemId,
    pub title: String,
    pub start_ms: u64,
    pub stop_ms: u64,
    pub duration_ms: Option<u64>,
    pub day_label: String,
    pub wall_clock: String,
    pub note_offsets_ms: Vec<u64>,
    pub completed: bool,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Seed {
    #[default]
    Wetland,
    BrandShell,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Mode {
    #[default]
    Dark,
    Light,
    HcDark,
    HcLight,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RecoveryState {
    pub error: String,
    pub dirty: bool,
    pub close_requested: bool,
    pub copying: bool,
    pub copy_notice: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Default)]
pub struct RedshankSurfaceState {
    pub note_row_actions: NoteRowActions,
    pub note_clip_export_available: bool,
    pub transcript: Option<(
        ItemId,
        redshank_model::SavedTranscript,
        timed_text::Transcript,
    )>,
    pub active_tab: SurfaceTab,
    pub layout: Layout,
    pub scene: Scene,
    pub notes_filter: NotesFilter,
    pub seed: Seed,
    pub mode: Mode,
    pub compact: CompactPlayerState,
    pub library: Vec<LibraryItem>,
    pub items: Vec<ItemRow>,
    pub subscriptions: Vec<FeedSubscription>,
    pub feeds: Vec<FeedRow>,
    pub selected_feed: Option<String>,
    pub queue: Vec<ItemId>,
    pub notes: Vec<NoteSummary>,
    pub note_identities:
        std::collections::BTreeMap<AnnotationId, redshank_model::RepresentationIdentity>,
    pub note_alignments: std::collections::BTreeMap<AnnotationId, NoteAlignment>,
    pub sessions: Vec<ListeningSessionRow>,
    pub settings: ListenerSettings,
    pub cache_used_bytes: u64,
    pub microphone_label: Option<String>,
    pub text_capture: Option<TextCapture>,
    pub text_editor: TextInput,
    pub feed_url_editor: TextInput,
    pub notice: Option<String>,
    pub recovery: Option<RecoveryState>,
    pub editing_note: Option<AnnotationId>,
    pub open_menu: Option<MenuTarget>,
    pub expanded_clusters: Vec<u64>,
    pub listen_pane: ListenPane,
    commands: Vec<CompactCommand>,
}

impl RedshankSurfaceState {
    pub fn note_identity(&self, id: &AnnotationId) -> redshank_model::RepresentationIdentity {
        self.note_identities.get(id).copied().unwrap_or_default()
    }

    pub fn drain_commands(&mut self) -> impl Iterator<Item = CompactCommand> + '_ {
        let mut commands: Vec<_> = self.compact.drain_commands().collect();
        commands.append(&mut self.commands);
        commands.into_iter()
    }

    pub fn request(&mut self, command: CompactCommand) {
        self.commands.push(command);
    }

    pub fn set_text_draft(&mut self, draft: impl Into<String>) {
        let draft = draft.into();
        if let Some(capture) = &mut self.text_capture {
            capture.draft = draft.clone();
        }
        self.text_editor = TextInput::new(draft);
    }

    pub fn item(&self, id: &ItemId) -> Option<&ItemRow> {
        self.items.iter().find(|item| &item.id == id)
    }

    pub fn selected_item(&self) -> Option<&ItemRow> {
        let id = &self.compact.now_playing.as_ref()?.item_id;
        self.item(id)
    }

    pub fn feed(&self, url: &str) -> Option<&FeedRow> {
        self.feeds.iter().find(|feed| feed.feed_url == url)
    }

    pub fn current_feed(&self) -> Option<&FeedRow> {
        if let Some(url) = &self.selected_feed {
            return self.feed(url);
        }
        if let Some(url) = self
            .selected_item()
            .and_then(|item| item.feed_url.as_deref())
        {
            return self.feed(url);
        }
        self.feeds.first()
    }

    fn selected_notes(&self) -> Vec<&NoteSummary> {
        let Some(id) = self.compact.now_playing.as_ref().map(|now| &now.item_id) else {
            return Vec::new();
        };
        self.notes
            .iter()
            .filter(|note| &note.item_id == id)
            .collect()
    }

    pub fn playhead_cluster(&self) -> Option<u64> {
        let position = self.compact.now_playing.as_ref()?.position_ms;
        let groups = note_clusters(&self.selected_notes());
        groups
            .iter()
            .rev()
            .find(|group| group[0].offset_ms <= position)
            .or_else(|| groups.first())
            .map(|group| cluster_key(group))
    }

    pub fn seed_expanded_clusters(&mut self) {
        self.expanded_clusters = self.playhead_cluster().into_iter().collect();
    }

    pub fn cluster_expanded(&self, key: u64) -> bool {
        self.expanded_clusters.contains(&key)
    }

    pub fn menu_is_open(&self, target: &MenuTarget) -> bool {
        self.open_menu.as_ref() == Some(target)
    }

    pub fn apply_presentation(&mut self, command: &CompactCommand) -> bool {
        match command {
            CompactCommand::ToggleMenu(target) => self.open_menu = target.clone(),
            CompactCommand::ToggleCluster(key) => {
                match self.expanded_clusters.iter().position(|open| open == key) {
                    Some(at) => {
                        self.expanded_clusters.remove(at);
                    },
                    None => self.expanded_clusters.push(*key),
                }
            },
            CompactCommand::SelectListenPane(pane) => self.listen_pane = *pane,
            _ => return false,
        }
        true
    }

    pub fn scope_class(&self) -> &'static str {
        match (self.seed, self.mode) {
            (Seed::Wetland, Mode::Dark) => "t-redshank",
            (Seed::Wetland, Mode::Light) => "t-redshank-light",
            (Seed::Wetland, Mode::HcDark) => "t-redshank-hc-dark",
            (Seed::Wetland, Mode::HcLight) => "t-redshank-hc-light",
            (Seed::BrandShell, Mode::Dark) => "t-dark",
            (Seed::BrandShell, Mode::Light) => "t-light",
            (Seed::BrandShell, Mode::HcDark) => "t-hc-dark",
            (Seed::BrandShell, Mode::HcLight) => "t-hc-light",
        }
    }
}

pub const CLUSTER_MS: u64 = 10_000;

pub fn cluster_key(group: &[&NoteSummary]) -> u64 {
    group.first().map_or(0, |note| note.offset_ms)
}

pub fn note_clusters<'a>(notes: &[&'a NoteSummary]) -> Vec<Vec<&'a NoteSummary>> {
    let mut points: Vec<&NoteSummary> = notes
        .iter()
        .copied()
        .filter(|note| note.end_offset_ms.is_none())
        .collect();
    points.sort_by_key(|note| note.offset_ms);
    let mut out: Vec<Vec<&NoteSummary>> = Vec::new();
    for note in points {
        match out.last_mut() {
            Some(group) if note.offset_ms.saturating_sub(group[0].offset_ms) <= CLUSTER_MS => {
                group.push(note)
            },
            _ => out.push(vec![note]),
        }
    }
    out
}

pub fn format_time(milliseconds: u64) -> String {
    let seconds = milliseconds / 1_000;
    let hours = seconds / 3_600;
    let minutes = (seconds % 3_600) / 60;
    let seconds = seconds % 60;
    if hours == 0 {
        format!("{minutes}:{seconds:02}")
    } else {
        format!("{hours}:{minutes:02}:{seconds:02}")
    }
}

pub fn format_span(milliseconds: u64) -> String {
    let minutes = milliseconds / 60_000;
    if minutes >= 60 {
        format!("{}h {}m", minutes / 60, minutes % 60)
    } else {
        format!("{minutes}m")
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const MIB: u64 = 1024 * 1024;
    if bytes >= 1024 * MIB {
        format!("{:.1} GiB", bytes as f64 / (1024 * MIB) as f64)
    } else {
        format!("{} MiB", bytes / MIB)
    }
}

pub fn format_date(at_ms: u64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let z = (at_ms / 86_400_000) as i64 + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as usize;
    format!("{} {day}", MONTHS[(month - 1).min(11)])
}

pub fn short_digest(digest: &str) -> Option<String> {
    let hex = digest.rsplit(':').next()?;
    (hex.len() >= 8).then(|| hex[..8].to_owned())
}

pub fn percent(position_ms: u64, duration_ms: Option<u64>) -> f32 {
    match duration_ms {
        Some(duration) if duration > 0 => {
            (position_ms as f32 / duration as f32 * 100.0).clamp(0.0, 100.0)
        },
        _ => 0.0,
    }
}

pub fn surface(state: &RedshankSurfaceState) -> FullView {
    shell::surface(state)
}
