pub use hocket_model::{PhraseId, SessionId, TrackId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use woodshedding::identity::{CardId, WorkingSetId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LoopSegmentId {
    pub set: WorkingSetId,
    pub card: CardId,
}

pub const CAPTURE_VERSION: u32 = 4;
pub const PER_BEAT_CLOCK: &str = "per-beat-v1";
pub const SECONDS_CLOCK: &str = "seconds-v1";
pub const PCM_VERSION: u32 = 1;
pub const MAX_CAPTURE_TAKES: usize = 256;
pub const MAX_CAPTURE_FRAMES: usize = 16_777_216;
pub const PCM_HEADER_BYTES: usize = 24;
pub const MAX_PCM_BYTES: usize = PCM_HEADER_BYTES + MAX_CAPTURE_FRAMES * 4;

pub const PCM_MAGIC: &[u8; 8] = b"WSHPCM\0\0";
pub const WAVPACK_MAGIC: &[u8; 8] = b"WSHWVC\0\0";
pub const WAVPACK_VERSION: u32 = 1;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LoopCaptureCodec {
    #[default]
    LegacyRawF32V1,
    RawF32V1,
    WavpackF32V1,
    Unsupported(String),
}

impl LoopCaptureCodec {
    fn is_legacy(&self) -> bool {
        matches!(self, Self::LegacyRawF32V1)
    }
}

impl Serialize for LoopCaptureCodec {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(match self {
            Self::LegacyRawF32V1 => "legacy-raw-f32-v1",
            Self::RawF32V1 => "raw-f32-v1",
            Self::WavpackF32V1 => "wavpack-f32-v1",
            Self::Unsupported(name) => name,
        })
    }
}

impl<'de> Deserialize<'de> for LoopCaptureCodec {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        Ok(match name.as_str() {
            "legacy-raw-f32-v1" => Self::LegacyRawF32V1,
            "raw-f32-v1" => Self::RawF32V1,
            "wavpack-f32-v1" => Self::WavpackF32V1,
            _ => Self::Unsupported(name),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LoopCaptureManifest {
    pub version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub namespace: Option<String>,
    pub takes: Vec<LoopCaptureRef>,
}

impl Default for LoopCaptureManifest {
    fn default() -> Self {
        Self {
            version: CAPTURE_VERSION,
            namespace: None,
            takes: Vec::new(),
        }
    }
}

impl LoopCaptureManifest {
    pub fn is_empty(&self) -> bool {
        matches!(self.version, 1 | 2 | 3 | CAPTURE_VERSION)
            && self.namespace.is_none()
            && self.takes.is_empty()
    }

    pub fn validate_retained(&self) -> Result<(), String> {
        if self.takes.len() > MAX_CAPTURE_TAKES {
            return Err("Loop capture manifest exceeds 256 takes.".into());
        }
        match &self.namespace {
            Some(namespace) => validate_namespace(namespace)?,
            None if !self.takes.is_empty() => {
                return Err("Loop capture takes require an artifact namespace.".into());
            },
            None => {},
        }
        let mut seen = BTreeSet::new();
        let mut frames = 0usize;
        for take in &self.takes {
            if !take.id.set.is_assigned() || !take.id.card.is_assigned() {
                return Err("Loop capture requires a nonzero Set/Card identity.".into());
            }
            if !seen.insert(take.id) {
                return Err("Loop capture manifest repeats a Set/Card identity.".into());
            }
            frames = frames
                .checked_add(take.frames)
                .filter(|total| *total <= MAX_CAPTURE_FRAMES)
                .ok_or("Loop capture manifest exceeds its total frame budget.")?;
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<(), String> {
        self.validate_retained()?;
        if !matches!(self.version, 1 | 2 | 3 | CAPTURE_VERSION) {
            return Err("Unsupported loop capture manifest version.".into());
        }
        for take in &self.takes {
            take.validate()?;
            if self.version < 4 && take.seconds.is_some() {
                return Err("Seconds capture clocks require manifest version 4.".into());
            }
            if self.version < 3 && take.clock.is_some() {
                return Err("Explicit capture clock policies require manifest version 3.".into());
            }
            if self.version == 1 && take.codec != LoopCaptureCodec::LegacyRawF32V1 {
                return Err("Version-one loop capture manifests require legacy raw PCM.".into());
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoopCaptureRef {
    pub id: LoopSegmentId,
    pub bpm: f32,
    pub beats: u8,
    pub bars: u8,
    pub sample_rate: u32,
    pub frames: usize,
    pub digest: String,
    #[serde(default, skip_serializing_if = "LoopCaptureCodec::is_legacy")]
    pub codec: LoopCaptureCodec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
}

impl LoopCaptureRef {
    pub fn validate_header(&self, bytes: &[u8]) -> Result<(), String> {
        self.validate()?;
        let (magic, expected_version, compressed) = match &self.codec {
            LoopCaptureCodec::WavpackF32V1 => (WAVPACK_MAGIC, WAVPACK_VERSION, true),
            LoopCaptureCodec::RawF32V1 | LoopCaptureCodec::LegacyRawF32V1 => {
                (PCM_MAGIC, PCM_VERSION, false)
            },
            LoopCaptureCodec::Unsupported(name) => {
                return Err(format!("Unsupported loop capture codec: {name}."));
            },
        };
        if !(PCM_HEADER_BYTES..=MAX_PCM_BYTES).contains(&bytes.len()) || &bytes[..8] != magic {
            return Err("Loop PCM has an invalid or truncated header.".into());
        }
        let version = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        let rate = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
        let frames = u64::from_le_bytes(bytes[16..24].try_into().unwrap());
        if version != expected_version || rate != self.sample_rate || frames != self.frames as u64 {
            return Err(
                "Loop PCM header version, sample rate or frame count differs from its reference."
                    .into(),
            );
        }
        let raw_length = PCM_HEADER_BYTES + self.frames * 4;
        if compressed && (bytes.len() <= PCM_HEADER_BYTES || bytes.len() >= raw_length) {
            return Err("Loop compressed PCM has an invalid header or storage bound.".into());
        }
        if !compressed && bytes.len() != raw_length {
            return Err("Loop PCM payload length differs from its frame header.".into());
        }
        Ok(())
    }

    pub fn legacy_clock(&self) -> bool {
        self.clock.is_none() && self.seconds.is_none()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.id.set.0 == 0 || self.id.card.0 == 0 {
            return Err("Loop capture requires a nonzero Set/Card identity.".into());
        }
        validate_pcm_shape(self.sample_rate, self.frames)?;
        validate_clock(
            self.bpm,
            self.beats,
            self.bars,
            self.clock.as_deref(),
            self.seconds,
            Some((self.sample_rate, self.frames)),
        )?;
        validate_hex(&self.digest, 64, "digest")?;
        Ok(())
    }
}

fn validate_clock(
    bpm: f32,
    beats: u8,
    bars: u8,
    clock: Option<&str>,
    seconds: Option<f64>,
    recorded: Option<(u32, usize)>,
) -> Result<(), String> {
    if !bpm.is_finite() || bpm < 1.0 || !(1..=16).contains(&beats) {
        return Err("Loop capture has an invalid tempo, meter or hold.".into());
    }
    match (clock, seconds) {
        (Some(SECONDS_CLOCK), Some(seconds)) => {
            if bars != 0 || !seconds.is_finite() || seconds < 0.5 {
                return Err("Seconds capture requires a finite duration of at least 0.5 seconds and zero bars.".into());
            }
            if let Some((rate, recorded_frames)) = recorded {
                let frames = audio_primitives::timing::seconds_to_frames(seconds, rate)
                    .map_err(|reason| format!("Seconds capture clock is invalid: {reason}."))?;
                if frames > MAX_CAPTURE_FRAMES as u64 || frames as usize != recorded_frames {
                    return Err("Seconds capture frame count differs from its recorded clock or exceeds its bounded budget.".into());
                }
            }
        },
        (None | Some(PER_BEAT_CLOCK), None) if bars > 0 => {},
        (Some(SECONDS_CLOCK), None) => {
            return Err("Seconds capture clock requires explicit seconds metadata.".into());
        },
        (None | Some(PER_BEAT_CLOCK), Some(_)) => {
            return Err("Seconds metadata requires the seconds-v1 capture clock.".into());
        },
        (None | Some(PER_BEAT_CLOCK), None) => {
            return Err("Bars capture requires a positive bar count.".into());
        },
        _ => return Err("Unsupported loop capture clock policy.".into()),
    }
    Ok(())
}

pub const TAKE_LINKS_VERSION: u32 = 1;
pub const MAX_TAKE_LINKS: usize = MAX_CAPTURE_TAKES * 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TakeTiming {
    pub bpm: f32,
    pub beats: u8,
    pub bars: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<String>,
}

impl TakeTiming {
    pub fn validate(&self) -> Result<(), String> {
        validate_clock(
            self.bpm,
            self.beats,
            self.bars,
            self.clock.as_deref(),
            self.seconds,
            None,
        )
    }

    pub fn of_ref(take: &LoopCaptureRef) -> Self {
        Self {
            bpm: take.bpm,
            beats: take.beats,
            bars: take.bars,
            seconds: take.seconds,
            clock: take.clock.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TakeLink {
    pub id: LoopSegmentId,
    pub track: TrackId,
    pub phrase: PhraseId,
    pub timing: TakeTiming,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveTake {
    pub id: LoopSegmentId,
    pub phrase: PhraseId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GuitarTake {
    pub track: TrackId,
    pub phrase: PhraseId,
    pub timing: TakeTiming,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TakeLinks {
    pub version: u32,
    pub session: SessionId,
    pub links: Vec<TakeLink>,
    pub active: Vec<ActiveTake>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub guitar: Vec<GuitarTake>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guitar_active: Option<PhraseId>,
}

impl Default for TakeLinks {
    fn default() -> Self {
        Self {
            version: TAKE_LINKS_VERSION,
            session: SessionId(Default::default()),
            links: Vec::new(),
            active: Vec::new(),
            guitar: Vec::new(),
            guitar_active: None,
        }
    }
}

impl TakeLinks {
    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
            && self.active.is_empty()
            && self.guitar.is_empty()
            && self.guitar_active.is_none()
    }

    pub fn active_guitar(&self) -> Option<&GuitarTake> {
        let phrase = self.guitar_active?;
        self.guitar.iter().find(|take| take.phrase == phrase)
    }

    pub fn active_phrase(&self, id: LoopSegmentId) -> Option<PhraseId> {
        self.active
            .iter()
            .find(|active| active.id == id)
            .map(|active| active.phrase)
    }

    pub fn link(&self, phrase: PhraseId) -> Option<&TakeLink> {
        self.links.iter().find(|link| link.phrase == phrase)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != TAKE_LINKS_VERSION {
            return Err("Unsupported take link version.".into());
        }
        if self.session.0.is_nil() && !self.is_empty() {
            return Err("Take links require a Hocket session identity.".into());
        }
        if self.links.len() + self.guitar.len() > MAX_TAKE_LINKS {
            return Err(format!("Take links exceed {MAX_TAKE_LINKS} entries."));
        }
        let mut phrases = BTreeSet::new();
        for link in &self.links {
            if !link.id.set.is_assigned() || !link.id.card.is_assigned() {
                return Err("Take link requires a nonzero Set/Card identity.".into());
            }
            if !phrases.insert(link.phrase) {
                return Err("Take links repeat a Hocket phrase.".into());
            }
            link.timing.validate()?;
        }
        for take in &self.guitar {
            if !phrases.insert(take.phrase) {
                return Err("Take links repeat a Hocket phrase.".into());
            }
            take.timing.validate()?;
        }
        if self.guitar_active.is_some() && self.active_guitar().is_none() {
            return Err("Active guitar loop points at a phrase it does not link.".into());
        }
        let mut cards = BTreeSet::new();
        for active in &self.active {
            if !cards.insert(active.id) {
                return Err("Take links repeat an active Card.".into());
            }
            if !self
                .links
                .iter()
                .any(|link| link.id == active.id && link.phrase == active.phrase)
            {
                return Err("Active take points at a phrase its Card does not link.".into());
            }
        }
        Ok(())
    }
}

pub fn validate_pcm_shape(rate: u32, frames: usize) -> Result<(), String> {
    if !(1_000..=384_000).contains(&rate) {
        return Err("Loop PCM sample rate must be within 1000..=384000 Hz.".into());
    }
    if frames == 0 || frames > MAX_CAPTURE_FRAMES {
        return Err("Loop PCM frame count is empty or exceeds its bounded budget.".into());
    }
    Ok(())
}

pub fn validate_namespace(namespace: &str) -> Result<(), String> {
    validate_hex(namespace, 32, "artifact namespace")
}

fn validate_hex(value: &str, length: usize, label: &str) -> Result<(), String> {
    if value.len() != length
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(format!(
            "Loop PCM {label} must be exactly {length} lowercase hexadecimal characters."
        ));
    }
    Ok(())
}

pub fn pcm_key(namespace: &str, digest: &str) -> Result<String, String> {
    validate_namespace(namespace)?;
    validate_hex(digest, 64, "digest")?;
    Ok(format!("loop-pcm/{namespace}/{digest}"))
}

#[cfg(test)]
mod take_link_tests;
