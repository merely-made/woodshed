#![forbid(unsafe_code)]

use std::{
    sync::{Arc, Mutex, mpsc},
    time::Instant,
};

use anyhow::{Result, anyhow};
use fetch::Fetch;
use redshank_model::{MediaSource, RepresentationReceipt};

#[cfg(feature = "native")]
mod alignment;
#[cfg(feature = "native")]
mod backend;
mod fingerprint;
#[cfg(feature = "native")]
pub use alignment::realign_local;
pub use fingerprint::FingerprintContext;
#[cfg(not(feature = "native"))]
pub fn realign_local(
    _: &std::path::Path,
    _: &redshank_model::RepresentationReceipt,
    _: &redshank_model::TimedTarget,
    _: &redshank_model::ListenerSettings,
) -> std::result::Result<redshank_model::DerivedPosition, String> {
    Err("Native audio is not included in this build".into())
}
#[cfg(feature = "native")]
mod controller_adapter;
#[cfg(feature = "native")]
mod hosted;
#[cfg(feature = "native")]
mod http_range;
#[cfg(feature = "native")]
pub use hosted::PlaybackMount;
#[cfg(feature = "native")]
mod output;
#[cfg(feature = "native")]
mod worker;

#[cfg(feature = "native")]
pub(crate) use backend::Backend;
#[cfg(all(test, feature = "native"))]
use backend::{Decoded, RateStage, consume_frames, decode_packet, drained, open_http, open_local};

pub type HostBlobReader = Arc<dyn Fn(&str) -> std::result::Result<Vec<u8>, String> + Send + Sync>;
pub const MAX_HOST_BLOB_BYTES: usize = 16 * 1024 * 1024;

#[cfg(feature = "native")]
/// Exercise the playback decoder to the end without opening an audio device.
///
/// # Errors
/// Rejects oversized, empty or undecodable recordings.
pub fn check_host_audio(bytes: &[u8]) -> std::result::Result<(), String> {
    if bytes.len() > MAX_HOST_BLOB_BYTES {
        return Err("This recording exceeds the 16 MiB host playback limit.".into());
    }
    let (mut decoder, _) = backend::open_memory(bytes.to_vec()).map_err(|e| e.to_string())?;
    let mut heard = false;
    loop {
        match backend::decode_packet(&mut decoder)? {
            backend::Decoded::Frames(samples) => {
                if !samples.iter().all(|v| v.is_finite()) {
                    return Err("This recording contains invalid audio samples.".into());
                }
                heard |= !samples.is_empty();
            },
            backend::Decoded::EndOfFile if heard => return Ok(()),
            backend::Decoded::EndOfFile => return Err("No playable audio was found.".into()),
            backend::Decoded::Skipped => {},
        }
    }
}

