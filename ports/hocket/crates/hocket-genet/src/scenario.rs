use crate::{AppState, Child, Logic};
use cambium_genet_winit_host::AppCtx;
type Ctx<'a> = AppCtx<'a, AppState, Logic, Child>;
pub type Run = mandrake::Lane<Product>;
pub struct Product {
    sheet: String,
    drum_output_observed: bool,
    output_wait: Option<std::time::Instant>,
    output_trace: Vec<serde_json::Value>,
}

pub fn load() -> Option<Run> {
    let config = mandrake::LaneConfig::from_env("HOCKET")?;
    Some(
        mandrake::Lane::from_config(
            config,
            Product {
                sheet: crate::theme::sheet(),
                drum_output_observed: false,
                output_wait: None,
                output_trace: Vec::new(),
            },
            cambium_genet_winit_host::read_file,
        )
        .expect("load Hocket scenario")
        .with_presentation_timeout(std::time::Duration::from_secs(
            std::env::var("HOCKET_PRESENTATION_TIMEOUT_SECS")
                .ok()
                .and_then(|value| value.parse::<u64>().ok())
                .unwrap_or(10)
                .clamp(10, 60),
        )),
    )
}

pub fn drive(lane: &mut Run, ctx: &mut Ctx<'_>) {
    lane.product_mut().sheet = ctx.runner.state().appearance.stylesheet();
    let state = ctx.runner.state();
    if state.app.recorder.accepted_voice_count() > 0
        && !state.app.recorder.click
        && state.app.recorder.meter_db(0).is_finite()
    {
        lane.product_mut().drum_output_observed = true;
    }
    if let Some(started) = lane.product_mut().output_wait {
        if lane.product_mut().output_trace.len() < 64 {
            lane.product_mut().output_trace.push(serde_json::json!({"elapsed_ms":started.elapsed().as_millis(), "engine":state.audio_probe(), "click":state.app.recorder.click, "controller_meter":state.app.recorder.meter_db(0).is_finite()}));
        }
    }
    lane.after_frame(ctx);
}

