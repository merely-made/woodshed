use std::path::Path;

use domain_store::Side;

use super::*;

impl Desktop {
    pub(crate) fn follow_other_devices(&mut self, state: &mut RedshankSurfaceState) {
        if self.others.arrived() && self.settled(state) {
            let taken = self.others.admit();
            self.show_library(state, taken);
        }
        state.difference = self.others.difference();
    }

    pub(crate) fn choose_version(
        &mut self,
        state: &mut RedshankSurfaceState,
        side: Side,
    ) -> Result<(), String> {
        if !self.settled(state) {
            return Err("Finish the current note or download, then choose".into());
        }
        let taken = self.others.choose(side);
        self.show_library(state, taken);
        state.difference = self.others.difference();
        Ok(())
    }

    fn settled(&self, state: &RedshankSurfaceState) -> bool {
        let saved = &self.persistence;
        saved.recovery_error.is_none()
            && saved.revision == saved.durable
            && saved.in_flight.is_none()
            && self.saved_draft.is_none()
            && self.voice_session.is_none()
            && self.alignment_pending.is_none()
            && self.pending_note_open.is_none()
            && state.text_capture.is_none()
            && !self.closing
    }

    fn show_library(
        &mut self,
        state: &mut RedshankSurfaceState,
        taken: Result<Option<RedshankModel>, String>,
    ) {
        let model = match taken {
            Ok(Some(model)) => model,
            Ok(None) => return,
            Err(error) => {
                state.notice = Some(format!(
                    "Changes from another device are not shown: {error}"
                ));
                return;
            },
        };
        let before = std::mem::replace(&mut self.session.model, model);
        let Some(id) = self.session.selected.clone() else {
            return;
        };
        let model = &self.session.model;
        let playing = self.runtime.snapshot().state == PlaybackState::Playing;
        let moved = before.progress.get(&id) != model.progress.get(&id);
        let result = if !model.library.contains_key(&id) {
            self.session.selected = None;
            self.session.open_listening = None;
            self.send(PlaybackCommand::Pause)
        } else if moved && !playing && here(model, &id) {
            self.session.hold_progress = true;
            self.select(id)
        } else {
            Ok(())
        };
        if let Err(error) = result {
            state.notice = Some(error);
        }
    }
}

pub(crate) fn here(model: &RedshankModel, id: &ItemId) -> bool {
    match model.library.get(id).map(LibraryItem::source) {
        Some(MediaSource::Local { path }) => Path::new(path).is_absolute(),
        Some(_) => true,
        None => false,
    }
}

pub(crate) fn local_identity(path: &Path) -> Result<ItemId, String> {
    let mut hasher = blake3::Hasher::new();
    std::fs::File::open(path)
        .and_then(|file| hasher.update_reader(file).map(|_| ()))
        .map_err(|error| format!("Could not open {}: {error}", path.display()))?;
    Ok(ItemId(format!("local:{}", hasher.finalize().to_hex())))
}
