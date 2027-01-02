use super::*;
use domain_store::{
    Attached, Resident,
    choices::Location,
    places::{Action, Event, Panel},
};
use redshank_surfaces::PlaceRequest;

type Wake = Arc<dyn Fn() + Send + Sync>;
#[derive(Default)]
pub(super) struct Places {
    pub base: Option<PathBuf>,
    pub connection: Option<Attached>,
    pub imports: Option<domain_store::imports::Service>,
    panel: Panel,
    wake: Option<Wake>,
    pub pending: Option<Location>,
    opening: Option<mpsc::Receiver<Result<shared::Opened, String>>>,
}

impl Places {
    pub fn set_wake(&mut self, wake: Wake) {
        self.wake = Some(wake.clone());
        self.panel.set_wake(wake);
    }

    fn active(&self) -> Result<Option<Location>, String> {
        self.connection.as_ref().map(Attached::location).transpose()
    }

    fn cancel(&mut self) {
        self.pending = None;
        self.opening = None;
    }

    fn next(&mut self, location: Location) -> Result<Option<shared::Opened>, String> {
        if let Some(rx) = &self.opening {
            return match rx.try_recv() {
                Ok(result) => result.map(Some),
                Err(mpsc::TryRecvError::Empty) => Ok(None),
                Err(_) => Err("Opening the listening library stopped".into()),
            };
        }
        let base = self.base.clone().ok_or("This library is file-only")?;
        let previous = self.connection.clone();
        let wake = self.wake.clone();
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("listening-library".into())
            .spawn(move || {
                let result = shared::open(&base, previous.as_ref(), Some(location));
                let _ = tx.send(result);
                if let Some(wake) = wake {
                    wake();
                }
            })
            .map_err(|e| e.to_string())?;
        self.opening = Some(rx);
        Ok(None)
    }
}

impl Desktop {
    pub(super) fn poll_places(&mut self, state: &mut RedshankSurfaceState) {
        if self.places.base.is_none() {
            return;
        }
        self.places.panel.poll();
        if let Err(reason) = self.drive_places(state) {
            self.places.cancel();
            state.notice = Some(reason);
        }
        state.places = Some(self.places.panel.model().clone());
    }

    fn drive_places(&mut self, state: &mut RedshankSurfaceState) -> Result<(), String> {
        if let Some(request) = state.place_request.take() {
            let active = self.places.active()?;
            match request {
                PlaceRequest::Show => {
                    let focus = active
                        .and_then(|_| self.session.selected.as_ref())
                        .map(listening_records::item_node);
                    self.places.panel.open(
                        shared::APP,
                        shared::declaration(),
                        Resident::configured().endpoint,
                        shared::WORKSPACE,
                        active,
                        focus,
                    );
                },
                PlaceRequest::Act(action) => match self.places.panel.act(action) {
                    Some(Event::Close) => self.places.cancel(),
                    Some(Event::Open(location)) => {
                        if Some(location) == active {
                            self.places.cancel();
                            self.places.panel.act(Action::Close);
                            return Ok(());
                        }
                        self.can_leave(state)?;
                        self.places.cancel();
                        self.places.pending = Some(location);
                        if self.runtime.snapshot().state == PlaybackState::Playing {
                            self.send(PlaybackCommand::Pause)?;
                            return Ok(());
                        }
                    },
                    None => self.places.cancel(),
                },
            }
        }
        let Some(location) = self.places.pending else {
            return Ok(());
        };
        if self.persistence.in_flight.is_some() {
            return Ok(());
        }
        self.can_leave(state)?;
        if self.runtime.snapshot().state == PlaybackState::Playing {
            return Err("Pause listening before changing library".into());
        }
        self.others.flush()?;
        let Some(opened) = self.places.next(location)? else {
            return Ok(());
        };
        self.install_library(state, opened, location)
    }

    fn can_leave(&self, state: &RedshankSurfaceState) -> Result<(), String> {
        let current = &self.persistence;
        if self.closing
            || self.recovery.exit_requested
            || self.recovery.close_requested
            || self.scenario_busy()
            || self.saved_draft.is_some()
            || self.voice_session.is_some()
            || self.voice_save_revision.is_some()
            || state.text_capture.is_some()
            || state.editing_note.is_some()
        {
            return Err(
                "Finish the current note, download or save before changing library.".into(),
            );
        }
        if current.revision != current.durable || current.failed && current.recovery_error.is_none()
        {
            return Err("The current listening library has unsaved changes.".into());
        }
        Ok(())
    }

