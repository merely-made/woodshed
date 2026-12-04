// Copyright 2026 Mark Alan Boykin
// SPDX-License-Identifier: MPL-2.0

use super::*;
use crate::stems_io::{Separate, StemReply, StemRequest, StemSettings, StemUpdate};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(super) enum StemsStatus {
    Idle,
    Running {
        request: RequestId,
        scope: ProjectScope,
        fraction: f32,
        cancel: Arc<AtomicBool>,
    },
}

impl Drop for StemsStatus {
    fn drop(&mut self) {
        if let Self::Running { cancel, .. } = self {
            cancel.store(true, Ordering::Release);
        }
    }
}

impl AppState {
    pub(crate) fn stems_fraction(&self) -> Option<f32> {
        match &self.stems_status {
            StemsStatus::Idle => None,
            StemsStatus::Running { fraction, .. } => Some(*fraction),
        }
    }

    pub(crate) fn cancel_stems(&mut self) {
        if let StemsStatus::Running { cancel, .. } = &self.stems_status {
            cancel.store(true, Ordering::Release);
        }
    }

    pub(crate) fn separate_stems(&mut self) {
        if self.stems_fraction().is_some() {
            return;
        }
        if let Err(e) = self.submit_stems() {
            self.project_status = ProjectStatus::Error(e);
        }
    }

    fn submit_stems(&mut self) -> Result<(), String> {
        let settings = StemSettings::read(&self.stems_path)?;
        if self.is_recording() {
            return Err("stop recording before separating stems".into());
        }
        let track = self.armed_index().ok_or("arm a track to separate stems")?;
        let source = self
            .recorder
            .newest_layer_source(self.recorder.session.tracks[track].id)
            .ok_or("the armed track has no available layer to separate")?;
        let media = self
            .recorder
            .session
            .phrases
            .get(&source.phrase)
            .and_then(|phrase| self.recorder.store.get(&phrase.media))
            .ok_or("the source layer's audio is missing")?;
        let cancel = Arc::new(AtomicBool::new(false));
        let scope = self.project_scope();
        let request = self.project_requests.issue();
        let command = Separate {
            source,
            samples: media.samples.clone(),
            sample_rate: media.sample_rate,
            settings,
            cancel: cancel.clone(),
        };
        if !self.stems_worker.command(StemRequest {
            scope,
            command: Correlated::new(request, command),
        }) {
            return Err("stem worker stopped".into());
        }
        self.stems_status = StemsStatus::Running {
            request,
            scope,
            fraction: 0.0,
            cancel,
        };
        Ok(())
    }

    pub(crate) fn apply_stem_reply(&mut self, reply: StemReply) {
        let current_scope = self.project_scope();
        let StemsStatus::Running {
            request,
            scope,
            fraction,
            cancel,
        } = &mut self.stems_status
        else {
            return;
        };
        if *request != reply.update.request || *scope != reply.scope {
            return;
        }
        if let StemUpdate::Progress(value) = reply.update.value {
            if reply.scope == current_scope && value.is_finite() {
                *fraction = value.clamp(0.0, 1.0);
            }
            return;
        }
        let cancelled = cancel.load(Ordering::Acquire);
        self.stems_status = StemsStatus::Idle;
        if current_scope != reply.scope {
            return;
        }
        self.project_status = match reply.update.value {
            _ if cancelled => ProjectStatus::StemNotice("stem separation cancelled".into()),
            StemUpdate::Cancelled => ProjectStatus::StemNotice("stem separation cancelled".into()),
            StemUpdate::Failed(error) => ProjectStatus::Error(error),
            StemUpdate::Separated { source, stems } => {
                match self.recorder.append_stem_tracks_with_audio(
                    source,
                    &stems,
                    Self::now_ms(),
                    &mut self.audio,
                ) {
                    Ok(ids) => ProjectStatus::StemNotice(format!(
                        "{} stem {} added; the source layer is muted",
                        ids.len(),
                        if ids.len() == 1 { "track" } else { "tracks" }
                    )),
                    Err(error) => ProjectStatus::Error(error),
                }
            },
            StemUpdate::Progress(_) => unreachable!(),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::project_correlation_tests::fixture;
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
        state.separate_stems();
        assert!(state.project_status_label().contains("arm a track"));
        std::fs::remove_file(&state.stems_path).unwrap();
        state.separate_stems();
        assert!(
            state
                .project_status_label()
                .contains(dir.path().join("stems.json").to_str().unwrap())
        );
        assert!(state.stems_fraction().is_none());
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
        let track = state.recorder.session.tracks[0].id;
        state.recorder.session.tracks[0].armed = true;
        state
            .recorder
            .append_imported_audio(track, &[0.5], 48_000, 0)
            .unwrap();
        let initial_head = state.recorder.history.head;
        for attempt in 0..3 {
            state.separate_stems();
            let request = requests.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(request.command.value.samples, [0.5]);
            state.separate_stems();
            assert!(requests.try_recv().is_err());
            let reply = |value| StemReply {
                scope: request.scope,
                update: Correlated::new(request.command.request, value),
            };
            state.apply_stem_reply(reply(StemUpdate::Progress(0.5)));
            assert_eq!(state.stems_fraction(), Some(0.5));
            if attempt == 0 {
                state.cancel_stems();
            } else if attempt == 1 {
                state.retire_project_work();
            }
            state.apply_stem_reply(reply(StemUpdate::Separated {
                source: request.command.value.source,
                stems: vec![("vocals".into(), vec![0.2], 44_100)],
            }));
            assert!(state.stems_fraction().is_none());
            if attempt < 2 {
                assert_eq!(initial_head, state.recorder.history.head);
            }
        }
        assert!(state.project_status_label().contains("1 stem track added"));
        assert!(state.recorder.session.track(track).unwrap().layers[0].muted);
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
        let source_track = state.recorder.session.tracks[0].id;
        state.recorder.session.tracks[0].armed = true;
        let samples: Vec<_> = (0..4096).map(|i| (i as f32 * 0.1).sin() * 0.5).collect();
        state
            .recorder
            .append_imported_audio(source_track, &samples, 8000, 0)
            .unwrap();
        let original_tracks = state.recorder.session.tracks.len();
        state.separate_stems();
        assert!(
            state.stems_fraction().is_some(),
            "{}",
            state.project_status_label()
        );
        while state.stems_fraction().is_some() {
            state.apply_stem_reply(replies.recv_timeout(Duration::from_secs(300)).unwrap());
        }
        let tracks = &state.recorder.session.tracks;
        assert!(
            tracks.len() > original_tracks,
            "{}",
            state.project_status_label()
        );
        assert!(tracks[0].layers[0].muted);
        for track in &tracks[original_tracks..] {
            assert_eq!(track.layers.len(), 1);
            let source = state.recorder.newest_layer_source(track.id).unwrap();
            let media = &state.recorder.session.phrases[&source.phrase].media;
            let buffer = state.recorder.store.get(media).unwrap();
            let expected = samples.len() as f64 / 8000.0 * buffer.sample_rate as f64;
            assert!((buffer.samples.len() as f64 - expected).abs() <= 1.0);
            assert!(buffer.samples.iter().all(|v| v.is_finite()));
        }
    }
}
