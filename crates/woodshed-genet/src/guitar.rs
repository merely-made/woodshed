use std::path::{Path, PathBuf};

use ringdown_model::Route;
use ringdown_session::{RouteRequest, Session};
use woodshed_core::settings::SettingsPage;
use woodshed_core::storage::AppSection;
use woodshed_views::stage::UiState;

use crate::capture_persistence::CapturePersistence;
use crate::{shared::Shared, sync::Ctx};

pub fn settings_path(data_root: Option<&Path>) -> PathBuf {
    let isolated = |root: &Path| root.join("ringdown").join("settings.json");
    if cfg!(test) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = format!("woodshed-test-ringdown-{}-{n}", std::process::id());
        return isolated(&std::env::temp_dir().join(dir));
    }
    match data_root {
        Some(root) if std::env::var_os("WOODSHED_DATA_DIR").is_some() => isolated(root),
        _ => ringdown_session::settings_path()
            .or_else(|| data_root.map(isolated))
            .unwrap_or_default(),
    }
}

pub fn import_legacy(shared: &Shared) {
    let Some(store) = shared.storage.as_ref() else {
        return;
    };
    let Some(bindings) = store
        .load_settings()
        .and_then(|raw| woodshed_core::storage::legacy_pedal::read(&raw))
    else {
        return;
    };
    use woodshed_views::persona::PracticeSeal;
    let persona = match &shared.seal {
        Some(PracticeSeal::Sealed { persona, .. }) => persona.as_str(),
        Some(PracticeSeal::Pending { .. }) => return,
        None => "Woodshed",
    };
    if shared.guitar.import_legacy(persona, bindings.profile()) {
        if let Err(error) = store.clear_legacy_pedal() {
            eprintln!("[woodshed] could not drop imported pedal bindings: {error}");
        }
    }
}

pub(crate) fn forward(session: &Session, ui: &mut UiState) {
    for command in std::mem::take(&mut ui.guitar.commands) {
        session.send(command);
    }
}

fn gate(session: &Session, ui: &UiState) {
    session.suspend_inputs(ui.persona.is_some() || ui.practice_close_pending);
}

fn routes(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    for request in shared.guitar.take_route_requests() {
        match request {
            RouteRequest::Connect(Route::Pedal) => ctx.runner.update(|ui| {
                ui.select_app_section(AppSection::Settings);
                ui.app_settings.page = SettingsPage::AudioMidi;
            }),
            RouteRequest::Release(Route::Pedal) => {
                ctx.runner.update(|ui| ui.midi.output_dd.selected = 0);
            },
            RouteRequest::Reopen(Route::Pedal) => {
                if let Some(port) = ctx.runner.state().midi.selected_output().map(str::to_owned) {
                    use woodshed_core::midi::MidiBackend as _;
                    shared.midi.connect_output(None);
                    shared.midi.connect_output(Some(&port));
                }
            },
            _ => {},
        }
    }
}

pub(crate) fn loops_dir(session: &Session) -> PathBuf {
    let settings = session.settings_path();
    settings
        .parent()
        .map_or_else(|| PathBuf::from("loops"), |dir| dir.join("loops"))
}

pub(crate) fn fetch_loop(session: &Session, ui: &mut UiState) {
    if !std::mem::take(&mut ui.guitar.fetch_loop) {
        return;
    }
    session.fetch_guitar_loop(&loops_dir(session));
    ui.guitar.loop_notice = session.snapshot().notice;
}

pub(crate) fn land_loops(session: &Session, loops: &mut CapturePersistence, ui: &mut UiState) {
    for fetched in session.take_fetched_loops() {
        let mut notice = match loops.accept_guitar_loop(&fetched) {
            Ok(imported) => imported.notice(),
            Err(error) => format!("Guitar loop not added to Hocket: {error}"),
        };
        if let Err(error) = std::fs::remove_file(&fetched.path) {
            if error.kind() != std::io::ErrorKind::NotFound {
                notice.push_str(&format!(
                    " The unsealed copy at {} could not be removed: {error}",
                    fetched.path.display()
                ));
            }
        }
        ui.guitar.loop_notice = Some(notice);
    }
}

pub(crate) fn route_presses(session: &Session, ui: &mut UiState) {
    let events = session.take_host_events();
    if !events.is_empty() {
        woodshed_views::stage::route_guitar_events(ui, &events);
    }
}

pub(crate) fn project(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    let session = shared.guitar.clone();
    let pending = session.has_host_work();
    if pending || ctx.runner.state().guitar.fetch_loop || !ctx.runner.state().guitar.session {
        let loops = &mut shared.capture_persistence;
        ctx.runner.update(|ui| {
            ui.guitar.session = true;
            fetch_loop(&session, ui);
            route_presses(&session, ui);
            land_loops(&session, loops, ui);
        });
    }
    let snapshot = session.snapshot();
    if ctx.runner.state().guitar.snapshot != snapshot {
        ctx.runner.update(|ui| ui.guitar.snapshot = snapshot);
    }
}

pub fn after_dispatch(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    gate(&shared.guitar, ctx.runner.state());
    if !ctx.runner.state().guitar.commands.is_empty() {
        let session = shared.guitar.clone();
        ctx.runner.update(|ui| forward(&session, ui));
    }
    routes(shared, ctx);
    crate::midi_diagnostics::after_dispatch(shared);
    project(shared, ctx);
}

pub fn poll(shared: &mut Shared, ctx: &mut Ctx<'_>) -> bool {
    use woodshed_core::midi::MidiBackend as _;
    gate(&shared.guitar, ctx.runner.state());
    shared.guitar.poll();
    project(shared, ctx);
    let ui = ctx.runner.state();
    shared.guitar.needs_service()
        || shared.midi.connected_input().is_some()
        || (ui.section == AppSection::Guitar && ui.guitar.snapshot.diagnostics.recording)
}
