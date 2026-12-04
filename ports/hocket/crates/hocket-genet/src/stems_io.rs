// Copyright 2026 Mark Alan Boykin
// SPDX-License-Identifier: MPL-2.0

//! The model lives on this actor's thread for the lifetime of the selected settings.
use crate::project_io::ProjectScope;
use armillary::{ActorHandle, Correlated, Wake, spawn};
use audio_stems::{ModelPaths, Precision, Separator, Stem, StemsError};
use hocket_recorder::StemSource;
use serde::Deserialize;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::Receiver,
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StemSettings {
    paths: ModelPaths,
    precision: Precision,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "lowercase")]
enum FilePrecision {
    #[default]
    Full,
    Half,
}

#[derive(Deserialize)]
struct SettingsFile {
    checkpoint: PathBuf,
    config: PathBuf,
    #[serde(default)]
    precision: FilePrecision,
}

pub(crate) fn settings_path() -> PathBuf {
    std::env::var_os("HOCKET_STEMS_SETTINGS")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::update::settings_path().with_file_name("stems.json"))
}

impl StemSettings {
    pub(crate) fn read(path: &Path) -> Result<Self, String> {
        let fail = |error: String| format!("stem settings at {}: {error}", path.display());
        let bytes = std::fs::read(path).map_err(|e| fail(e.to_string()))?;
        let file: SettingsFile = serde_json::from_slice(&bytes).map_err(|e| fail(e.to_string()))?;
        let parent = path.parent().unwrap_or(Path::new("."));
        Ok(Self {
            paths: ModelPaths {
                checkpoint: parent.join(file.checkpoint),
                config: parent.join(file.config),
            },
            precision: match file.precision {
                FilePrecision::Full => Precision::Full,
                FilePrecision::Half => Precision::Half,
            },
        })
    }
}

pub(crate) struct Separate {
    pub source: StemSource,
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub settings: StemSettings,
    pub cancel: Arc<AtomicBool>,
}

pub(crate) struct StemRequest {
    pub scope: ProjectScope,
    pub command: Correlated<Separate>,
}
pub(crate) struct StemReply {
    pub scope: ProjectScope,
    pub update: Correlated<StemUpdate>,
}
pub(crate) enum StemUpdate {
    Progress(f32),
    Separated {
        source: StemSource,
        stems: Vec<(String, Vec<f32>, u32)>,
    },
    Failed(String),
    Cancelled,
}

trait StemModel {
    fn separate_mono(
        &self,
        samples: &[f32],
        rate: u32,
        progress: &dyn Fn(f32),
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<Stem>, StemsError>;
}
impl StemModel for Separator {
    fn separate_mono(
        &self,
        samples: &[f32],
        rate: u32,
        progress: &dyn Fn(f32),
        cancel: &dyn Fn() -> bool,
    ) -> Result<Vec<Stem>, StemsError> {
        Separator::separate_mono(self, samples, rate, progress, cancel)
    }
}

pub(crate) fn spawn_stems_worker(wake: Wake) -> (ActorHandle<StemRequest>, Receiver<StemReply>) {
    spawn_with(wake, |s| Separator::load(&s.paths, s.precision))
}

fn spawn_with<M: StemModel + 'static>(
    wake: Wake,
    load: impl Fn(&StemSettings) -> Result<M, StemsError> + Send + 'static,
) -> (ActorHandle<StemRequest>, Receiver<StemReply>) {
    spawn(wake, move |commands, updates| {
        let mut cache = None;
        while let Ok(StemRequest { scope, command }) = commands.recv() {
            let emit = |value| {
                updates.emit(StemReply {
                    scope,
                    update: Correlated::new(command.request, value),
                })
            };
            // A backend panic from a malformed third-party checkpoint should release
            // the model and produce a terminal reply just like a loader error.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run(&command.value, &mut cache, &load, &|f| {
                    emit(StemUpdate::Progress(f))
                })
            }));
            emit(match result {
                Ok(Ok(stems)) => StemUpdate::Separated {
                    source: command.value.source,
                    stems,
                },
                Ok(Err(StemsError::Cancelled)) => StemUpdate::Cancelled,
                Ok(Err(e)) => StemUpdate::Failed(e.to_string()),
                Err(_) => {
                    cache = None;
                    StemUpdate::Failed(
                        "stem model failed to process this checkpoint or audio".into(),
                    )
                },
            });
        }
    })
}

fn run<M: StemModel>(
    request: &Separate,
    cache: &mut Option<(StemSettings, M)>,
    load: &impl Fn(&StemSettings) -> Result<M, StemsError>,
    progress: &dyn Fn(f32),
) -> Result<Vec<(String, Vec<f32>, u32)>, StemsError> {
    let cancelled = || request.cancel.load(Ordering::Acquire);
    if cancelled() {
        return Err(StemsError::Cancelled);
    }
    if cache
        .as_ref()
        .is_none_or(|(key, _)| *key != request.settings)
    {
        *cache = None; // release the previous weights before allocating the next model
        *cache = Some((request.settings.clone(), load(&request.settings)?));
    }
    if cancelled() {
        return Err(StemsError::Cancelled);
    }
    let (_, model) = cache.as_ref().expect("model loaded");
    let stems = model.separate_mono(&request.samples, request.sample_rate, progress, &cancelled)?;
    if cancelled() {
        return Err(StemsError::Cancelled);
    }
    Ok(stems
        .into_iter()
        .map(|s| (s.name, s.samples, s.sample_rate))
        .collect())
}

#[cfg(test)]
mod tests;
