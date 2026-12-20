use ringdown_model::{EffectCatalog, Phase, ToneEffect, ToneSpec};
use std::path::PathBuf;

pub trait AppLink {
    fn request(&mut self, id: u64, request: AppRequest);
    fn poll(&mut self) -> Vec<AppEvent>;
    fn effect_catalog(&self) -> EffectCatalog;
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppRequest {
    Connect,
    Release,
    ReadStatus,
    SwitchSlot(u8),
    ApplyEdit(ToneEdit),
    PushSlot {
        slot: u8,
        tone: ToneSpec,
    },
    RestoreProfile(Vec<Option<ToneSpec>>),
    Metronome(MetronomeRequest),
    FetchLatestLoop {
        to: PathBuf,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum ToneEdit {
    Effect {
        slot: u8,
        index: usize,
        effect: ToneEffect,
    },
    Gain {
        slot: u8,
        gain_db: f32,
    },
    SustainKilled {
        slot: u8,
        killed: bool,
    },
}
impl ToneEdit {
    pub fn slot(&self) -> u8 {
        match self {
            Self::Effect { slot, .. }
            | Self::Gain { slot, .. }
            | Self::SustainKilled { slot, .. } => *slot,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MetronomeRequest {
    Start,
    Stop,
    Set {
        bpm: Option<u16>,
        beats_per_bar: Option<u8>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct GuitarStatus {
    pub identity: String,
    pub firmware: String,
    pub battery: Option<u8>,
    pub storage_gb: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SlotOutcome {
    Sent {
        parsed: bool,
    },
    Refused(String),
    Unknown(String),
    Skipped,
    NotSent,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppEvent {
    Phase { phase: Phase, detail: String },
    Done { request_id: u64 },
    Status {
        request_id: u64,
        status: GuitarStatus,
    },
    Sent { request_id: u64, parsed: bool },
    Refused { request_id: u64, reason: String },
    Timeout { request_id: u64, detail: String },
    Slot {
        request_id: u64,
        slot: u8,
        outcome: SlotOutcome,
    },
    LoopFetched {
        request_id: u64,
        path: PathBuf,
        bpm: u32,
        meter: (u32, u32),
        bars: u32,
    },
}
impl AppEvent {
    pub fn answers(&self) -> Option<u64> {
        match self {
            Self::Phase { .. } | Self::Slot { .. } => None,
            Self::Done { request_id }
            | Self::Status { request_id, .. }
            | Self::Sent { request_id, .. }
            | Self::Refused { request_id, .. }
            | Self::Timeout { request_id, .. }
            | Self::LoopFetched { request_id, .. } => Some(*request_id),
        }
    }
}
