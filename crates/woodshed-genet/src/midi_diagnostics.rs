//! Desktop file-dialog coordination for the MIDI diagnostics export. The
//! Ringdown session owns the controls and freezes the bytes; this only saves
//! them to a new file the player chooses. No MIDI writer.
use crate::{shared::Shared, sync::Ctx};
use ringdown_session::Session;
use std::{
    io::Write,
    sync::{Arc, mpsc},
};

#[derive(Default)]
pub struct DiagnosticExport {
    job: Option<mpsc::Receiver<Result<Option<std::path::PathBuf>, String>>>,
    wake: Option<Arc<dyn Fn() + Send + Sync>>,
    close_after: bool,
}
impl DiagnosticExport {
    pub fn set_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.wake = Some(wake);
    }
    fn start(&mut self, session: &Session, bytes: Vec<u8>) {
        if self.job.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let wake = self.wake.clone();
        match std::thread::Builder::new()
            .name("woodshed-midi-diagnostic-export".into())
            .spawn(move || {
                let result = (|| {
                    let Some(path) = rfd::FileDialog::new()
                        .set_title("Export MIDI diagnostics to a new file")
                        .set_file_name("midi-diagnostics.json")
                        .add_filter("JSON", &["json"])
                        .save_file()
                    else {
                        return Ok(None);
                    };
                    let mut file = std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&path)
                        .map_err(|error| format!("Could not create {}: {error}", path.display()))?;
                    file.write_all(&bytes)
                        .and_then(|_| file.sync_all())
                        .map_err(|error| format!("Could not finish {}: {error}", path.display()))?;
                    Ok(Some(path))
                })();
                let _ = tx.send(result);
                if let Some(wake) = wake {
                    wake();
                }
            }) {
            Ok(_) => self.job = Some(rx),
            Err(error) => {
                session.finish_diagnostics_export(format!("Could not start export: {error}"))
            },
        }
    }
    fn poll(&mut self, session: &Session) {
        let Some(rx) = &self.job else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("Diagnostic export stopped before completing.".into()),
        };
        self.job = None;
        session.finish_diagnostics_export(match result {
            Ok(Some(path)) => format!("Diagnostic snapshot exported to {}.", path.display()),
            Ok(None) => "Diagnostic export cancelled; history retained.".into(),
            Err(error) => error,
        });
    }
}

/// Finish a completed dialog, then start one for an export the session froze.
pub fn after_dispatch(shared: &mut Shared) {
    shared.midi_diagnostics.poll(&shared.guitar);
    if let Some(bytes) = shared.guitar.take_diagnostics_export() {
        shared.midi_diagnostics.start(&shared.guitar, bytes);
    }
}

pub fn poll(shared: &mut Shared, ctx: &mut Ctx<'_>) {
    shared.midi_diagnostics.poll(&shared.guitar);
    crate::guitar::project(shared, ctx);
    if shared.midi_diagnostics.job.is_none()
        && std::mem::take(&mut shared.midi_diagnostics.close_after)
    {
        *ctx.close =
            crate::prepare_close(shared, ctx) == cambium_genet_winit_host::CloseDisposition::Exit;
    }
}

pub fn close_request(
    shared: &mut Shared,
    ctx: &mut Ctx<'_>,
) -> Option<cambium_genet_winit_host::CloseDisposition> {
    if shared.midi_diagnostics.job.is_none() {
        return None;
    }
    shared.midi_diagnostics.close_after = true;
    shared
        .guitar
        .set_diagnostics_notice("Finish or cancel diagnostic export before closing.".into());
    crate::guitar::project(shared, ctx);
    Some(cambium_genet_winit_host::CloseDisposition::KeepVisible)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cambium_genet_winit_host::CloseRequest;

    #[test]
    fn pending_export_defers_native_close_until_cancel_save_or_failure_is_observed() {
        for result in [
            Ok(None),
            Ok(Some(std::path::PathBuf::from("captured.json"))),
            Err("write refused".to_string()),
        ] {
            let store = woodshed_core::storage::SessionStore::new(Box::new(
                muniment::MemoryBackend::default(),
            )
                as crate::storage::HostBackend);
            let (shared, mut host) = crate::tests::save_close_harness(store);
            let (tx, rx) = mpsc::channel();
            shared.borrow_mut().midi_diagnostics.job = Some(rx);
            host.request_close(CloseRequest::Native);
            assert!(!host.close_requested());
            assert!(shared.borrow().midi_diagnostics.close_after);
            assert_eq!(
                host.state().guitar.snapshot.diagnostics.notice.as_deref(),
                Some("Finish or cancel diagnostic export before closing.")
            );
            tx.send(result).unwrap();
            host.wake().wake();
            assert!(host.process_wake());
            assert!(host.close_requested());
            assert!(shared.borrow().midi_diagnostics.job.is_none());
            assert!(!shared.borrow().guitar.snapshot().diagnostics.export_busy);
        }
    }

    #[test]
    fn cancelled_or_failed_job_reports_to_the_session() {
        for (result, notice) in [
            (Ok(None), "Diagnostic export cancelled; history retained."),
            (Err("write refused".to_string()), "write refused"),
        ] {
            let midi = midi_runtime::MidiHost::new();
            let session = Session::open(midi.pedal(), crate::guitar::settings_path(None));
            let (tx, rx) = mpsc::channel();
            let mut export = DiagnosticExport {
                job: Some(rx),
                ..Default::default()
            };
            tx.send(result).unwrap();
            export.poll(&session);
            let diagnostics = session.snapshot().diagnostics;
            assert!(!diagnostics.export_busy);
            assert_eq!(diagnostics.notice.as_deref(), Some(notice));
            assert!(export.job.is_none());
        }
    }
}