pub const NATIVE_AUDIO_AVAILABLE: bool = cfg!(feature = "native");

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PlaybackState {
    Empty,
    Loading,
    Paused,
    Playing,
    Ended,
    Unavailable(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PreviewState {
    Loading,
    Playing,
    Ended,
    Unavailable(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreviewSnapshot {
    pub id: String,
    pub state: PreviewState,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PlaybackSnapshot {
    pub load_token: Option<u64>,
    pub completed_note_seek: Option<u64>,
    pub representation: Option<RepresentationReceipt>,
    pub fingerprint_context: Option<Arc<FingerprintContext>>,
    pub state: PlaybackState,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub source: Option<String>,
    pub rate_percent: u16,
    pub volume_percent: u8,
    pub duck_percent: Option<u8>,
    pub buffered_percent: u8,
    pub preview: Option<PreviewSnapshot>,
}

impl Default for PlaybackSnapshot {
    fn default() -> Self {
        Self {
            load_token: None,
            completed_note_seek: None,
            representation: None,
            fingerprint_context: None,
            state: PlaybackState::Empty,
            position_ms: 0,
            duration_ms: None,
            source: None,
            rate_percent: 100,
            volume_percent: 100,
            duck_percent: None,
            buffered_percent: 0,
            preview: None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum PlaybackCommand {
    Load {
        token: u64,
        source: MediaSource,
        resume_ms: u64,
    },
    Play,
    Pause,
    Stop,
    Seek(u64),
    SeekNote {
        token: u64,
        request_id: u64,
        position_ms: u64,
    },
    SetRate(u16),
    SetVolume(u8),
    Duck(u8),
    Unduck,
    StartPreview {
        id: String,
        source: MediaSource,
    },
    StopPreview,
    Shutdown,
    #[cfg(test)]
    CrashWorker,
    #[cfg(test)]
    InspectControls(mpsc::Sender<(u16, Option<u16>, u8)>),
}

type Wake = Arc<dyn Fn() + Send + Sync>;
pub(crate) struct SnapshotCell {
    pub(crate) value: PlaybackSnapshot,
    pub(crate) wake: Option<Wake>,
    pub(crate) last_wake: Instant,
}

struct RuntimeInner {
    commands: mpsc::Sender<PlaybackCommand>,
    snapshot: Arc<Mutex<SnapshotCell>>,
}

impl Drop for RuntimeInner {
    fn drop(&mut self) {
        let _ = self.commands.send(PlaybackCommand::Shutdown);
    }
}

#[derive(Clone)]
pub struct PlaybackRuntime {
    inner: Arc<RuntimeInner>,
}

pub fn own_fetch() -> Arc<dyn Fetch> {
    Arc::new(fetch::NetFetch::new(&fetch::Stores::in_memory()).expect("build the fetch runtime"))
}

impl PlaybackRuntime {
    pub fn start() -> Self {
        Self::start_with(own_fetch())
    }

    pub fn start_with(fetch: Arc<dyn Fetch>) -> Self {
        Self::start_with_blobs(fetch, None)
    }

    pub fn start_with_blobs(fetch: Arc<dyn Fetch>, blobs: Option<HostBlobReader>) -> Self {
        #[cfg(feature = "native")]
        {
            Self::spawn(fetch, blobs, None).expect("spawn Redshank playback worker")
        }
        #[cfg(not(feature = "native"))]
        {
            drop((fetch, blobs));
            let (runtime, _) = Self::channel();
            runtime.inner.snapshot.lock().unwrap().value.state =
                PlaybackState::Unavailable("Native audio is not included in this build".into());
            runtime
        }
    }

    #[cfg(feature = "native")]
    pub fn mount(
        host: &audio_runtime::AudioHost,
        fetch: Arc<dyn Fetch>,
        blobs: Option<HostBlobReader>,
    ) -> Result<(Self, PlaybackMount)> {
        let (mount, client) = PlaybackMount::new(host)?;
        Ok((Self::spawn(fetch, blobs, Some(client))?, mount))
    }

    #[cfg(feature = "native")]
    fn spawn(
        fetch: Arc<dyn Fetch>,
        blobs: Option<HostBlobReader>,
        hosted: Option<hosted::HostedClient>,
    ) -> Result<Self> {
        let (runtime, receiver) = Self::channel();
        let snapshot = Arc::clone(&runtime.inner.snapshot);
        std::thread::Builder::new()
            .name("redshank-playback".into())
            .spawn(move || worker::run(receiver, snapshot, fetch, blobs, hosted))?;
        Ok(runtime)
    }

    fn channel() -> (Self, mpsc::Receiver<PlaybackCommand>) {
        let (sender, receiver) = mpsc::channel();
        let snapshot = Arc::new(Mutex::new(SnapshotCell {
            value: PlaybackSnapshot::default(),
            wake: None,
            last_wake: Instant::now(),
        }));
        (
            Self {
                inner: Arc::new(RuntimeInner {
                    commands: sender,
                    snapshot,
                }),
            },
            receiver,
        )
    }

    pub fn command(&self, command: PlaybackCommand) -> Result<()> {
        self.inner
            .commands
            .send(command)
            .map_err(|_| anyhow!("Redshank playback runtime stopped"))
    }

    pub fn snapshot(&self) -> PlaybackSnapshot {
        self.inner
            .snapshot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .value
            .clone()
    }

    pub fn set_wake(&self, wake: Wake) {
        self.inner
            .snapshot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .wake = Some(wake);
    }
}

#[cfg(all(test, feature = "native"))]
mod tests;

#[cfg(all(test, not(feature = "native")))]
mod contract_tests;
