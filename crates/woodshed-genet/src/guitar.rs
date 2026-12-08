//! The Guitar section's host side (GUI plan R3): the one Ringdown session in
//! [`Shared`], fed the commands the docked screens queue, the host gates it
//! owns, and the projection the screens read. No MIDI is written here; the
//! session reaches the one writer through the MIDI owner's pedal handle.

use std::path::{Path, PathBuf};

use ringdown_model::Route;
use ringdown_session::{RouteRequest, Session};
use woodshed_core::settings::SettingsPage;
use woodshed_core::storage::AppSection;
use woodshed_views::stage::UiState;

use crate::{shared::Shared, sync::Ctx};

/// Ringdown's per-machine settings file, which the Ringdown app reads too.
/// An isolated run (`WOODSHED_DATA_DIR`) keeps its own copy under that root
/// so a scenario never edits the player's bindings; unit tests get a fresh
/// temporary directory each.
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
        // No platform directory: the session reports the unwritable path.
        _ => ringdown_session::settings_path()
            .or_else(|| data_root.map(isolated))
            .unwrap_or_default(),
    }
}

/// The one-time import of the pedal bindings Woodshed stored before Ringdown
/// owned them. Runs when a persona's settings become readable; the session
/// applies it only while no Ringdown settings file exists, so later calls
/// change nothing.
pub fn import_legacy(shared: &Shared) {
    let Some(raw) = shared
        .storage
        .as_ref()
        .and_then(|store| store.load_settings())
    else {
        return;
    };
    if let Some(bindings) = woodshed_core::storage::legacy_pedal::read(&raw) {
        shared.guitar.import(bindings.profile());
    }
}

/// Hand the queued screen commands to the session, in order.
pub(crate) fn forward(session: &Session, ui: &mut UiState) {
    for command in std::mem::take(&mut ui.guitar.commands) {
        session.send(command);
    }
}

/// While the persona gate or a practice close is up, keys pass to the host
/// and inputs stay disarmed.
fn gate(session: &Session, ui: &UiState) {
    session.suspend_inputs(ui.persona.is_some() || ui.practice_close_pending);
}

/// Pedal route requests act on Woodshed's own MIDI settings: the output
/// picker stays on the settings page, so Connect opens it.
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
            // An explicit close and open of the selected output. Nothing is
            // replayed on it; the pedal gate sees a new receiver.
            RouteRequest::Reopen(Route::Pedal) => {
                if let Some(port) = ctx.runner.state().midi.selected_output().map(str::to_owned) {
                    use woodshed_core::midi::MidiBackend as _;
                    shared.midi.connect_output(None);
                    shared.midi.connect_output(Some(&port));
                }
            },
            // The session answers App and USB requests itself.
            _ => {},
        }
    }
}

/// Publish the session's projection when it changed. Host-targeted mapping
/// presses are drained here until Woodshed routes them (GUI plan R7).
pub(crate) fn project(shared: &Shared, ctx: &mut Ctx<'_>) {
    let _ = shared.guitar.take_host_events();
    let snapshot = shared.guitar.snapshot();
    if ctx.runner.state().guitar.snapshot != snapshot {
        ctx.runner.update(|ui| ui.guitar.snapshot = snapshot);
    }
}

/// The dispatch tail: commands first, so a Learn click establishes its
/// cursor before anything else polls the controller.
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

/// Once per frame. True while the session or a visible diagnostics recording
/// needs frames, and while a MIDI input is open: its bounded learning history
/// must keep draining, or an idle window would overflow it and disarm.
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