    fn install_library(
        &mut self,
        state: &mut RedshankSurfaceState,
        opened: shared::Opened,
        location: Location,
    ) -> Result<(), String> {
        if opened.connection.location()? != location {
            return Err("The requested listening Mere changed".into());
        }
        let mut others = shared::Others::of(opened.store.clone());
        if let Some(wake) = self.places.wake.clone() {
            others.watch(wake)?;
        }
        opened.connection.remember_workspace(shared::WORKSPACE)?;
        self.persistence.finish();
        self.persistence = Persistence::start(opened.store);
        self.others = others;
        self.places.connection = Some(opened.connection);
        self.places.cancel();
        self.places.panel.act(Action::Close);
        self.data_root = opened.directory;
        self.voice_capture = LocalVoiceCapture::new(&self.data_root);
        self.runtime = PlaybackRuntime::start_with_blobs(
            self.fetch.clone(),
            self.places.connection.clone().map(shared::imports::reader),
        );
        if let Some(wake) = self.places.wake.clone() {
            self.runtime.set_wake(wake);
        }
        self.session = Session::new(opened.model);
        self.span_stop_ms = None;
        self.projected_item = None;
        self.feed_failures.clear();
        self.voice_removals.clear();
        self.cache_removals.clear();
        self.ducked = false;
        self.recovery = Default::default();
        self.last_progress = Instant::now();
        let layout = state.layout;
        let voice = state.compact.voice_capture_available;
        *state = Default::default();
        state.layout = layout;
        state.compact.voice_capture_available = voice;
        let model = &self.session.model;
        let selected = model
            .selected_item
            .clone()
            .filter(|id| model.library.contains_key(id))
            .or_else(|| model.queue.first().cloned());
        if let Some(id) = selected {
            if let Err(error) = self.select(id) {
                state.notice = Some(error);
            }
        }
        for command in [
            PlaybackCommand::SetRate(self.session.model.settings.playback_rate_percent),
            PlaybackCommand::SetVolume(self.session.model.settings.volume_percent),
        ] {
            if let Err(error) = self.send(command) {
                state.notice = Some(error);
            }
        }
        self.project(state, &self.runtime.snapshot());
        state.place = state.opening_place();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance_tests::launch;
    use taproot::Selector;

    #[test]
    fn listening_meres_control_survives_both_layouts() {
        let dir = tempfile::tempdir().unwrap();
        let mut host = launch(
            &dir.path().join("appearance.json"),
            &dir.path().join("themes.json"),
        );
        for (layout, width) in [(Layout::Dock, 420.0), (Layout::Rail, 1180.0)] {
            host.update(|s| {
                s.surface.layout = layout;
                s.surface.places = Some(Default::default());
            });
            host.layout_at(width, 860.0);
            assert!(
                host.click_on(
                    &Selector::role("button")
                        .with_attr("aria-label", "View or change listening library")
                )
            );
            host.update(|s| {
                assert!(matches!(
                    s.surface.place_request.take(),
                    Some(redshank_surfaces::PlaceRequest::Show)
                ));
                let m = s.surface.places.as_mut().unwrap();
                m.shown = true;
                m.choices = vec!["Listening · open".into(), "Rehearsal".into()];
                m.browsing = Some(0);
            });
            host.layout_at(width, 860.0);
            host.with_dom(|dom| {
                assert_eq!(
                    taproot::matching_classes(dom, &Selector::class("mere-places")).len(),
                    1
                )
            });
            if let Some(dir) = std::env::var_os("MUSIC_PLACES_CAPTURES") {
                let capture = host.capture_portable().unwrap();
                std::fs::write(
                    std::path::Path::new(&dir).join(format!("redshank-{width}.postcard")),
                    postcard::to_allocvec(&capture).unwrap(),
                )
                .unwrap();
            }
        }
    }

    #[test]
    fn changing_listening_library_does_not_skip_an_active_worker_or_draft() {
        let root = tempfile::tempdir().unwrap();
        let mut app = crate::tests::desktop(root.path());
        let state = RedshankSurfaceState::default();
        assert!(app.can_leave(&state).is_ok());
        app.cache_pending = Some(ItemId("item".into()));
        assert!(app.can_leave(&state).is_err());
        app.cache_pending = None;
        app.voice_save_revision = Some(1);
        assert!(app.can_leave(&state).is_err());
        app.voice_save_revision = None;
        app.persistence.changed();
        assert!(app.can_leave(&state).is_err());
        assert_eq!(app.data_root, root.path());
    }
}
