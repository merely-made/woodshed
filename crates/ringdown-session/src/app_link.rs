//! The app-link seam (GUI plan R6). The implementation lives in the private
//! `ports/ringdown/crates/ringdown-app-link` and is absent from default
//! builds (G1). Requests carry a session-assigned id; every request is
//! answered by exactly one terminal event with that id, in request order.
//! A request whose outcome is unknown is answered [`AppEvent::Timeout`] and
//! is never retried by either side.
use ringdown_model::{EffectCatalog, Phase, ToneEffect, ToneSpec};
use std::path::PathBuf;

pub trait AppLink {
    /// Queue one request. Nothing is sent before `Connect` succeeds; a
    /// request without a connection is refused.
    fn request(&mut self, id: u64, request: AppRequest);
    /// Events since the last call, oldest first.
    fn poll(&mut self) -> Vec<AppEvent>;
    fn effect_catalog(&self) -> EffectCatalog;
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppRequest {
    Connect,
    Release,
    ReadStatus,
    /// Select a slot, 0..=8.
    SwitchSlot(u8),
    /// One live edit of a slot the session last applied.
    ApplyEdit(ToneEdit),
    /// Make the slot hold `tone`: empty its chain, then write the tone.
    PushSlot {
        slot: u8,
        tone: ToneSpec,
    },
    /// Push every known slot in order, reporting each; `None` slots are
    /// skipped. Stops at the first unknown outcome.
    RestoreProfile(Vec<Option<ToneSpec>>),
    Metronome(MetronomeRequest),
    /// Copy the newest loop recording to `to` (a new file).
    FetchLatestLoop {
        to: PathBuf,
    },
}

/// The live writes a parameter edit can make.
#[derive(Clone, Debug, PartialEq)]
pub enum ToneEdit {
    /// Replace the effect at `index` in the slot's chain (knob or bypass).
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

/// The guitar's own metronome. The beat unit is never written: the firmware
/// drops most denominators while answering `true`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MetronomeRequest {
    Start,
    Stop,
    /// Change tempo and beats per bar; `None` leaves a field alone.
    Set {
        bpm: Option<u16>,
        beats_per_bar: Option<u8>,
    },
}

/// What the guitar said about itself.
#[derive(Clone, Debug, PartialEq)]
pub struct GuitarStatus {
    /// Model and processor serial.
    pub identity: String,
    /// Both processors' firmware versions.
    pub firmware: String,
    pub battery: Option<u8>,
    pub storage_gb: Option<f32>,
}

/// One slot of a [`AppRequest::RestoreProfile`].
#[derive(Clone, Debug, PartialEq)]
pub enum SlotOutcome {
    /// Every write was answered; `parsed` when every answer was `true`.
    Sent {
        parsed: bool,
    },
    Refused(String),
    /// No answer in time, or the link failed mid-write.
    Unknown(String),
    /// Nothing known for the slot; nothing sent.
    Skipped,
    /// Not attempted: an earlier slot's outcome was unknown.
    NotSent,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppEvent {
    /// The link's state changed. Not an answer to any one request.
    Phase { phase: Phase, detail: String },
    /// Answers `Connect`, `Release` and `RestoreProfile`.
    Done { request_id: u64 },
    /// Answers `ReadStatus`.
    Status {
        request_id: u64,
        status: GuitarStatus,
    },
    /// Answers a write: the guitar parsed it (`true`) or answered `false`.
    /// Parsed is not applied; nothing here claims the guitar changed.
    Sent { request_id: u64, parsed: bool },
    /// Refused before the wire, or answered with an error.
    Refused { request_id: u64, reason: String },
    /// Outcome unknown: no answer in time, or the link failed mid-request.
    /// Never retried.
    Timeout { request_id: u64, detail: String },
    /// One slot of a `RestoreProfile`, before its `Done`.
    Slot {
        request_id: u64,
        slot: u8,
        outcome: SlotOutcome,
    },
    /// Answers `FetchLatestLoop`.
    LoopFetched {
        request_id: u64,
        path: PathBuf,
        bpm: u32,
        meter: (u32, u32),
        bars: u32,
    },
}
impl AppEvent {
    /// The request this event answers, when it is terminal.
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
