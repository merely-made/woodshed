// SPDX-License-Identifier: MPL-2.0
//! A scripted app link for hosts' tests (feature `test-support`, never a
//! shipping feature). It answers every request on the next poll as a guitar
//! that parses everything would, and records what it was asked.
use crate::app_link::{AppEvent, AppLink, AppRequest, GuitarStatus};
use ringdown_model::{EffectCatalog, Phase};
use std::cell::RefCell;
use std::rc::Rc;

/// The newest loop the scripted guitar holds: the file's bytes and the
/// tempo, meter and bars its header carries.
#[derive(Clone, Debug)]
pub struct ScriptedLoop {
    pub bytes: Vec<u8>,
    pub bpm: u32,
    pub meter: (u32, u32),
    pub bars: u32,
}

/// Cloning shares the request log.
#[derive(Clone, Default)]
pub struct ScriptedAppLink {
    pub requests: Rc<RefCell<Vec<AppRequest>>>,
    pub newest_loop: Option<ScriptedLoop>,
    events: Rc<RefCell<Vec<AppEvent>>>,
}
impl ScriptedAppLink {
    /// A guitar holding `newest` as its newest loop.
    pub fn with_loop(newest: ScriptedLoop) -> Self {
        Self {
            newest_loop: Some(newest),
            ..Self::default()
        }
    }
    pub fn requests(&self) -> Vec<AppRequest> {
        self.requests.borrow().clone()
    }
}
impl AppLink for ScriptedAppLink {
    fn request(&mut self, request_id: u64, request: AppRequest) {
        self.requests.borrow_mut().push(request.clone());
        let phase = |phase, detail: &str| AppEvent::Phase {
            phase,
            detail: detail.into(),
        };
        let answers = match request {
            AppRequest::Connect => vec![
                phase(Phase::Ready, "scripted guitar"),
                AppEvent::Done { request_id },
            ],
            AppRequest::Release => vec![phase(Phase::Off, ""), AppEvent::Done { request_id }],
            AppRequest::ReadStatus => vec![AppEvent::Status {
                request_id,
                status: GuitarStatus {
                    identity: "scripted".into(),
                    firmware: "0".into(),
                    battery: None,
                    storage_gb: None,
                },
            }],
            AppRequest::RestoreProfile(_) => vec![AppEvent::Done { request_id }],
            AppRequest::FetchLatestLoop { to } => vec![match &self.newest_loop {
                Some(newest) => match std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&to)
                    .and_then(|mut file| std::io::Write::write_all(&mut file, &newest.bytes))
                {
                    Ok(()) => AppEvent::LoopFetched {
                        request_id,
                        path: to,
                        bpm: newest.bpm,
                        meter: newest.meter,
                        bars: newest.bars,
                    },
                    Err(error) => AppEvent::Refused {
                        request_id,
                        reason: error.to_string(),
                    },
                },
                None => AppEvent::Refused {
                    request_id,
                    reason: "no loop recordings".into(),
                },
            }],
            AppRequest::SwitchSlot(_)
            | AppRequest::ApplyEdit(_)
            | AppRequest::PushSlot { .. }
            | AppRequest::Metronome(_) => vec![AppEvent::Sent {
                request_id,
                parsed: true,
            }],
        };
        self.events.borrow_mut().extend(answers);
    }
    fn poll(&mut self) -> Vec<AppEvent> {
        std::mem::take(&mut *self.events.borrow_mut())
    }
    fn effect_catalog(&self) -> EffectCatalog {
        EffectCatalog::default()
    }
}
