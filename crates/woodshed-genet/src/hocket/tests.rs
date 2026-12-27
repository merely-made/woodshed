use super::*;
use crate::drive;
use hocket_app::{RecorderMount, Services};
use hocket_project::{media::MediaStore, project_store::ProjectStore};
use muniment::{MemoryBackend, ZipBackend};
use std::time::Duration;
use taproot::Selector;
use woodshed_core::audio::{AudioBackend, TransportState};
use woodshed_playback::CpalBackend;
use woodshed_views::workspace::WorkspacePanel as Panel;

fn layer(app: &mut HocketApp, level: f32) {
    let track = app.recorder.session.tracks[0].id;
    app.recorder
        .append_imported_audio(track, &[level; 64], 48_000, 1)
        .unwrap();
    assert!(app.is_dirty());
}

pub(crate) fn dirty_hidden(ui: &mut UiState) {
    ui.activate_workspace_panel(Panel::Hocket);
    let app = ui.hocket.as_mut().unwrap();
    let open = app.drain_requests().next().unwrap();
    assert!(app.apply(open.ticket.reply(Update::Failed("offline".into()))));
    layer(app, 0.25);
    ui.activate_workspace_panel(Panel::Practice);
}

fn click_backend() -> CpalBackend {
    let mut backend = CpalBackend::offline_for_test();
    backend.set_metronome(TransportState {
        playing: true,
        bpm: 240.0,
    });
    backend
}

#[test]
fn panel_loops_mix_with_the_practice_click_then_leave_its_phase_and_samples_intact() {
    let shared = Shared::with_store(None, None, None);
    let shared = &mut *shared.borrow_mut();
    let mut ui = UiState::new();
    shared.backend = Some(click_backend());
    let mut reference = click_backend();
    ui.activate_workspace_panel(Panel::Hocket);
    let app = ui.hocket.as_mut().unwrap();
    app.recorder.session.bpm = 600.;
    app.recorder.session.time_signature.numerator = 1;
    service(shared, &mut ui);
    layer(ui.hocket.as_mut().unwrap(), 0.25);
    service(shared, &mut ui);
    let host = shared
        .backend
        .as_ref()
        .unwrap()
        .audio_host()
        .unwrap()
        .clone();
    let generation = host.generation();
    assert_eq!(host.mount_labels().len(), 2);
    let mut heard = false;
    let mut after = false;
    for block in 0..120 {
        if block == 60 {
            assert!(heard, "expected a click over the Hocket layer");
            ui.app_settings.audio_midi.hocket_keep_playing = true;
            ui.activate_workspace_panel(Panel::Practice);
        }
        if block == 70 {
            ui.activate_workspace_panel(Panel::Hocket);
            ui.app_settings.audio_midi.hocket_keep_playing = false;
            ui.close_hocket();
        }
        service(shared, &mut ui);
        drive::poll_audio(shared).unwrap();
        reference.service();
        let actual = shared
            .backend
            .as_mut()
            .unwrap()
            .advance_receipt_frames(256)
            .unwrap();
        let expected = reference.advance_receipt_frames(256).unwrap();
        let click = expected.iter().any(|v| v.abs() > 0.01);
        if block >= 70 {
            assert_eq!(host.mount_labels().len(), 1);
            assert_eq!(
                actual, expected,
                "click changed after close at block {block}"
            );
            after |= click;
        } else if block >= 21 {
            assert!(
                actual
                    .iter()
                    .zip(&expected)
                    .all(|(a, b)| (a - b - 0.25).abs() < 1e-5),
                "mixed block {block}"
            );
            heard |= click;
        }
    }
    assert!(after);
    assert_eq!(host.generation(), generation);
    assert!(ui.hocket.as_ref().unwrap().is_dirty());
}

#[test]
fn native_close_checks_hidden_edits_and_cancel_keeps_the_project() {
    let store = woodshed_core::storage::SessionStore::new(
        Box::new(MemoryBackend::default()) as crate::storage::HostBackend
    );
    let (_shared, mut host) = crate::tests::save_close_harness(store);
    host.update(dirty_hidden);
    let close = cambium_genet_winit_host::CloseRequest::Native;
    host.request_close(close);
    let button = |key| Selector::role("button").with_attr("data-action", key);
    host.relayout();
    assert!(!host.close_requested());
    assert!(host.click_on(&button("preservation-retry")));
    assert!(!host.close_requested());
    assert!(host.click_on(&button("preservation-cancel")));
    assert!(host.state().hocket_exit.is_none());
    assert!(!host.close_requested());
    assert!(host.state().hocket.as_ref().unwrap().is_dirty());
    host.request_close(cambium_genet_winit_host::CloseRequest::Native);
    host.relayout();
    assert!(host.click_on(&button("preservation-discard")));
    assert!(host.close_requested());
}

