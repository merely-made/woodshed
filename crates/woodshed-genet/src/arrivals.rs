use std::sync::Arc;
use std::time::Duration;

use domain_store::{OtherDevices, Side, Watch};

use cambium::{clickable, el, text as text_node};
use woodshed_core::audio::AudioBackend;
use woodshed_views::persona::{PracticeDifference, PracticeSide};
use woodshed_views::stage::{UiChild, UiState};

use crate::capture_persistence::{Preservation, preserve_request, session_current};
use crate::shared::Shared;
use crate::sync::Ctx;

const INTERVAL: Duration = Duration::from_secs(3);

type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
pub struct Arrivals {
    wake: Option<Wake>,
    others: Option<Arc<dyn OtherDevices>>,
    watch: Option<Watch>,
}

impl Arrivals {
    pub fn set_wake(&mut self, wake: Wake) {
        self.wake = Some(wake);
    }

    pub fn follow(&mut self, others: Option<Arc<dyn OtherDevices>>) {
        self.watch = None;
        self.others = others;
        if let (Some(others), Some(wake)) = (&self.others, &self.wake) {
            self.watch = Watch::start(others.clone(), wake.clone(), INTERVAL)
                .inspect_err(|error| {
                    eprintln!("[woodshed] changes from other devices wait for a restart: {error}");
                })
                .ok();
        }
    }

    fn arrived(&self) -> bool {
        let watch = self.watch.as_ref();
        watch.is_some_and(Watch::arrived)
    }

    fn taken(&self) {
        if let Some(watch) = &self.watch {
            watch.taken();
        }
    }
}

fn idle(shared: &Shared, ui: &UiState) -> bool {
    let typing = [
        &ui.personal_relation_note,
        &ui.relationship_label,
        &ui.retained_set_name,
    ];
    let capturing = shared.backend.as_ref();
    session_current(shared, ui)
        && !capturing.is_some_and(AudioBackend::loop_capture_busy)
        && !(ui.rehearsal_running || ui.rehearsal_pending || ui.song_playing || ui.song_recording)
        && !(ui.set_graph_drag_active || ui.arrangement_drafts_dirty())
        && !(ui.practice_close_pending || ui.practice_discard_close)
        && ui.persona.is_none()
        && ui.hocket_exit.is_none()
        && ui.pending_persona_switch.is_none()
        && ui.card_rename_for.is_none()
        && typing.iter().all(|field| field.text().is_empty())
}

pub fn settle(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    let Some(others) = shared.arrivals.others.clone() else {
        return;
    };
    let chosen = ctx.runner.state().practice_difference.chosen;
    if (chosen.is_some() || shared.arrivals.arrived()) && idle(shared, ctx.runner.state()) {
        let mut told = Ok(true);
        ctx.runner
            .update(|ui| told = take(shared, ui, others.as_ref(), chosen));
        if told != Ok(false) {
            shared.arrivals.taken();
            let problem = told.err();
            ctx.runner.update(|ui| {
                ui.practice_difference.chosen = None;
                ui.practice_difference.problem = problem.clone();
            });
        }
    }
    let reason = others.difference();
    if ctx.runner.state().practice_difference.reason != reason {
        ctx.runner
            .update(|ui| ui.practice_difference.reason = reason.clone());
    }
}

fn take(
    shared: &mut Shared,
    ui: &mut UiState,
    others: &dyn OtherDevices,
    chosen: Option<PracticeSide>,
) -> Result<bool, String> {
    match preserve_request(shared, ui) {
        Preservation::Ready => {},
        Preservation::Preparing => return Ok(false),
        Preservation::Blocked(reason) => return Err(reason),
    }
    let storage = shared.storage.as_ref().ok_or("no practice is open")?;
    let mut incoming = None;
    let mut reload = || {
        incoming = Some(crate::session::admit(storage)?);
        Ok(())
    };
    match chosen {
        Some(PracticeSide::This) => others.choose(Side::This, &mut reload)?,
        Some(PracticeSide::Other) => others.choose(Side::Other, &mut reload)?,
        None => others.admit(&mut reload)?,
    }
    if let Some(incoming) = incoming {
        shared.wav_export.revoke_session();
        replace(ui, incoming);
        crate::session::refresh_save_status(storage, ui);
        crate::session::ensure_personal_relation_source(storage, ui);
    }
    Ok(true)
}

fn replace(ui: &mut UiState, mut incoming: UiState) {
    // Other-device practice updates do not replace this persona's open recording.
    if ui.hocket.is_some() {
        incoming.hocket = ui.hocket.take();
    }
    let seal = ui.seal.take();
    let (width, height) = (ui.viewport_width, ui.viewport_h);
    let (stage_page, tool_page) = (ui.stage_page, ui.tool_page);
    let difference = std::mem::take(&mut ui.practice_difference);
    crate::persona::install_persona_state(ui, incoming);
    let _ = ui.set_viewport_width(width) | ui.set_viewport_height(height);
    (ui.stage_page, ui.tool_page) = (stage_page, tool_page);
    (ui.seal, ui.practice_difference) = (seal, difference);
}

pub fn notice(ui: &UiState) -> Option<UiChild> {
    let PracticeDifference {
        reason,
        chosen,
        problem,
    } = &ui.practice_difference;
    if reason.is_none() && problem.is_none() {
        return None;
    }
    let choice = |label: &str, class: &str, side| {
        clickable(
            el("button", text_node(label.to_owned())).attr("class", format!("t-btn {class}")),
            move |ui: &mut UiState, _| ui.practice_difference.chosen = Some(side),
        )
    };
    let choices = reason.as_ref().map(|reason| {
        (
            el("p", text_node(format!("Practice: {reason}."))),
            choice(
                "Keep this device's version",
                "practice-keep-this",
                PracticeSide::This,
            ),
            choice(
                "Use the other version",
                "practice-use-other",
                PracticeSide::Other,
            ),
        )
    });
    let waiting = chosen.is_some().then(|| {
        el(
            "p",
            text_node("This happens once you stop playing or editing."),
        )
    });
    let problem = problem.as_ref().map(|problem| {
        el(
            "p",
            text_node(format!(
                "Changes from another device are not shown: {problem}"
            )),
        )
    });
    Some(Box::new(
        el(
            "section",
            (
                el("h3", text_node("Another device changed this practice")),
                choices,
                waiting,
                problem,
            ),
        )
        .attr("class", "practice-save-notice practice-difference")
        .attr("role", "status"),
    ))
}

#[cfg(test)]
#[path = "arrivals_tests.rs"]
mod tests;
