use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProjectScope {
    pub generation: u64,
    pub session: SessionId,
}

pub struct ProjectRevision {
    bundle: ProjectBundle,
    media_count: usize,
    missing_media: BTreeSet<MediaRef>,
}

impl ProjectRevision {
    pub fn saving(bundle: &ProjectBundle, media: &InMemoryStore, recorder: &Recorder) -> Self {
        Self {
            bundle: bundle.clone(),
            media_count: media.len(),
            missing_media: recorder.missing_media.clone(),
        }
    }

    pub fn session(&self) -> SessionId {
        self.bundle.session.id
    }
    pub fn head(&self) -> hocket_model::NodeId {
        self.bundle.history.head
    }

    pub fn current(recorder: &Recorder) -> Self {
        Self {
            bundle: recorder.project_bundle(),
            media_count: recorder.store.len(),
            missing_media: recorder.missing_media.clone(),
        }
    }

    pub fn matches(&self, recorder: &Recorder) -> bool {
        self.bundle.audio_pack == recorder.audio_pack
            && self.bundle.session == recorder.session
            && self.bundle.history == recorder.history
            && self.media_count == recorder.store.len()
            && self.missing_media == recorder.missing_media
    }
}

pub enum ProjectStatus {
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
    FilesOnly(String),
    Error(String),
}

impl ProjectStatus {
    pub fn label(&self, dirty: bool, from_file: bool) -> String {
        match self {
            ProjectStatus::Saving => "saving".to_string(),
            ProjectStatus::Loading => "opening".to_string(),
            ProjectStatus::Exporting => "exporting mix".to_string(),
            ProjectStatus::WritingHandoff => "writing hand-off".to_string(),
            ProjectStatus::ReadingHandoff => "opening hand-off".to_string(),
            ProjectStatus::Saved => {
                if dirty {
                    "unsaved changes".to_string()
                } else if from_file {
                    "opened from a file".to_string()
                } else {
                    "saved".to_string()
                }
            },
            ProjectStatus::IncompleteCopy if dirty => {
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
            ProjectStatus::FilesOnly(_) if dirty => "unsaved changes · .hock files".into(),
            ProjectStatus::FilesOnly(_) => "using .hock files".into(),
            ProjectStatus::Error(message) => format!("project error: {message}"),
            ProjectStatus::Idle => {
                if dirty {
                    "unsaved changes".to_string()
                } else {
                    "new session".to_string()
                }
            },
        }
    }
}
