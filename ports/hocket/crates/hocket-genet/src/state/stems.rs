use super::AppState;
use crate::stems_io::{Separate, StemReply, StemRequest, StemSettings, StemUpdate};
use hocket_app::{Ticket, Update};
use std::sync::{Arc, atomic::AtomicBool};

impl AppState {
    pub(super) fn start_stems(
        &self,
        ticket: Ticket,
        source: hocket_recorder::StemSource,
        samples: Vec<f32>,
        sample_rate: u32,
        cancel: Arc<AtomicBool>,
    ) -> Result<(), String> {
        let settings = StemSettings::read(&self.stems_path)?;
        let command = Separate {
            source,
            samples,
            sample_rate,
            settings,
            cancel,
        };
        if self.stems_worker.command(StemRequest { ticket, command }) {
            Ok(())
        } else {
            Err("stem worker stopped".into())
        }
    }

    pub(crate) fn apply_stem_reply(&mut self, reply: StemReply) {
        let update = match reply.update {
            StemUpdate::Progress(value) => Update::StemProgress(value),
            StemUpdate::Separated { stems, .. } => Update::Separated(stems),
            StemUpdate::Cancelled => Update::Cancelled,
            StemUpdate::Failed(reason) => Update::Failed(reason),
        };
        self.app.apply(reply.ticket.reply(update));
    }
}

#[cfg(test)]
mod tests {
    use super::super::AppState;
    use super::*;
    use crate::state::project_correlation_tests::fixture;
    use hocket_project::media::MediaStore;
    use std::path::PathBuf;
    use std::time::Duration;

    fn settings(state: &mut AppState) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        state.stems_path = dir.path().join("stems.json");
        std::fs::write(
            &state.stems_path,
            r#"{"checkpoint":"model.ckpt","config":"model.yaml"}"#,
        )
        .unwrap();
        dir
    }

    #[test]
    fn missing_settings_names_path_and_no_armed_track_submits_nothing() {
        let (mut state, _) = fixture();
        let dir = settings(&mut state);
        let (spy, requests) = armillary::spawn(Arc::new(|| {}), |rx, tx| {
            for req in rx {
                tx.emit(req);
            }
        });
        state.stems_worker = spy;
        state.app.separate_stems();
        state.dispatch_requests();
        assert!(state.app.project_status_label().contains("arm a track"));
        state.app.recorder.session.tracks[0].armed = true;
        let track = state.app.recorder.session.tracks[0].id;
        state
            .app
            .recorder
            .append_imported_audio(track, &[0.25; 128], 48000, 0)
            .unwrap();
        std::fs::remove_file(&state.stems_path).unwrap();
        state.app.separate_stems();
        state.dispatch_requests();
        assert!(
            state
                .app
                .project_status_label()
                .contains(dir.path().join("stems.json").to_str().unwrap())
        );
        assert!(state.app.stems_fraction().is_none());
        assert!(requests.try_recv().is_err());
    }

    #[test]
    fn duplicate_start_cancel_and_replaced_session_cannot_commit_a_late_result() {
        let (mut state, _) = fixture();
        let _dir = settings(&mut state);
        let (worker, requests) = armillary::spawn(Arc::new(|| {}), |rx, tx| {
            for req in rx {
                tx.emit(req);
            }
        });
        state.stems_worker = worker;
        let track = state.app.recorder.session.tracks[0].id;
        state.app.recorder.session.tracks[0].armed = true;
        state
            .app
            .recorder
            .append_imported_audio(track, &[0.5], 48_000, 0)
            .unwrap();
        let initial_head = state.app.recorder.history.head;
        for attempt in 0..3 {
            state.app.separate_stems();
            state.dispatch_requests();
            let request = requests.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(request.command.samples, [0.5]);
            state.app.separate_stems();
            state.dispatch_requests();
            assert!(requests.try_recv().is_err());
            let reply = |value| StemReply {
                ticket: request.ticket,
                update: value,
            };
            state.apply_stem_reply(reply(StemUpdate::Progress(0.5)));
            assert_eq!(state.app.stems_fraction(), Some(0.5));
            if attempt == 0 {
                state.app.cancel_stems();
            } else if attempt == 1 {
                state.app.identity_changed();
            }
            state.apply_stem_reply(reply(StemUpdate::Separated {
                source: request.command.source,
                stems: vec![("vocals".into(), vec![0.2], 44_100)],
            }));
            state.tick();
            assert!(state.app.stems_fraction().is_none());
            if attempt < 2 {
                assert_eq!(initial_head, state.app.recorder.history.head);
            }
        }
        assert!(
            state
                .app
                .project_status_label()
                .contains("1 stem track added")
        );
        assert!(state.app.recorder.session.track(track).unwrap().layers[0].muted);
    }

    #[test]
    #[ignore = "requires model.ckpt and config.yaml in AUDIO_STEMS_MODEL_DIR"]
    fn supplied_model_splits_the_armed_layer_through_the_desktop_worker() {
        let dir = PathBuf::from(std::env::var_os("AUDIO_STEMS_MODEL_DIR").unwrap())
            .canonicalize()
            .unwrap();
        let (mut state, _) = fixture();
        let _settings = settings(&mut state);
        std::fs::write(
            &state.stems_path,
            serde_json::json!({
                "checkpoint": dir.join("model.ckpt"),
                "config": dir.join("config.yaml")
            })
            .to_string(),
        )
        .unwrap();
        let (worker, replies) = crate::stems_io::spawn_stems_worker(Arc::new(|| {}));
        state.stems_worker = worker;
        let source_track = state.app.recorder.session.tracks[0].id;
        state.app.recorder.session.tracks[0].armed = true;
        let samples: Vec<_> = (0..4096).map(|i| (i as f32 * 0.1).sin() * 0.5).collect();
        state
            .app
            .recorder
            .append_imported_audio(source_track, &samples, 8000, 0)
            .unwrap();
        let original_tracks = state.app.recorder.session.tracks.len();
        state.app.separate_stems();
        state.dispatch_requests();
        assert!(
            state.app.stems_fraction().is_some(),
            "{}",
            state.app.project_status_label()
        );
        while state.app.stems_fraction().is_some() {
            state.apply_stem_reply(replies.recv_timeout(Duration::from_secs(300)).unwrap());
            state.tick();
        }
        let tracks = &state.app.recorder.session.tracks;
        assert!(
            tracks.len() > original_tracks,
            "{}",
            state.app.project_status_label()
        );
        assert!(tracks[0].layers[0].muted);
        for track in &tracks[original_tracks..] {
            assert_eq!(track.layers.len(), 1);
            let source = state.app.recorder.newest_layer_source(track.id).unwrap();
            let media = &state.app.recorder.session.phrases[&source.phrase].media;
            let buffer = state.app.recorder.store.get(media).unwrap();
            let expected = samples.len() as f64 / 8000.0 * buffer.sample_rate as f64;
            assert!((buffer.samples.len() as f64 - expected).abs() <= 1.0);
            assert!(buffer.samples.iter().all(|v| v.is_finite()));
        }
    }
}
