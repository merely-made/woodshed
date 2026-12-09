//! The Guitar section's host side (GUI plan R3): the one Ringdown session in
//! [`Shared`], fed the commands the docked screens queue, the host gates it
//! owns, and the projection the screens read. No MIDI is written here; the
//! session reaches the one writer through the MIDI owner's pedal handle.
//!
//! The seams with the catalog and the Looper (R7) meet here: a Card's
//! `Load on guitar` arrives as a queued session command; a fetched guitar
//! loop goes to Hocket ([`crate::guitar_loop`]); host-targeted presses go to
//! the Looper's transport through the table in the Looper settings.

use std::path::{Path, PathBuf};

use ringdown_model::Route;
use ringdown_session::{RouteRequest, Session};
use woodshed_core::settings::SettingsPage;
use woodshed_core::storage::AppSection;
use woodshed_views::stage::UiState;

use crate::capture_persistence::CapturePersistence;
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

/// The import of the pedal bindings Woodshed stored before Ringdown owned
/// them: the persona's own profile in Ringdown's settings, once per persona,
/// whether or not that file exists. Runs when a persona's settings become
/// readable. The store keeps the old value through every settings save until
/// the import is written; then it is dropped.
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
        // Whose bindings these are is not known yet, and a pending identity
        // saves nothing: wait until it settles.
        Some(PracticeSeal::Pending { .. }) => return,
        None => "Woodshed",
    };
    if shared.guitar.import_legacy(persona, bindings.profile()) {
        if let Err(error) = store.clear_legacy_pedal() {
            // Imported already; the next run finds it imported and retries.
            eprintln!("[woodshed] could not drop imported pedal bindings: {error}");
        }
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

/// Where fetched guitar loops are copied: beside Ringdown's settings file.
pub(crate) fn loops_dir(session: &Session) -> PathBuf {
    let settings = session.settings_path();
    settings
        .parent()
        .map_or_else(|| PathBuf::from("loops"), |dir| dir.join("loops"))
}

/// The player asked for the guitar's newest loop: the session copies it over
/// the app link or from the USB volume.
pub(crate) fn fetch_loop(session: &Session, ui: &mut UiState) {
    if !std::mem::take(&mut ui.guitar.fetch_loop) {
        return;
    }
    session.fetch_guitar_loop(&loops_dir(session));
    ui.guitar.loop_notice = session.snapshot().notice;
}

/// Hand every loop the session copied out to the hosted Hocket session,
/// which stores it under the active persona with the next save.
///
/// The copy beside Ringdown's settings is shared by every persona and is not
/// sealed, so it is removed once read, whether or not the import succeeded.
/// The guitar keeps its own loop; fetching again recovers a failed import.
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

/// Presses of host-targeted mappings, to the Looper transport actions the
/// Looper settings name.
pub(crate) fn route_presses(session: &Session, ui: &mut UiState) {
    let events = session.take_host_events();
    if !events.is_empty() {
        woodshed_views::stage::route_guitar_events(ui, &events);
    }
}

/// Publish the session's projection when it changed, after routing
/// host-targeted presses and landing fetched loops.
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
