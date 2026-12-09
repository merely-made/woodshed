// SPDX-License-Identifier: MPL-2.0
//! The Patterns screen's host side (GUI plan R5): kit-panel actions go to the
//! session-owned selection, audition goes to the lazily opened audio host,
//! and the file and folder choosers are the platform's dialogs. Writing to
//! the guitar is the session's, on the player's Send click.
use audio_pack_views::PackAction;
use ringdown_model::Command;
use ringdown_views::PatternRequest;
use std::path::PathBuf;

use crate::app::AppState;

/// The platform's folder chooser; `None` on cancel or without a graphical
/// dialog backend (never a console prompt).
fn choose_folder(title: &str) -> Option<PathBuf> {
    use light_file_dialog::dialog::{Dialog, DialogBackend, SelectFolder};
    light_file_dialog::set_verbose(0);
    light_file_dialog::set_silent(1);
    light_file_dialog::set_force_console(0);
    if !DialogBackend::query().graphic {
        return None;
    }
    SelectFolder::new(title)
        .show()
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

fn choose_export(state: &mut AppState) {
    let name = format!(
        "{}.mid",
        state
            .snapshot
            .patterns
            .pattern_id
            .as_deref()
            .unwrap_or("pattern")
    );
    if let Some(path) = cambium_genet_winit_host::choose_save_path(
        "Export the guitar pattern to a file",
        &name,
        &["mid"],
    ) {
        state.session.send(Command::ExportPattern { path });
    }
}

fn pack(state: &mut AppState, action: PackAction) {
    let session = &state.session;
    match action {
        PackAction::Bundled => session.load_bundled_kit(),
        PackAction::Import => {
            if let Some(folder) = choose_folder("Choose an audio pack folder") {
                session.load_kit_folder(&folder);
            }
        },
        PackAction::Clear => session.clear_kit(),
        PackAction::Pattern { revision, id } => session.select_pattern(&revision, &id),
        PackAction::Edit { revision, edit } => session.edit_pattern(&revision, edit),
        // The panel's one-bar export is the guitar file's export here.
        PackAction::ExportMidi => choose_export(state),
        // There is no recorder track in this app.
        PackAction::AddLoop => {},
    }
}

fn audition(state: &mut AppState) {
    let Some(kit) = state.session.kit() else {
        return;
    };
    let bars = 1 + state.snapshot.patterns.export.body_bars;
    state.view.patterns.audition_notice = state.audition.play(&kit, bars).err();
}

/// Carry out what the Patterns screen queued, in order.
pub fn drain(state: &mut AppState) {
    for request in std::mem::take(&mut state.view.pattern_requests) {
        match request {
            PatternRequest::Pack(action) => pack(state, action),
            PatternRequest::Audition => audition(state),
            PatternRequest::StopAudition => state.audition.stop(),
            PatternRequest::ChooseExportPath => choose_export(state),
            PatternRequest::ChooseVolume => {
                if let Some(folder) = choose_folder("Choose the guitar's volume (HYVIBE)") {
                    state.session.send(Command::SetUsbVolume(Some(folder)));
                }
            },
        }
    }
}