fn settle(projects: &mut Projects, app: &mut HocketApp, path: Option<&std::path::Path>) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while app.is_project_io_active() {
        projects.poll(app, |_| path.map(|p| p.to_owned()));
        assert!(Instant::now() < deadline, "{}", app.project_status_label());
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn file_copy_and_mix_survive_an_unavailable_library() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Practice.hock");
    let mix = dir.path().join("Practice.wav");
    let mut projects = Projects::new(Arc::new(|| {}), Box::new(|_| Err("offline".into())));
    let mut panel = UiState::new();
    panel.activate_workspace_panel(Panel::Hocket);
    let app = panel.hocket.as_mut().unwrap();
    settle(&mut projects, app, None);
    layer(app, 0.25);
    let expected = app.recorder.project_bundle();
    app.choose_project_to_save();
    settle(&mut projects, app, Some(&file));
    assert!(!app.is_dirty(), "{}", app.project_status_label());
    let store = ProjectStore::new(ZipBackend::open(&file).unwrap());
    let opened = pollster::block_on(store.load()).unwrap();
    assert_eq!(opened.bundle, expected);
    assert!(opened.missing_media.is_empty());
    let mut standalone = HocketApp::new(RecorderMount::new(1), Services::files());
    standalone.choose_project_to_open();
    settle(&mut projects, &mut standalone, Some(&file));
    assert_eq!(standalone.recorder.project_bundle(), expected);
    layer(&mut standalone, 0.125);
    standalone.choose_project_to_save();
    settle(&mut projects, &mut standalone, None);
    assert!(!standalone.is_dirty());
    app.choose_project_to_open();
    settle(&mut projects, app, Some(&file));
    assert_eq!(
        app.recorder.project_bundle(),
        standalone.recorder.project_bundle()
    );
    assert_eq!(app.recorder.store.len(), 2);
    app.choose_mix_export();
    settle(&mut projects, app, Some(&mix));
    let reader = hound::WavReader::open(mix).unwrap();
    assert!(reader.duration() > 0);
}

#[test]
fn library_round_trip_between_the_panel_and_a_separate_standalone_mount() {
    let mere = domain_store::test_support::SyntheticMere::default();
    let worker = || {
        let mere = mere.clone();
        Projects::new(
            Arc::new(|| {}),
            Box::new(move |wake| {
                Ok(Box::new(hocket_host::shared::Projects::new(
                    mere.clone(),
                    wake,
                )))
            }),
        )
    };
    let mut ui = UiState::new();
    ui.activate_workspace_panel(Panel::Hocket);
    let mut first = worker();
    let panel = ui.hocket.as_deref_mut().unwrap();
    settle(&mut first, panel, None);
    layer(panel, 0.25);
    panel.choose_project_to_save();
    settle(&mut first, panel, None);
    assert!(!panel.is_dirty(), "{}", panel.project_status_label());
    let mut second = worker();
    let mut standalone = HocketApp::new(RecorderMount::new(1), panel.services());
    settle(&mut second, &mut standalone, None);
    let id = panel.recorder.session.id;
    assert_eq!(standalone.projects()[0].id, id);
    standalone.open_kept_project(id);
    settle(&mut second, &mut standalone, None);
    assert_eq!(
        standalone.recorder.project_bundle(),
        panel.recorder.project_bundle()
    );
    assert_eq!(standalone.recorder.store.len(), 1);
    layer(&mut standalone, 0.125);
    standalone.choose_project_to_save();
    settle(&mut second, &mut standalone, None);
    assert!(!standalone.is_dirty());
    panel.open_kept_project(id);
    settle(&mut first, panel, None);
    assert_eq!(
        panel.recorder.project_bundle(),
        standalone.recorder.project_bundle()
    );
    assert_eq!(panel.recorder.store.len(), 2);
}

#[test]
fn workspace_button_mounts_the_real_recorder_and_routes_clock_and_panel_controls() {
    let mut ui = UiState::new();
    ui.set_viewport_width(1280.);
    ui.set_viewport_height(900.);
    ui.set_bpm(87.5);
    ui.looper.beats = 5;
    let sheet = crate::appearance::stylesheet(&ui);
    let logic: crate::sync::Logic = Box::new(woodshed_views::stage::stage_root);
    let mut host = cambium_genet_winit_host::Harness::new(sheet, ui, logic);
    host.layout_at(1280., 900.);
    let button = |key| Selector::role("button").with_attr("data-action", key);
    assert!(host.click_on(&Selector::class("workspace-panel").with_attr("aria-label", "Hocket")));
    host.update(|ui| {
        let app = ui.hocket.as_mut().unwrap();
        let open = app.drain_requests().next().unwrap();
        app.apply(open.ticket.reply(Update::Failed("offline".into())));
    });
    host.relayout();
    for class in [
        "hocket-app",
        "hocket-top",
        "hocket-recorder-transport-wrap",
        "hocket-pack-panel",
    ] {
        let node = {
            let dom = host.runner().dom();
            let dom = dom.borrow();
            taproot::matching_classes(&dom, &Selector::class(class))[0]
        };
        let (x, y, w, h) = host.painted_rect(node).unwrap();
        assert!(
            x >= 0. && y >= 0. && w > 0. && h > 0. && y + h <= 901.,
            "{class} {x} {y} {w} {h}"
        );
    }
    assert!(host.click_on(&button("hocket-copy-clock")));
    let session = &host.state().hocket.as_ref().unwrap().recorder.session;
    assert_eq!(session.bpm, 87.5);
    assert_eq!(session.time_signature.numerator, 5);
    assert!(host.click_on(&Selector::class("hocket-recorder-add-track")));
    let mut audio = EngineAudio::from_owned(Err("offline".into()));
    host.update(|ui| ui.hocket.as_mut().unwrap().tick(&mut audio, 1, 0.));
    assert_eq!(
        host.state()
            .hocket
            .as_ref()
            .unwrap()
            .recorder
            .session
            .tracks
            .len(),
        5
    );
    assert!(host.click_on(&button("hocket-keep-playing")));
    assert!(host.state().app_settings.audio_midi.hocket_keep_playing);
    assert!(host.click_on(&button("hocket-close-panel")));
    assert!(!host.state().hocket_visible());
}
