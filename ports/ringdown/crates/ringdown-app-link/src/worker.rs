//! The worker: one request at a time against the held connection, each
//! answered by exactly one terminal event. Nothing is retried. `ReadConfig`
//! is not reachable: no request names it, and the driver refuses it anyway.
use crate::convert;
use ringdown::link::Link;
use ringdown::rpc::RpcError;
use ringdown_client::{Guitar, MAX_FILE_CHUNK, TransportError};
use ringdown_model::Phase;
use ringdown_session::{AppEvent, AppRequest, MetronomeRequest, SlotOutcome, ToneEdit};
use std::fmt::Display;
use std::path::Path;

/// A held connection to the guitar.
#[allow(
    async_fn_in_trait,
    reason = "the worker runs on one thread; Send is not needed"
)]
pub trait Device {
    type Link: Link<Error: Display>;
    /// The driver, while the connection is held.
    fn guitar(&mut self) -> Option<&mut Guitar<Self::Link>>;
    /// Hand the guitar back.
    async fn release(self) -> Result<(), String>;
}

/// How a connection is found and opened.
#[allow(
    async_fn_in_trait,
    reason = "the worker runs on one thread; Send is not needed"
)]
pub trait Opener {
    type Device: Device;
    async fn open(&mut self) -> Result<Self::Device, String>;
}

/// Any driver over an open link is a device: the scripted link under test,
/// another platform's transport in time.
impl<L: Link<Error: Display>> Device for Guitar<L> {
    type Link = L;
    fn guitar(&mut self) -> Option<&mut Guitar<L>> {
        Some(self)
    }
    async fn release(self) -> Result<(), String> {
        self.disconnect().await.map_err(|error| error.to_string())
    }
}

/// What a failed request means for its outcome.
enum Failure {
    /// Refused before the wire, or answered with an error: nothing applied.
    Refused(String),
    /// No answer, or an answer that could not be read: outcome unknown.
    Unknown(String),
    /// The link broke: outcome unknown, and the connection is gone.
    Lost(String),
}
fn failure(error: &TransportError) -> Failure {
    match error {
        TransportError::Timeout { .. } | TransportError::Rpc(RpcError::Decode(_)) => {
            Failure::Unknown(error.to_string())
        },
        TransportError::Link(_) => Failure::Lost(error.to_string()),
        _ => Failure::Refused(error.to_string()),
    }
}

pub struct Worker<O: Opener> {
    opener: O,
    held: Option<O::Device>,
}

impl<O: Opener> Worker<O> {
    pub fn new(opener: O) -> Self {
        Self { opener, held: None }
    }

    /// Release a held connection; the session is gone.
    pub async fn shutdown(&mut self) {
        if let Some(device) = self.held.take() {
            let _ = device.release().await;
        }
    }

    pub async fn handle(&mut self, id: u64, request: AppRequest, emit: &mut impl FnMut(AppEvent)) {
        match request {
            AppRequest::Connect => self.connect(id, emit).await,
            AppRequest::Release => {
                if let Some(device) = self.held.take() {
                    let detail = match device.release().await {
                        Ok(()) => "Released".to_string(),
                        Err(error) => format!("Released with an error: {error}"),
                    };
                    emit(AppEvent::Phase {
                        phase: Phase::Off,
                        detail,
                    });
                }
                emit(AppEvent::Done { request_id: id });
            },
            request => {
                let Some(guitar) = self.held.as_mut().and_then(Device::guitar) else {
                    return emit(AppEvent::Refused {
                        request_id: id,
                        reason: "App link not connected; nothing sent".into(),
                    });
                };
                if let AppRequest::RestoreProfile(slots) = request {
                    if restore(guitar, id, slots, emit).await {
                        self.lose(emit).await;
                    }
                    return emit(AppEvent::Done { request_id: id });
                }
                match run(guitar, id, request).await {
                    Ok(event) => emit(event),
                    Err(error) => match failure(&error) {
                        Failure::Refused(reason) => emit(AppEvent::Refused {
                            request_id: id,
                            reason,
                        }),
                        Failure::Unknown(detail) => emit(AppEvent::Timeout {
                            request_id: id,
                            detail,
                        }),
                        Failure::Lost(detail) => {
                            emit(AppEvent::Timeout {
                                request_id: id,
                                detail,
                            });
                            self.lose(emit).await;
                        },
                    },
                }
            },
        }
    }

    async fn connect(&mut self, id: u64, emit: &mut impl FnMut(AppEvent)) {
        if self.held.is_some() {
            return emit(AppEvent::Done { request_id: id });
        }
        emit(AppEvent::Phase {
            phase: Phase::Connecting,
            detail: "Looking for the guitar".into(),
        });
        match self.opener.open().await {
            Ok(device) => {
                self.held = Some(device);
                emit(AppEvent::Phase {
                    phase: Phase::Ready,
                    detail: "Connected".into(),
                });
                emit(AppEvent::Done { request_id: id });
            },
            Err(reason) => {
                emit(AppEvent::Phase {
                    phase: Phase::Off,
                    detail: reason.clone(),
                });
                emit(AppEvent::Refused {
                    request_id: id,
                    reason,
                });
            },
        }
    }

    /// The link broke under a request: drop the connection and say so.
    async fn lose(&mut self, emit: &mut impl FnMut(AppEvent)) {
        if let Some(device) = self.held.take() {
            let _ = device.release().await;
        }
        emit(AppEvent::Phase {
            phase: Phase::Lost,
            detail: "The app link dropped".into(),
        });
    }
}

fn refused(request_id: u64, reason: String) -> Result<AppEvent, TransportError> {
    Ok(AppEvent::Refused { request_id, reason })
}

