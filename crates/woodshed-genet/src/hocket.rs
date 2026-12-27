//! The panel borrows Woodshed's output. File and library work stays off the UI thread.
use crate::{shared::Shared, sync::Ctx};
use armillary::Wake;
use hocket_app::{HocketApp, Request, Update};
use hocket_engine::EngineAudio;
use hocket_host::{
    connections::Connections,
    dialogs::{self, Dialog},
    project_io::{ProjectReply, ProjectRequest, spawn_project_worker},
    shared::worker::{JoinedWorker, OpenLibrary},
};
use std::sync::{Arc, mpsc::Receiver};
use std::time::Instant;
use woodshed_views::stage::{UiState, hocket::Exit};

struct Projects {
    worker: JoinedWorker<ProjectRequest>,
    replies: Receiver<ProjectReply>,
    sources: Connections,
}

impl Projects {
    fn new(wake: Wake, open: OpenLibrary) -> Self {
        let (worker, replies) = spawn_project_worker(wake, open);
        Self {
            worker: JoinedWorker::new(worker),
            replies,
            sources: Default::default(),
        }
    }

    fn poll(
        &mut self,
        app: &mut HocketApp,
        mut choose: impl FnMut(Dialog) -> Option<std::path::PathBuf>,
    ) {
        while let Ok(ProjectReply { ticket, update }) = self.replies.try_recv() {
            if app.awaiting(ticket) {
                app.apply(ticket.reply(self.sources.update(update)));
            }
        }
        self.sources.poll(app);
        for Request { ticket, command } in app.drain_requests() {
            let reply = match self.sources.job(command, app.project_label(), &mut choose) {
                Ok(Some(command)) => {
                    if self.worker.command(ProjectRequest { ticket, command }) {
                        continue;
                    }
                    Update::Failed("Hocket project worker stopped".into())
                },
                Ok(None) => Update::Cancelled,
                Err(reason) => Update::Failed(reason),
            };
            app.apply(ticket.reply(reply));
        }
    }
}

#[derive(Default)]
pub struct Host {
    pub wake: Option<Wake>,
    audio: Option<EngineAudio>,
    projects: Option<Projects>,
    last_tick: Option<Instant>,
    was_visible: bool,
}

impl Host {
    pub fn retire(&mut self) {
        self.audio = None;
        self.projects = None;
        self.last_tick = None;
        self.was_visible = false;
    }

    pub fn observe(&mut self, health: &woodshed_audio::output_runtime::Health) {
        if let Some(audio) = &mut self.audio {
            audio.tick(health);
        }
    }
}

pub fn live(ui: &UiState) -> bool {
    ui.hocket.as_ref().is_some_and(|app| {
        ui.hocket_visible() || ui.app_settings.audio_midi.hocket_keep_playing || app.capture_busy()
    })
}

pub fn pump(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    if ctx.runner.state().hocket.is_some() {
        ctx.runner.update(|ui| service(shared, ui));
    }
}

pub fn service(shared: &mut Shared, ui: &mut UiState) {
    let visible = ui.hocket_visible();
    let Some(app) = ui.hocket.as_deref_mut() else {
        return;
    };
    let host = &mut shared.hocket;
    let projects = host.projects.get_or_insert_with(|| {
        let binding = shared.store_binding.clone();
        let wake = host.wake.clone().unwrap_or_else(|| Arc::new(|| {}));
        Projects::new(
            wake,
            Box::new(move |wake| {
                binding
                    .as_ref()
                    .ok_or("Choose a persona to use projects. File copies are available.")?
                    .project_library(wake)
            }),
        )
    });
    let keep = ui.app_settings.audio_midi.hocket_keep_playing;
    let was_visible = std::mem::replace(&mut host.was_visible, visible);
    let hiding = was_visible && !visible;
    let now = Instant::now();
    let delta = host
        .last_tick
        .replace(now)
        .map_or(0., |last| (now - last).as_secs_f32());
    let time = crate::drive::wall_time_ms().unwrap_or_default();
    if let Some(backend) = shared.backend.as_mut().filter(|_| visible || keep) {
        if visible && !was_visible {
            // Reopening is an explicit opportunity to retry a lost device.
            let _ = backend.retry_output();
        }
        if host.audio.is_none() && backend.audio_host().is_some() {
            host.audio = backend.mount_hocket(&mut app.recorder).ok();
        }
    }
    if let Some(audio) = &mut host.audio {
        app.tick(audio, time, delta);
        if hiding {
            app.recorder.finish_on_hide(audio);
        }
        if let Some(backend) = &mut shared.backend {
            backend.service_hocket_input(&mut app.recorder, audio);
        }
        if !visible && !keep && !app.capture_busy() {
            host.audio = None;
            app.recorder.audio_restarted();
        }
    } else if visible {
        let mut silent = EngineAudio::from_owned(Err("Audio output unavailable".into()));
        app.tick(&mut silent, time, delta);
    }
    projects.poll(app, dialogs::choose);
}

/// Keep host intent separate from opening another project within Hocket.
pub fn admit(ui: &mut UiState, exit: Exit) -> bool {
    let Some(app) = ui.hocket.as_mut() else {
        return true;
    };
    if ui.hocket_exit.is_some() {
        if app.preservation_pending() {
            return false;
        }
        if !app.may_close() || ui.hocket_exit != Some(exit) {
            cancel(ui);
            return false;
        }
    }
    if app.request_close() {
        ui.hocket_exit = None;
        // Approval is for this attempt alone, including if opening the next store fails.
        app.cancel_preservation();
        true
    } else {
        ui.hocket_exit = Some(exit);
        false
    }
}

pub fn cancel(ui: &mut UiState) {
    if let Some(exit) = ui.hocket_exit.take() {
        if let Some(app) = ui.hocket.as_mut() {
            app.cancel_preservation();
        }
        match exit {
            Exit::Persona => ui.pending_persona_switch = None,
            Exit::Window => ui.practice_discard_close = false,
        }
    }
}

pub fn resolved(ui: &UiState, exit: Exit) -> bool {
    ui.hocket_exit == Some(exit)
        && ui
            .hocket
            .as_ref()
            .is_some_and(|app| !app.preservation_pending())
}

#[cfg(test)]
pub(crate) mod tests;
