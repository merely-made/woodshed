//! The app-link seam (GUI plan R6). Declared here so the session and hosts
//! have their shape; the implementation lives in the private
//! `ports/ringdown/crates/ringdown-app-link` and is absent from default
//! builds (G1). R6 extends the request and event lists.
use ringdown_model::{EffectCatalog, Phase, ToneSpec};
use std::path::PathBuf;

pub trait AppLink {
    fn request(&mut self, request: AppRequest);
    fn poll(&mut self) -> Vec<AppEvent>;
    fn effect_catalog(&self) -> EffectCatalog;
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppRequest {
    Connect,
    Release,
    ReadStatus,
    /// 0..=8.
    SwitchSlot(u8),
    PushSlot {
        slot: u8,
        tone: ToneSpec,
    },
    RestoreProfile(Vec<Option<ToneSpec>>),
    FetchLatestLoop {
        to: PathBuf,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppEvent {
    Phase {
        phase: Phase,
        detail: String,
    },
    Status {
        identity: String,
        firmware: String,
        battery: Option<u8>,
    },
    Sent {
        request_id: u64,
        parsed: bool,
    },
    Refused {
        request_id: u64,
        reason: String,
    },
    /// Outcome unknown; never retried.
    Timeout {
        request_id: u64,
    },
}