impl mandrake::Product for Product {
    type State = AppState;
    type Logic = Logic;
    type View = Child;
    const KIND: &'static str = "hocket";
    const SURFACE: &'static str = "hocket";
    const LOG_PREFIX: &'static str = "hocket-genet";
    fn sheet(&self) -> &str {
        &self.sheet
    }
    fn snapshot(&self, ctx: &Ctx<'_>, _: usize, _: f32) -> taproot::ProbeSnapshot {
        let state = ctx.runner.state();
        let appearance = &state.appearance;
        taproot::ProbeSnapshot::default()
            .with_field(
                "drum-output-observed",
                self.drum_output_observed.to_string(),
            )
            .with_field("click-enabled", state.app.recorder.click.to_string())
            .with_field(
                "playing-voices",
                state.app.recorder.accepted_voice_count().to_string(),
            )
            .with_field(
                "output-meter-active",
                state.app.recorder.meter_db(0).is_finite().to_string(),
            )
            .with_field(
                "pack-loaded",
                state.app.recorder.audio_pack.is_some().to_string(),
            )
            .with_field("pack-notice", state.app.pack_notice().to_owned())
            .with_field(
                "pack-revision",
                state
                    .app
                    .recorder
                    .audio_pack
                    .as_ref()
                    .map_or("none".into(), audio_packs::PackSelection::revision),
            )
            .with_field("status", state.app.project_status_label())
            .with_field("project-label", state.app.project_label())
            .with_field("project-dirty", state.app.is_dirty().to_string())
            .with_field("has-incoming", state.app.has_incoming().to_string())
            .with_field(
                "history-nodes",
                state.app.recorder.history.nodes.len().to_string(),
            )
            .with_field(
                "phrases",
                state.app.recorder.session.phrases.len().to_string(),
            )
            .with_field("media", {
                use hocket_project::media::MediaStore;
                state.app.recorder.store.len().to_string()
            })
            .with_field(
                "identity-ready",
                state.contact_token().is_some().to_string(),
            )
            .with_field(
                "appearance-device-free",
                crate::appearance::device_free_receipt().to_string(),
            )
            .with_field(
                "appearance-authoring",
                appearance.authoring_available.to_string(),
            )
            .with_field("appearance-theme", appearance.active_id())
            .with_field(
                "appearance-mode",
                appearance
                    .applied()
                    .and_then(|applied| applied.resolved.theme_mode.as_ref())
                    .map_or("default".into(), |mode| mode.as_key()),
            )
            .with_field("appearance-workshop", appearance.editor_open.to_string())
            .with_field(
                "appearance-name",
                appearance.workshop.draft_theme().name.clone(),
            )
            .with_field(
                "appearance-dirty",
                appearance.workshop.has_changes().to_string(),
            )
            .with_field(
                "tracks",
                state.app.recorder.session.tracks.len().to_string(),
            )
            .with_field("bpm", state.app.recorder.session.bpm.to_string())
            .with_field(
                "master-clock",
                state.app.recorder.session.master_clock_enabled.to_string(),
            )
            .with_field("recording", state.app.recorder.is_recording().to_string())
            .with_field(
                "input-available",
                state.app.recorder.input_available().to_string(),
            )
            .with_field(
                "armed-track",
                state
                    .app
                    .recorder
                    .armed_index()
                    .map_or("none".into(), |index| index.to_string()),
            )
            .with_field(
                "muted-tracks",
                state
                    .app
                    .recorder
                    .session
                    .tracks
                    .iter()
                    .filter(|track| track.muted)
                    .count()
                    .to_string(),
            )
            .with_field("solo-tracks", state.app.recorder.solo.len().to_string())
            .with_field("project-busy", state.app.is_project_io_active().to_string())
            .with_field(
                "history-head",
                format!("{:?}", state.app.recorder.history.head),
            )
    }
    fn act(&mut self, ctx: &mut Ctx<'_>, label: &str) -> bool {
        if label == "await-drum-output" {
            self.drum_output_observed = false;
            self.output_wait = Some(std::time::Instant::now());
            return true;
        }
        let Some(name) = label.strip_prefix("checkpoint-project ") else {
            return false;
        };
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return false;
        }
        let Some(directory) = std::env::var_os("HOCKET_CAPTURE_DIR") else {
            return false;
        };
        use hocket_project::media::MediaStore;
        let state = ctx.runner.state();
        let media: Vec<_> = state
            .app
            .recorder
            .session
            .phrases
            .values()
            .map(|phrase| {
                let buffer = state.app.recorder.store.get(&phrase.media);
                serde_json::json!({
                    "phrase": phrase.id, "reference": phrase.media,
                    "frames": buffer.map(|b| b.samples.len()),
                    "sample_rate": buffer.map(|b| b.sample_rate),
                    "fixture_bits_exact": buffer.is_some_and(|b| b.samples.iter().enumerate()
                        .all(|(i,s)| s.to_bits() == [0.25f32, -0.5, 0.75][i % 3].to_bits())),
                })
            })
            .collect();
        let report = serde_json::json!({
            "bundle": state.app.recorder.project_bundle(),
            "engine":state.audio_probe(), "output_trace":self.output_trace,
            "audio": {"drum_output_observed": self.drum_output_observed, "click_enabled": state.app.recorder.click, "playing_voices": state.app.recorder.accepted_voice_count()},
            "media": media, "missing_media": state.app.recorder.missing_media,
            "project_label": state.app.project_label(), "dirty": state.app.is_dirty(),
            "busy": state.app.is_project_io_active(), "identity": state.identity_status_label(),
            "contact_token": state.contact_token(), "recipient": state.app.recipient_fingerprint(),
            "has_incoming": state.app.has_incoming(), "incoming_summary": state.app.incoming_summary(),
            "status": state.app.project_status_label(),
        });
        let result = (|| -> Result<(), String> {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(std::path::PathBuf::from(directory).join(format!("{name}.json")))
                .map_err(|e| e.to_string())?;
            file.write_all(serde_json::to_string_pretty(&report).unwrap().as_bytes())
                .map_err(|e| e.to_string())
        })();
        if let Err(error) = &result {
            eprintln!("Hocket native checkpoint: {error}");
        }
        result.is_ok()
    }
    fn viewport(&self, ctx: &Ctx<'_>) -> Option<mandrake::Viewport> {
        if ctx.runner.state().appearance.editor_open {
            return None;
        }
        let node = taproot::matching_classes(
            &ctx.runner.dom().borrow(),
            &taproot::Selector::class("hocket-app"),
        )
        .into_iter()
        .next()?;
        let (x, y, width, height) = ctx.painted_rect(node)?;
        let scale = ctx.window?.scale_factor() as f32 * ctx.ui_zoom;
        Some(mandrake::Viewport::new([x, y, width, height], scale, 1.0))
    }
    fn busy(&self, ctx: &Ctx<'_>, capture_pending: bool) -> Option<bool> {
        Some(
            capture_pending
                || ctx.runner.state().app.is_project_io_active()
                // A native choice still has to resolve before the next assertion.
                || ctx.runner.state().app.preservation_pending()
                || self.output_wait.is_some_and(|started| {
                    !self.drum_output_observed && started.elapsed().as_secs() < 15
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cambium_genet_winit_host::{CaptureFn, CloseRequest, Frame};
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
    };

    fn mounted(
        dir: &tempfile::TempDir,
        body: &str,
        backend: impl mandrake::CaptureBackend + 'static,
    ) -> (
        cambium_genet_winit_host::Harness<AppState, Logic, Child>,
        Rc<RefCell<crate::Runtime>>,
        Rc<Cell<i32>>,
    ) {
        let exit = Rc::new(Cell::new(0));
        let lane = mandrake::Lane::new(
            Product {
                sheet: crate::theme::sheet(),
                drum_output_observed: false,
                output_wait: None,
                output_trace: Vec::new(),
            },
            Some(taproot::Scenario::parse(body).unwrap()),
            Some(dir.path().join("receipt.json")),
            None,
            exit.clone(),
        )
        .with_capture_backend(backend);
        let runtime = Rc::new(RefCell::new(crate::Runtime::new(Some(lane))));
        let host = crate::appearance_tests::mounted_with_runtime(dir, runtime.clone());
        (host, runtime, exit)
    }

    struct ReadbackFailure;
    impl mandrake::CaptureBackend for ReadbackFailure {
        fn arm(&mut self, _: &mut Option<CaptureFn>) -> mandrake::Readback {
            Box::new(|| Some(Err("fixture GPU map refused".into())))
        }
        fn writes_files(&self) -> bool {
            false
        }
    }

    struct DelayedPixels;
    impl mandrake::CaptureBackend for DelayedPixels {
        fn arm(&mut self, _: &mut Option<CaptureFn>) -> mandrake::Readback {
            let mut polls = 0;
            Box::new(move || {
                polls += 1;
                (polls == 3).then(|| {
                    Ok(Frame {
                        width: 2,
                        height: 1,
                        rgba: vec![1, 2, 3, 255, 4, 5, 6, 255],
                    })
                })
            })
        }
        fn writes_files(&self) -> bool {
            false
        }
    }

    #[test]
    fn readback_failure_is_a_failed_receipt_without_a_completed_capture() {
        let dir = tempfile::tempdir().unwrap();
        let (mut host, runtime, exit) = mounted(&dir, "capture refused\n", ReadbackFailure);
        for _ in 0..6 {
            host.after_frame();
        }
        let runtime = runtime.borrow();
        let lane = runtime.scenario.as_ref().unwrap();
        assert!(lane.finished());
        assert!(lane.captures().is_empty());
        assert_eq!(exit.get(), 1);
        let receipt: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("receipt.json")).unwrap())
                .unwrap();
        assert_eq!(receipt["ok"], false);
        assert!(
            receipt["errors"]
                .as_array()
                .unwrap()
                .iter()
                .any(|error| { error.as_str().unwrap().contains("fixture GPU map refused") })
        );
        assert!(host.close_requested());
    }

    #[test]
    fn native_close_defers_until_requested_pixels_land_and_records_interruption() {
        let dir = tempfile::tempdir().unwrap();
        let (mut host, runtime, exit) =
            mounted(&dir, "capture requested\nsettle 100\n", DelayedPixels);
        host.after_frame();
        assert_eq!(
            runtime.borrow().scenario.as_ref().unwrap().captures().len(),
            0
        );
        host.request_close(CloseRequest::Native);
        assert!(
            !host.close_requested(),
            "Mesquite must finish its queued readback"
        );
        for _ in 0..6 {
            host.after_frame();
        }
        let runtime = runtime.borrow();
        let lane = runtime.scenario.as_ref().unwrap();
        assert!(lane.finished());
        assert_eq!(lane.captures().len(), 1);
        assert_eq!(exit.get(), 1);
        assert!(host.close_requested());
        let receipt: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("receipt.json")).unwrap())
                .unwrap();
        assert_eq!(receipt["ok"], false);
        assert!(receipt["errors"].as_array().unwrap().iter().any(|error| {
            error
                .as_str()
                .unwrap()
                .contains("window closed before the scenario completed")
        }));
    }

    fn click(host: &mut cambium_genet_winit_host::Harness<AppState, Logic, Child>, action: &str) {
        assert!(
            host.click_on(&taproot::Selector::role("button").with_attr("data-action", action)),
            "{action}"
        );
    }

    #[test]
    fn wait_holds_until_the_project_preservation_choice_is_resolved() {
        let dir = tempfile::tempdir().unwrap();
        let (mut host, runtime, exit) =
            mounted(&dir, "wait 60\nassert snap tracks == 5\n", DelayedPixels);
        assert!(host.click_on(&taproot::Selector::class("hocket-recorder-add-track")));
        host.update(AppState::tick);
        assert!(host.state().app.is_dirty());
        host.request_close(CloseRequest::Native);
        assert!(host.state().app.preservation_pending());
        host.relayout();
        for _ in 0..6 {
            host.after_frame();
        }
        assert!(!runtime.borrow().scenario.as_ref().unwrap().finished());
        click(&mut host, "preservation-cancel");
        for _ in 0..6 {
            host.after_frame();
        }
        assert!(runtime.borrow().scenario.as_ref().unwrap().finished());
        assert_eq!(exit.get(), 0);
    }

    #[test]
    fn cancelling_dirty_close_keeps_the_scenario_running() {
        let dir = tempfile::tempdir().unwrap();
        let (mut host, runtime, exit) = mounted(&dir, "settle 100\n", DelayedPixels);
        click(&mut host, "toggle-appearance");
        click(&mut host, "edit-appearance");
        host.request_close(CloseRequest::Native);
        host.relayout();
        click(&mut host, "cancel-close");
        for _ in 0..3 {
            host.after_frame();
        }
        assert!(!runtime.borrow().scenario.as_ref().unwrap().finished());
        assert!(!host.close_requested());
        assert_eq!(exit.get(), 0);
        assert!(!dir.path().join("receipt.json").exists());
    }

    #[test]
    fn appearance_save_close_finishes_an_interrupted_scenario_before_exit() {
        let dir = tempfile::tempdir().unwrap();
        let (mut host, runtime, exit) = mounted(&dir, "settle 100\n", DelayedPixels);
        click(&mut host, "toggle-appearance");
        click(&mut host, "edit-appearance");
        host.request_close(CloseRequest::Native);
        host.relayout();
        click(&mut host, "save-close");
        assert!(!host.close_requested());
        for _ in 0..3 {
            host.after_frame();
        }
        assert!(runtime.borrow().scenario.as_ref().unwrap().finished());
        assert!(host.close_requested());
        assert_eq!(exit.get(), 1);
        assert!(dir.path().join("themes.json").exists());
        assert!(!dir.path().join("choice.json").exists());
        assert!(dir.path().join("receipt.json").exists());
    }

    #[test]
    fn existing_and_appearance_scenarios_parse_without_a_product_grammar_fork() {
        for body in [
            include_str!("../../../scenarios/update_status.scn"),
            include_str!("../../../scenarios/update_action.scn"),
            include_str!("../../../scenarios/handoff_circle.scn"),
            include_str!("../../../scenarios/project_native_seed.scn"),
            include_str!("../../../scenarios/project_native_reopen.scn"),
            include_str!("../../../scenarios/tabard_appearance.scn"),
            include_str!("../../../scenarios/tabard_appearance_reopen.scn"),
            include_str!("../../../scenarios/tabard_appearance_same_id.scn"),
            include_str!("../../../scenarios/recorder_controls.scn"),
        ] {
            taproot::Scenario::parse(body).expect("shared scenario grammar");
        }
    }
}