/// One request that ends in one answer. Errors are classified by the caller.
async fn run<L: Link<Error: Display>>(
    guitar: &mut Guitar<L>,
    id: u64,
    request: AppRequest,
) -> Result<AppEvent, TransportError> {
    let sent = |sent: ringdown_client::Sent| AppEvent::Sent {
        request_id: id,
        parsed: sent.parsed(),
    };
    match request {
        AppRequest::ReadStatus => Ok(AppEvent::Status {
            request_id: id,
            status: convert::status(&guitar.status().await?),
        }),
        AppRequest::SwitchSlot(slot) => Ok(sent(guitar.switch_bank(i64::from(slot)).await?)),
        AppRequest::ApplyEdit(ToneEdit::Effect {
            slot,
            index,
            effect,
        }) => match convert::effect(&effect) {
            Ok(effect) => Ok(sent(
                guitar
                    .update_effect(i64::from(slot), index as i64, &effect)
                    .await?,
            )),
            Err(reason) => refused(id, reason),
        },
        AppRequest::ApplyEdit(ToneEdit::Gain { slot, gain_db }) => {
            Ok(sent(guitar.set_gain_bank(i64::from(slot), gain_db).await?))
        },
        AppRequest::ApplyEdit(ToneEdit::SustainKilled { slot, killed }) => Ok(sent(
            guitar
                .sustain_killer(i64::from(slot), Some(killed), None)
                .await?,
        )),
        AppRequest::PushSlot { slot, tone } => match convert::bank(&tone) {
            Ok(bank) => {
                let parsed = push(guitar, slot, &bank).await?;
                Ok(AppEvent::Sent {
                    request_id: id,
                    parsed,
                })
            },
            Err(reason) => refused(id, reason),
        },
        AppRequest::Metronome(request) => Ok(sent(match request {
            MetronomeRequest::Start => guitar.start_metronome(None, None, None, None).await?,
            MetronomeRequest::Stop => guitar.stop_metronome().await?,
            // The beat unit is never written: the firmware drops most
            // denominators while answering `true`.
            MetronomeRequest::Set { bpm, beats_per_bar } => {
                guitar
                    .update_metronome(bpm.map(i64::from), beats_per_bar.map(i64::from), None, None)
                    .await?
            },
        })),
        AppRequest::FetchLatestLoop { to } => fetch_loop(guitar, id, &to).await,
        AppRequest::Connect | AppRequest::Release | AppRequest::RestoreProfile(_) => {
            refused(id, "Handled by the worker".into())
        },
    }
}

/// Empty the slot's chain, then write the bank: the chain, the name, gain and
/// sustain, in the order the firmware needs. True when every write parsed.
async fn push<L: Link<Error: Display>>(
    guitar: &mut Guitar<L>,
    slot: u8,
    bank: &ringdown::effects::BankSpec,
) -> Result<bool, TransportError> {
    guitar.drain_chain(i64::from(slot)).await?;
    let sent = guitar.push_bank(i64::from(slot), bank).await?;
    Ok(sent.iter().all(ringdown_client::Sent::parsed))
}

/// Push each known slot in order. True when the link broke.
async fn restore<L: Link<Error: Display>>(
    guitar: &mut Guitar<L>,
    id: u64,
    slots: Vec<Option<ringdown_model::ToneSpec>>,
    emit: &mut impl FnMut(AppEvent),
) -> bool {
    let mut stopped = false;
    let mut lost = false;
    for (slot, tone) in (0u8..).zip(slots) {
        let outcome = match tone {
            _ if stopped => SlotOutcome::NotSent,
            None => SlotOutcome::Skipped,
            Some(tone) => match convert::bank(&tone) {
                Err(reason) => SlotOutcome::Refused(reason),
                Ok(bank) => match push(guitar, slot, &bank).await {
                    Ok(parsed) => SlotOutcome::Sent { parsed },
                    Err(error) => match failure(&error) {
                        Failure::Refused(reason) => SlotOutcome::Refused(reason),
                        Failure::Unknown(detail) => {
                            stopped = true;
                            SlotOutcome::Unknown(detail)
                        },
                        Failure::Lost(detail) => {
                            stopped = true;
                            lost = true;
                            SlotOutcome::Unknown(detail)
                        },
                    },
                },
            },
        };
        emit(AppEvent::Slot {
            request_id: id,
            slot,
            outcome,
        });
    }
    lost
}

/// The newest recording, checked against the guitar's checksum, into a new
/// file at `to`, with the tempo, meter and bars from its header.
async fn fetch_loop<L: Link<Error: Display>>(
    guitar: &mut Guitar<L>,
    id: u64,
    to: &Path,
) -> Result<AppEvent, TransportError> {
    let Some(name) = guitar.latest_recording_name().await? else {
        return refused(id, "The guitar has no loop recording".into());
    };
    let bytes = guitar.read_file(&name, MAX_FILE_CHUNK, |_, _| {}).await?;
    let meta = match ringdown::loopfile::parse(&bytes) {
        Ok(header) => header.meta,
        Err(error) => return refused(id, format!("{name} is not a loop file: {error:?}")),
    };
    let Some(meta) = meta else {
        return refused(id, format!("{name} carries no tempo or meter"));
    };
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)
        .and_then(|mut file| {
            use std::io::Write as _;
            file.write_all(&bytes).and_then(|()| file.sync_all())
        });
    if let Err(error) = written {
        return refused(id, format!("{}: {error}", to.display()));
    }
    Ok(AppEvent::LoopFetched {
        request_id: id,
        path: to.to_path_buf(),
        bpm: meta.tempo_bpm,
        meter: (meta.beats_per_bar, meta.beat_unit),
        bars: meta.bars,
    })
}
