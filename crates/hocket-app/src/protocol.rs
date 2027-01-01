use super::*;
use armillary::RequestId;
use hocket_model::{NodeId, TimeSignature, TrackId};
use hocket_project::media::MediaBuffer;
use hocket_recorder::StemSource;
use std::sync::{Arc, atomic::AtomicBool};

/// Issued by the app. Echo this unchanged, including on cancellation and failure.
/// The instance distinguishes re-created panels that reuse a mount and project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket {
    pub mount: RecorderMount,
    pub scope: ProjectScope,
    pub request: RequestId,
    instance: SessionId,
}

impl Ticket {
    pub(crate) fn issue(app: &mut HocketApp) -> Self {
        Self {
            mount: app.mount,
            scope: app.project_scope(),
            request: app.requests.issue(),
            instance: app.instance,
        }
    }

    pub(crate) fn belongs_to(self, app: &HocketApp) -> bool {
        self.mount == app.mount
            && self.instance == app.instance
            && self.scope == app.project_scope()
    }

    pub fn reply(self, update: Update) -> Reply {
        Reply {
            ticket: self,
            update,
        }
    }
}

pub struct Request {
    pub ticket: Ticket,
    pub command: Command,
}

pub struct Reply {
    pub ticket: Ticket,
    pub update: Update,
}

/// The host resolves this key to an open project and its exact merge basis.
/// Each successful fetch, refresh or keep returns a fresh key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LibrarySource {
    pub id: SessionId,
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Title {
    pub name: String,
    pub named_at_ms: u64,
}

impl Default for Title {
    fn default() -> Self {
        Self {
            name: "untitled".into(),
            named_at_ms: 0,
        }
    }
}

pub struct Listed {
    pub id: SessionId,
    pub title: Title,
    pub changed_at_ms: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    This,
    Other,
}

pub enum LibraryCommand {
    Choose,
    Open,
    List,
    Fetch(SessionId),
    Keep {
        source: Option<LibrarySource>,
        title: Title,
        bundle: ProjectBundle,
        media: InMemoryStore,
    },
    Refresh {
        source: LibrarySource,
        side: Option<Side>,
    },
    Remove(SessionId),
}

pub enum PlaceRequest {
    Show,
    Act(mere_places::Action),
}

pub enum LibraryUpdate {
    Listed(Vec<Listed>),
    Removed(SessionId, Vec<Listed>),
    Fetched {
        source: LibrarySource,
        title: Title,
        loaded: LoadedProject,
    },
    Kept {
        source: LibrarySource,
        title: Title,
        behind: bool,
    },
}

pub enum Notice {
    Changed,
    Conflict(String),
    Audio(Vec<MediaBuffer>),
}

pub enum PackSource {
    Bundled,
    ChooseFolder,
}

/// The host owns all dialogs and I/O. An absent save path asks for a destination.
pub enum Command {
    Open,
    Save {
        path: Option<PathBuf>,
        bundle: ProjectBundle,
        media: InMemoryStore,
        allowed_missing: BTreeSet<MediaRef>,
        saved_head: NodeId,
    },
    ExportMix {
        name: String,
        session: Session,
        media: InMemoryStore,
        solo: BTreeSet<TrackId>,
        length: ExportLength,
    },
    Library(LibraryCommand),
    LoadPack {
        source: PackSource,
        before: Option<String>,
    },
    ExportMidi {
        selection: audio_packs::PackSelection,
    },
    RenderPack {
        selection: audio_packs::PackSelection,
        revision: String,
        track: TrackId,
        bpm: f32,
        meter: TimeSignature,
        bars: u8,
    },
    WriteAudio {
        label: String,
        wav: Vec<u8>,
    },
    ReadAudio,
    CopyToken,
    PasteRecipient,
    WriteHandoff {
        name: String,
        recipient: Ed25519PublicKey,
        bundle: ProjectBundle,
        media: InMemoryStore,
    },
    ReadHandoff,
    Separate {
        source: StemSource,
        samples: Vec<f32>,
        sample_rate: u32,
        cancel: Arc<AtomicBool>,
    },
}

pub enum Update {
    Cancelled,
    Failed(String),
    Opened {
        path: PathBuf,
        loaded: LoadedProject,
    },
    Saved {
        path: PathBuf,
        saved_head: NodeId,
        incomplete: bool,
    },
    Exported {
        path: PathBuf,
    },
    Library(LibraryUpdate),
    /// Echo the ticket that established the open library source.
    Notice {
        source: LibrarySource,
        notice: Notice,
    },
    PackLoaded(audio_packs::PackSelection),
    PackRendered(Vec<f32>),
    AudioWritten,
    AudioRead(Option<Vec<u8>>),
    TokenCopied,
    Recipient(Ed25519PublicKey),
    HandoffWritten {
        path: PathBuf,
    },
    HandoffReceived(ReceivedHandoff),
    StemProgress(f32),
    Separated(Vec<(String, Vec<f32>, u32)>),
}
