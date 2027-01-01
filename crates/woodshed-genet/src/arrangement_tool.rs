//! The chooser grants one immutable component version one timing review.
//! Only bounded, relative intervals enter Wasmtime. The editor retains all
//! Set, draft, occurrence and history information on the UI thread.
use crate::{shared::Shared, sync::Ctx};
pub(crate) mod live;
use authoring_host::{
    Budget, Host, Rejection, Request, arrangement::exports::mere::authoring::arrangement as wit,
};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};
use woodshed_views::stage::{
    UiState,
    arrangement_editor::timing::{Interval, Offer, PlacementEdit, Proposal, Target},
};

struct Job {
    target: Target,
    receiver: mpsc::Receiver<Result<Proposal, String>>,
}

#[derive(Default)]
pub struct ToolHost {
    live: Option<live::Handoff>,
    job: Option<Job>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

fn choose() -> Option<PathBuf> {
    if std::env::var_os("WOODSHED_SCENARIO").is_some() {
        return std::env::var_os("WOODSHED_ARRANGEMENT_GUEST").map(PathBuf::from);
    }
    rfd::FileDialog::new()
        .set_title("Review a timing tool for the selected placement")
        .add_filter("Arrangement component", &["wasm"])
        .pick_file()
}

fn component(path: &Path) -> Result<Vec<u8>, String> {
    let max = Budget::pure().transfer_bytes;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if !metadata.is_file() || metadata.len() > max as u64 {
        return Err("Choose a regular component file within the transfer budget.".into());
    }
    let mut bytes = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > max {
        return Err("Component exceeds the transfer budget.".into());
    }
    Ok(bytes)
}

fn identity(bytes: &[u8]) -> String {
    format!("blake3:{}", blake3::hash(bytes).to_hex())
}

fn propose(bytes: &[u8], offer: Offer) -> Result<Proposal, String> {
    if identity(bytes) != offer.author {
        return Err("The admitted timing tool changed.".into());
    }
    let ticks = offer.target.ticks();
    let request = Request {
        request_id: offer.request_id,
        author: offer.author,
        owner: offer.owner,
        target: offer.target,
        expected: offer.expected,
        schema: offer.schema,
        operations: offer
            .operations
            .into_iter()
            .map(|span| wit::Interval {
                start_tick: span.start,
                end_tick: span.end,
            })
            .collect(),
    };
    let reply = Host::new()
        .and_then(|host| host.propose_arrangement(bytes, Budget::pure(), request, ticks))
        .map_err(|e| format!("Timing component refused: {e}"))?;
    Ok(Request {
        request_id: reply.request_id,
        author: reply.author,
        owner: reply.owner,
        target: reply.target,
        expected: reply.expected,
        schema: reply.schema,
        operations: reply
            .operations
            .into_iter()
            .map(|op| PlacementEdit {
                slot: op.target,
                interval: Interval {
                    start: op.timing.start_tick,
                    end: op.timing.end_tick,
                },
            })
            .collect(),
    })
}

impl ToolHost {
    pub fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.wake = Some(wake);
    }

    fn start(&mut self, ui: &mut UiState, path: &Path) -> Result<(), String> {
        if self.job.is_some() {
            return Err("Wait for the previous timing tool to finish.".into());
        }
        let bytes = component(path)?;
        let offer = ui.offer_selected_timing(identity(&bytes))?;
        let target = offer.target.clone();
        let wake = self.wake.clone();
        let (tx, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("woodshed-timing".into())
            .spawn(move || {
                let response = propose(&bytes, offer);
                let _ = tx.send(response);
                if let Some(wake) = wake {
                    wake();
                }
            })
            .map_err(|e| e.to_string())?;
        self.job = Some(Job { target, receiver });
        Ok(())
    }

    fn poll(&mut self, ui: &mut UiState) {
        let Some(job) = &self.job else { return };
        let result = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("Timing tool stopped.".into()),
        };
        let current = ui.arrangement_editor.timing.awaiting(&job.target);
        self.job = None;
        if !current {
            return;
        }
        let checked = result.and_then(|reply| {
            ui.review_timing(reply).map_err(|e| match e {
                Rejection::Stale => "Timing changed. Run the tool again.".into(),
                Rejection::Refused(reason) => reason,
            })
        });
        if let Err(reason) = checked {
            ui.arrangement_editor.timing.revoke();
            ui.arrangement_editor.notice = Some(reason);
        }
    }
}

pub fn poll(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    live::poll(shared, ctx);
    if shared.arrangement_tool.job.is_some() {
        ctx.runner.update(|ui| shared.arrangement_tool.poll(ui));
    }
}

pub fn after_dispatch(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    poll(shared, ctx);
    if !ctx
        .runner
        .state()
        .arrangement_editor
        .timing
        .chooser_requested()
    {
        return;
    }
    let path = choose();
    ctx.runner.update(|ui| {
        ui.arrangement_editor.timing.revoke();
        ui.arrangement_editor.notice = None;
        if let Some(path) = path {
            if let Err(reason) = shared.arrangement_tool.start(ui, &path) {
                ui.arrangement_editor.timing.revoke();
                ui.arrangement_editor.notice = Some(reason);
            }
        }
    });
}

#[cfg(test)]
mod tests;
