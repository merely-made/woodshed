//! Export to Hocket: a one-way copy of the hosted takes as a `.hock` file
//! that standalone Hocket opens. Track names are Card labels. Hocket plays
//! every track's active layer at once, so the file is a multi-track snapshot
//! of the Cards rather than Set-order playback.
use std::path::PathBuf;

use crate::sync::Ctx;

#[cfg(target_os = "macos")]
fn destination(name: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Export to Hocket")
        .set_file_name(name)
        .add_filter("Hocket project", &["hock"])
        .save_file()
}
#[cfg(not(target_os = "macos"))]
fn destination(name: &str) -> Option<PathBuf> {
    cambium_genet_winit_host::choose_save_path("Export to Hocket", name, &["hock"])
}

pub fn after_dispatch(shared: &crate::shared::Shared, ctx: &mut Ctx<'_>) {
    after_dispatch_with(shared, ctx, |name| {
        if std::env::var_os("WOODSHED_SCENARIO").is_some() {
            return std::env::var_os("WOODSHED_CAPTURE_DIR")
                .map(|dir| PathBuf::from(dir).join("exported.hock"));
        }
        destination(name)
    });
}

pub(crate) fn after_dispatch_with(
    shared: &crate::shared::Shared,
    ctx: &mut Ctx<'_>,
    choose: impl FnOnce(&str) -> Option<PathBuf>,
) {
    if !ctx.runner.state().loop_hocket_export {
        return;
    }
    ctx.runner.update(|ui| ui.loop_hocket_export = false);
    let Some(path) = choose("Woodshed takes.hock") else {
        ctx.runner
            .update(|ui| ui.loop_hocket_notice = Some("Export to Hocket cancelled.".into()));
        return;
    };
    let result = export(shared, &path);
    ctx.runner.update(|ui| {
        ui.loop_hocket_notice = Some(match result {
            Ok(path) => format!("Exported to Hocket: {}", path.display()),
            Err(e) => format!("Export to Hocket failed: {e}"),
        });
    });
}

/// Write beside the destination, then move into place, so a failed write
/// never leaves a partial `.hock` under the chosen name.
pub(crate) fn export(
    shared: &crate::shared::Shared,
    path: &std::path::Path,
) -> Result<PathBuf, String> {
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err("Choose a regular file rather than a symbolic link.".into());
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."))
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let target = parent.join(path.file_name().ok_or("Choose a file name")?);
    crate::music_export::protect_destination(shared, &target)?;
    let staging = tempfile::TempDir::new_in(&parent).map_err(|e| e.to_string())?;
    let staged = staging.path().join("export.hock");
    shared.capture_persistence.export_hock(&staged)?;
    std::fs::rename(&staged, &target).map_err(|e| e.to_string())?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    #[test]
    fn export_writes_the_hosted_takes_and_replaces_by_rename() {
        let directory = tempfile::tempdir().unwrap();
        let shared = crate::shared::Shared::with_store(None, None, None);
        let target = directory.path().join("takes.hock");
        std::fs::write(&target, b"older").unwrap();
        let written = super::export(&shared.borrow(), &target).unwrap();
        assert_eq!(written.file_name(), target.file_name());
        let loaded = pollster::block_on(
            hocket_project::project_store::ProjectStore::new(
                muniment::ZipBackend::open(&target).unwrap(),
            )
            .load(),
        )
        .unwrap();
        assert!(loaded.bundle.session.tracks.is_empty());
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }
}
