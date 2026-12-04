// Copyright 2026 Mark Alan Boykin
// SPDX-License-Identifier: MPL-2.0
use super::*;
use armillary::RequestId;
use hocket_model::{PhraseId, SessionId, TrackId};
use std::sync::{Barrier, atomic::AtomicUsize};
use std::time::Duration;

#[test]
fn settings_default_to_full_and_resolve_relative_to_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stems.json");
    assert!(
        StemSettings::read(&path)
            .unwrap_err()
            .contains(path.to_str().unwrap())
    );
    std::fs::write(
        &path,
        r#"{"checkpoint":"model.ckpt","config":"config.yaml"}"#,
    )
    .unwrap();
    let s = StemSettings::read(&path).unwrap();
    assert_eq!(s.precision, Precision::Full);
    assert_eq!(s.paths.config, dir.path().join("config.yaml"));
}

struct FakeModel(Arc<Barrier>);
impl StemModel for FakeModel {
    fn separate_mono(
        &self,
        samples: &[f32],
        rate: u32,
        progress: &dyn Fn(f32),
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<Stem>, StemsError> {
        progress(0.5);
        self.0.wait();
        if cancel() {
            return Err(StemsError::Cancelled);
        }
        Ok(vec![Stem {
            name: "vocals".into(),
            samples: samples.to_vec(),
            sample_rate: rate,
        }])
    }
}

#[test]
fn actor_emits_correlated_progress_reuses_weights_and_handles_mid_run_cancellation() {
    let loads = Arc::new(AtomicUsize::new(0));
    let barrier = Arc::new(Barrier::new(2));
    let (worker, replies) = spawn_with(Arc::new(|| {}), {
        let loads = loads.clone();
        let barrier = barrier.clone();
        move |_| {
            loads.fetch_add(1, Ordering::Relaxed);
            Ok(FakeModel(barrier.clone()))
        }
    });
    let scope = ProjectScope {
        generation: 2,
        session: SessionId::new(),
    };
    let source = StemSource {
        track: TrackId::new(),
        layer_index: 0,
        phrase: PhraseId::new(),
    };
    for n in 0..3 {
        let cancel = Arc::new(AtomicBool::new(false));
        let settings = StemSettings {
            paths: ModelPaths {
                config: "model.yaml".into(),
                checkpoint: "model.ckpt".into(),
            },
            precision: if n == 2 {
                Precision::Half
            } else {
                Precision::Full
            },
        };
        let request = RequestId(n);
        assert!(worker.command(StemRequest {
            scope,
            command: Correlated::new(
                request,
                Separate {
                    source,
                    samples: vec![0.25],
                    sample_rate: 48_000,
                    settings,
                    cancel: cancel.clone()
                }
            )
        }));
        let next = || {
            let reply = replies.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(reply.scope, scope);
            assert_eq!(reply.update.request, request);
            reply.update.value
        };
        assert!(matches!(next(), StemUpdate::Progress(0.5)));
        if n == 1 {
            cancel.store(true, Ordering::Release);
        }
        barrier.wait();
        match (n, next()) {
            (1, StemUpdate::Cancelled) => {},
            (
                0 | 2,
                StemUpdate::Separated {
                    source: actual,
                    stems,
                },
            ) => {
                assert_eq!(source, actual);
                assert_eq!(stems, [("vocals".to_owned(), vec![0.25], 48_000)]);
            },
            _ => panic!("unexpected worker reply"),
        }
    }
    assert_eq!(loads.load(Ordering::Relaxed), 2);
}
