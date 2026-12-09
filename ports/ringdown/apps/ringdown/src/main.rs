// SPDX-License-Identifier: MPL-2.0
//! Ringdown's desktop app (GUI plan R4): the shared guitar-remote screens in
//! one window on the shared Cambium desktop host.
//!
//! The process has one MIDI owner (`midi_runtime::MidiHost`) and one Ringdown
//! session borrowing its pedal handle, exactly as Woodshed's Guitar section
//! does. The app adds only what has no other home here: the MIDI port pickers
//! on the Connection screen, key forwarding, the text seam, the diagnostics
//! save dialog, and the Patterns screen's host work (kit actions, audition,
//! file and folder choosers). Default builds carry no private protocol crate;
//! the research feature `hyvibe-rpc` installs the private app link, which
//! adds the Tones screen and the tone-slot and metronome pads.

mod app;
mod audition;
mod keys;
mod patterns;
mod view;

use std::path::PathBuf;

use cambium_genet_winit_host::{CloseDisposition, HostHooks, HostOptions, Init, WindowFrame, run};
use midi_runtime::MidiHost;
use ringdown_session::Session;

use app::AppState;
use view::{Child, Logic};

const HELP: &str = "\
ringdown: a guitar remote over standard MIDI.

Usage: ringdown [--settings <path>] [--midi-pedal-stdio]

  --settings <path>    Ringdown settings file (default: the per-machine file
                       Woodshed's Guitar section also reads)
  --midi-pedal-stdio   Accept JSON-line `status` and `trigger` commands on
                       stdin through the same MIDI writer
";

struct Args {
    settings: Option<PathBuf>,
    stdio: bool,
}

fn args() -> Args {
    let mut parsed = Args {
        settings: None,
        stdio: false,
    };
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--midi-pedal-stdio") => parsed.stdio = true,
            Some("--settings") => match args.next() {
                Some(path) => parsed.settings = Some(PathBuf::from(path)),
                None => fail("--settings needs a path"),
            },
            Some("--help" | "-h") => {
                print!("{HELP}");
                std::process::exit(0);
            },
            _ => fail(&format!("unknown argument {}", arg.to_string_lossy())),
        }
    }
    parsed
}

fn fail(message: &str) -> ! {
    eprintln!("[ringdown] {message}\n\n{HELP}");
    std::process::exit(2);
}

/// Save a diagnostics export the session froze, through the platform's save
/// dialog, to a new file only.
fn save_diagnostics(state: &AppState) {
    use std::io::Write as _;
    let Some(bytes) = state.session.take_diagnostics_export() else {
        return;
    };
    let notice = match cambium_genet_winit_host::choose_save_path(
        "Export MIDI diagnostics to a new file",
        "midi-diagnostics.json",
        &["json"],
    ) {
        None => "Diagnostic export cancelled; history retained.".to_string(),
        Some(path) => match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .and_then(|mut file| file.write_all(&bytes).and_then(|()| file.sync_all()))
        {
            Ok(()) => format!("Diagnostic snapshot exported to {}.", path.display()),
            Err(error) => format!("Could not write {}: {error}", path.display()),
        },
    };
    state.session.finish_diagnostics_export(notice);
}

fn hooks() -> HostHooks<AppState, Logic, Child> {
    HostHooks {
        frame: Box::new(|ctx| {
            let mut busy = false;
            ctx.runner.update(|state| busy = state.poll());
            busy
        }),
        after_dispatch: Box::new(|ctx| {
            ctx.runner.update(|state| {
                save_diagnostics(state);
                state.after_commands();
            });
        }),
        // The volume tick below: poll, which rescans only while Patterns or
        // Connection is shown.
        after_wake: Box::new(|ctx| {
            ctx.runner.update(|state| {
                state.poll();
            });
        }),
        close_request: Box::new(|_ctx, _request| CloseDisposition::Exit),
        focused_text: Box::new(view::focused_text),
        key_intercept: Box::new(keys::keyboard),
        ..cambium_genet_winit_host::inert_hooks()
    }
}

fn main() {
    let args = args();
    let midi = MidiHost::new();
    if args.stdio {
        midi.enable_pedal_stdio();
    }
    let settings = args
        .settings
        .or_else(ringdown_session::settings_path)
        // No platform directory: the session reports the unwritable path.
        .unwrap_or_default();
    let session = Session::open(midi.pedal(), settings);
    // Nothing connects until the player asks on Connection (or a screen asks
    // under One link at a time with switching by screen).
    #[cfg(feature = "hyvibe-rpc")]
    session.set_app_link(Box::new(ringdown_app_link::AppLinkWorker::spawn()));
    let mut state = Some(AppState::new(session, Some(midi)));
    let options = HostOptions {
        title: "Ringdown".into(),
        window_frame: WindowFrame::Host,
        initial_logical_size: (980.0, 680.0),
        size_env: Some(("RINGDOWN_WIDTH".into(), "RINGDOWN_HEIGHT".into())),
        ..Default::default()
    };
    run(
        options,
        move |_window, _commands, wake| {
            // An idle window still notices the guitar's volume come and go.
            let tick = wake.callback();
            let _ = std::thread::Builder::new()
                .name("ringdown-usb-tick".into())
                .spawn(move || {
                    loop {
                        std::thread::sleep(ringdown_session::USB_POLL);
                        tick();
                    }
                });
            Init {
                state: state.take().expect("the host boots once"),
                logic: view::root as Logic,
                sheet: view::sheet(),
                fonts: Vec::new(),
                images: Vec::new(),
            }
        },
        hooks(),
    )
    .expect("run Ringdown");
}

#[cfg(test)]
mod tests;
