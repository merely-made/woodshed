//! A separate project recorder. The Set Looper keeps its own takes and clock.
use super::{AppSection, UiChild, UiState, WorkspaceEvent, WorkspacePanel};
use cambium::{button, el, text};
use hocket_app::{HocketApp, RecorderMount, Services};
use hocket_model::{Edit, TimeSignature};
use workbench::TileEvent;

pub const MOUNT: RecorderMount = RecorderMount::new(0x574f_484b);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Exit {
    Window,
    Persona,
}

impl UiState {
    pub(super) fn open_hocket(&mut self) {
        self.section = AppSection::Stage;
        if !cfg!(target_arch = "wasm32") {
            self.hocket.get_or_insert_with(|| {
                let mut app = HocketApp::new(
                    MOUNT,
                    Services {
                        library: true,
                        mix_export: true,
                        packs: true,
                        ..Services::files()
                    },
                );
                // The practice metronome may already be sounding.
                app.recorder.click = false;
                Box::new(app)
            });
        }
    }

    pub fn hocket_visible(&self) -> bool {
        self.section == AppSection::Stage
            && self.workspace.active_panel() == Some(WorkspacePanel::Hocket)
            && self.hocket.is_some()
    }

    fn copy_clock(&mut self) {
        let Some(app) = self.hocket.as_mut().filter(|app| can_copy(app)) else {
            return;
        };
        let recorder = &mut app.recorder;
        let time = self.now_ms.unwrap_or_default();
        let session = &mut recorder.session;
        let bpm = self.transport.bpm;
        let meter = TimeSignature::new(self.looper.beats, 4);
        if bpm != session.bpm {
            recorder.history.commit(
                Edit::SetBpm {
                    from: session.bpm,
                    to: bpm,
                },
                session,
                time,
            );
        }
        if meter != session.time_signature {
            recorder.history.commit(
                Edit::SetTimeSignature {
                    from: session.time_signature,
                    to: meter,
                },
                session,
                time,
            );
        }
        recorder.resync_tempo();
    }

    pub fn close_hocket(&mut self) {
        self.apply_workspace_event(WorkspaceEvent::Tile(TileEvent::Closed(
            WorkspacePanel::Hocket.tile_id(),
        )));
    }
}

fn can_copy(app: &HocketApp) -> bool {
    !app.is_project_io_active()
        && !app.preservation_pending()
        && !app.capture_busy()
        && app.recorder.session.phrases.is_empty()
        && app
            .recorder
            .session
            .tracks
            .iter()
            .all(|track| track.layers.is_empty())
}

pub(super) fn screen(ui: &UiState) -> UiChild {
    let Some(app) = ui.hocket.as_deref() else {
        return Box::new(el("p", text("Open Hocket in Woodshed for desktop.")));
    };
    let keep = ui.app_settings.audio_midi.hocket_keep_playing;
    let copy = can_copy(app).then(|| {
        button(
            format!(
                "Copy Woodshed clock · {} BPM · {}/4",
                ui.transport.bpm, ui.looper.beats
            ),
            |ui: &mut UiState, _| ui.copy_clock(),
        )
        .attr("data-action", "hocket-copy-clock")
    });
    let controls = el(
        "div",
        (
            copy,
            button("Keep playing when hidden", |ui: &mut UiState, _| {
                let keep = &mut ui.app_settings.audio_midi.hocket_keep_playing;
                *keep = !*keep;
            })
            .attr("aria-pressed", keep.to_string())
            .attr("data-action", "hocket-keep-playing"),
            button("Close Hocket", |ui: &mut UiState, _| ui.close_hocket())
                .attr("data-action", "hocket-close-panel"),
        ),
    )
    .attr("class", "woodshed-hocket-controls");
    let surface = hocket_app::surface(app, |ui: &mut UiState| {
        ui.hocket.as_deref_mut().expect("mounted Hocket")
    });
    Box::new(el("div", (controls, surface)).attr("class", "woodshed-hocket"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lazy_recorder_keeps_its_own_clock_and_project_across_panel_changes() {
        let mut ui = UiState::new();
        assert!(ui.hocket.is_none());
        ui.activate_workspace_panel(WorkspacePanel::Hocket);
        let app = ui.hocket.as_mut().unwrap();
        assert_ne!(app.mount(), super::super::RECORDER_MOUNT);
        let services = app.services();
        assert!(services.library && services.files && services.packs && services.mix_export);
        assert!(!services.stems && !services.handoff && !app.recorder.click);
        let open = app.drain_requests().next().unwrap();
        app.apply(
            open.ticket
                .reply(hocket_app::Update::Failed("offline".into())),
        );
        let id = app.recorder.session.id;
        ui.transport.bpm = 93.5;
        ui.looper.beats = 7;
        ui.copy_clock();
        ui.transport.bpm = 101.;
        ui.select_app_section(AppSection::Looper);
        assert!(!ui.hocket_visible());
        ui.activate_workspace_panel(WorkspacePanel::Hocket);
        ui.close_hocket();
        assert!(!ui.hocket_visible());
        ui.activate_workspace_panel(WorkspacePanel::Hocket);
        let app = ui.hocket.as_ref().unwrap();
        assert!(app.is_dirty());
        assert_eq!(app.recorder.session.id, id);
        assert_eq!(app.recorder.session.bpm, 93.5);
        assert_eq!(
            app.recorder.session.time_signature,
            TimeSignature::new(7, 4)
        );
        assert_eq!(ui.transport.bpm, 101.);
        let recorder = &mut ui.hocket.as_mut().unwrap().recorder;
        recorder
            .append_imported_audio(recorder.session.tracks[0].id, &[0.25; 64], 48_000, 2)
            .unwrap();
        ui.copy_clock();
        assert_eq!(ui.hocket.as_ref().unwrap().recorder.session.bpm, 93.5);
        assert!(!ui.app_settings.audio_midi.hocket_keep_playing);
        ui.app_settings.audio_midi.hocket_keep_playing = true;
        let checkpoint = ui.app_settings.clone().into_local_checkpoint().unwrap();
        let mut old: serde_json::Value = serde_json::from_str(&checkpoint).unwrap();
        assert_eq!(old["device"]["audio_midi"]["hocket_keep_playing"], true);
        old["device"]["audio_midi"] = serde_json::json!({});
        let decode = woodshed_core::storage::partition::decode_settings;
        assert!(
            !decode(&old.to_string())
                .unwrap()
                .audio_midi
                .hocket_keep_playing
        );
        let settings = decode(&checkpoint).unwrap();
        let mut reopened = UiState::new();
        assert!(
            reopened
                .apply_persisted(&ui.to_persisted(), settings)
                .is_none()
        );
        assert!(reopened.hocket_visible());
        assert!(reopened.app_settings.audio_midi.hocket_keep_playing);
        assert_ne!(reopened.hocket.unwrap().recorder.session.id, id);
    }
}
