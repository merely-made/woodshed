use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use domain_store::{
    Attached, DomainUse, Fetches, Kept, OtherDevices, RecordMere, Reload, Resident,
};
use domain_store::{Side, Watch};
use listening_records::{
    DOMAIN, Device, Listening, VOCABULARY, join, only_progress, put_voice, split,
    unshared_progress, voices,
};
use ostiary::declaration::{AppDeclaration, NamePattern};
use redshank_model::RedshankModel;
use redshank_storage::{ModelStore, StoreError};
use serde::{Deserialize, Serialize};

use crate::voice;

pub(crate) const APP: &str = "redshank";
pub(crate) const WORKSPACE: &str = "listening";
use domain_store::choices::Location;
pub(crate) mod imports;
mod media;
const DEVICE_FILE: &str = "device.json";
const PLACE_EVERY: Duration = Duration::from_secs(60);
const LOOK_EVERY: Duration = Duration::from_secs(3);

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DeviceFile {
    #[serde(default)]
    scoped_media: bool,
    mark: String,
    device: Device,
}

struct Local {
    file: DeviceFile,
    later: Option<RedshankModel>,
    written: Option<Instant>,
}

pub struct Shared<M: RecordMere> {
    kept: Kept<M, Listening>,
    data_root: PathBuf,
    path: PathBuf,
    local: Mutex<Local>,
    fetches: Mutex<Fetches>,
}

pub fn declaration() -> AppDeclaration {
    AppDeclaration {
        routes: vec![
            NamePattern::exact("reservoir"),
            NamePattern::exact("mere/listening"),
            NamePattern::prefix("mere/listening/"),
        ],
        ..AppDeclaration::default()
    }
}

pub(crate) struct Opened {
    pub connection: Attached,
    pub directory: PathBuf,
    pub store: Arc<Shared<Attached>>,
    pub model: RedshankModel,
}

fn domain() -> DomainUse<Listening> {
    DomainUse {
        app: APP,
        declaration: declaration(),
        domain: DOMAIN,
        title: "Listening",
        vocabulary: VOCABULARY,
        rules: Listening,
    }
}

pub fn open(
    data_root: &Path,
    previous: Option<&Attached>,
    selected: Option<Location>,
) -> Result<Opened, String> {
    let used = domain();
    let resident = Resident::configured();
    let mere = match (previous, selected) {
        (Some(old), Some(here)) => {
            old.reopen_workspace(&used, resident.endpoint, WORKSPACE, here)?
        },
        (Some(_), None) => return Err("Choose a listening library first".into()),
        (None, selection) => {
            Attached::join_workspace(&used, &resident, None, WORKSPACE, selection)?
        },
    };
    let location = mere.location()?;
    if selected.is_some_and(|target| target != location) {
        return Err("The selected listening library changed".into());
    }
    let directory = location.local_path(data_root.join("personas").join(mere.persona()));
    let store = Arc::new(Shared::open(mere.clone(), &directory, &directory)?);
    store.model()?;
    store.scope_media(location.is_personal().then_some(data_root))?;
    let model = store.model()?;
    Ok(Opened {
        connection: mere,
        directory,
        store,
        model,
    })
}

impl<M: RecordMere> Shared<M> {
    pub fn open(mere: M, data_root: &Path, directory: &Path) -> Result<Self, String> {
        let path = directory.join(DEVICE_FILE);
        let file: DeviceFile = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| format!("{}: {error}", path.display()))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => DeviceFile::default(),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        let kept = Kept::open(mere, Listening, Some(file.mark.as_bytes()))?;
        Ok(Self {
            kept,
            data_root: data_root.into(),
            path,
            local: Mutex::new(Local {
                file,
                later: None,
                written: None,
            }),
            fetches: Mutex::default(),
        })
    }

    pub fn model(&self) -> Result<RedshankModel, String> {
        join(&self.kept.shown(), &self.local().file.device)
    }

    fn local(&self) -> MutexGuard<'_, Local> {
        self.local.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn keep(&self, model: &RedshankModel) -> Result<(), String> {
        let mut local = self.local();
        let shown = self.kept.shown();
        let (records, device) = split(model, &shown)?;
        local.file.device = device;
        local.file.device.progress = unshared_progress(model, &shown)?;
        self.write(&local.file)?;
        let recent = local
            .written
            .is_some_and(|written| written.elapsed() < PLACE_EVERY);
        if recent && only_progress(&shown, &records) {
            local.later = (shown != records).then(|| model.clone());
            return Ok(());
        }
        self.share(&mut local, model)
    }

    fn share(&self, local: &mut Local, model: &RedshankModel) -> Result<(), String> {
        self.kept.save(|records| {
            let (mut next, _) = split(model, records)?;
            for (blob_id, reference) in voices(&next)? {
                let path = voice::LocalVoiceCapture::blob_path(&self.data_root, &blob_id)?;
                if reference.is_none() && path.is_file() {
                    let bytes = std::fs::read(&path)
                        .map_err(|error| format!("{}: {error}", path.display()))?;
                    put_voice(&mut next, &blob_id, self.kept.mere().store(bytes)?)?;
                }
            }
            *records = next;
            Ok(())
        })?;
        local.later = None;
        local.written = Some(Instant::now());
        local.file.device.progress = BTreeMap::new();
        local.file.mark = String::from_utf8_lossy(&self.kept.mark()).into_owned();
        self.write(&local.file)
    }

    fn share_held(&self, every: Duration) -> Result<(), String> {
        let mut local = self.local();
        let due = local.written.is_none_or(|at| at.elapsed() >= every);
        match local.later.clone() {
            Some(model) if due => self.share(&mut local, &model),
            _ => Ok(()),
        }
    }

    fn fetch_voices(&self) -> Result<(), String> {
        let mut missing = Vec::new();
        for (blob_id, reference) in voices(&self.kept.shown())? {
            let path = voice::LocalVoiceCapture::blob_path(&self.data_root, &blob_id)?;
            if let Some(reference) = reference.filter(|_| !path.is_file()) {
                missing.push((blob_id, reference));
            }
        }
        let mut fetches = self
            .fetches
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        fetches.fetch(self.kept.mere(), missing, |blob_id, bytes| {
            voice::keep_blob(&self.data_root, blob_id, &bytes)
        })?;
        Ok(())
    }

    fn write(&self, file: &DeviceFile) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(file).map_err(|error| error.to_string())?;
        replace(&self.path, &bytes).map_err(|error| format!("{}: {error}", self.path.display()))
    }
}

impl<M: RecordMere> ModelStore for Shared<M> {
    fn load(&self) -> Result<Option<RedshankModel>, StoreError> {
        self.model().map(Some).map_err(failed)
    }

    fn save(&self, model: &RedshankModel) -> Result<(), StoreError> {
        self.keep(model).map_err(failed)
    }
}

impl<M: RecordMere> OtherDevices for Shared<M> {
    fn difference(&self) -> Option<String> {
        self.kept.difference()
    }

    fn waiting(&self) -> Result<bool, String> {
        self.share_held(PLACE_EVERY)?;
        self.fetch_voices()?;
        self.kept.waiting()
    }

    fn admit(&self, reload: Reload<'_>) -> Result<(), String> {
        self.share_held(Duration::ZERO)?;
        self.kept.admit(reload)
    }

    fn choose(&self, side: Side, reload: Reload<'_>) -> Result<(), String> {
        self.share_held(Duration::ZERO)?;
        self.kept.choose(side, reload)
    }
}

impl<M: RecordMere> Drop for Shared<M> {
    fn drop(&mut self) {
        if let Err(error) = self.share_held(Duration::ZERO) {
            eprintln!("The last listening position stays on this device for now: {error}");
        }
    }
}

pub trait Library: OtherDevices {
    fn flush(&self) -> Result<(), String>;
    fn library(&self) -> Result<RedshankModel, String>;
}

impl<M: RecordMere> Library for Shared<M> {
    fn flush(&self) -> Result<(), String> {
        self.share_held(Duration::ZERO)
    }
    fn library(&self) -> Result<RedshankModel, String> {
        self.model()
    }
}

#[derive(Clone)]
struct AsOthers(Arc<dyn Library>);

impl OtherDevices for AsOthers {
    fn difference(&self) -> Option<String> {
        self.0.difference()
    }

    fn waiting(&self) -> Result<bool, String> {
        self.0.waiting()
    }

    fn admit(&self, reload: Reload<'_>) -> Result<(), String> {
        self.0.admit(reload)
    }

    fn choose(&self, side: Side, reload: Reload<'_>) -> Result<(), String> {
        self.0.choose(side, reload)
    }
}

#[derive(Default)]
pub struct Others {
    library: Option<Arc<dyn Library>>,
    watch: Option<Watch>,
}

impl Others {
    pub fn flush(&self) -> Result<(), String> {
        self.library
            .as_ref()
            .map_or(Ok(()), |library| library.flush())
    }
    pub fn of(library: Arc<dyn Library>) -> Self {
        Self {
            library: Some(library),
            watch: None,
        }
    }

    pub fn watch(&mut self, wake: Arc<dyn Fn() + Send + Sync>) -> Result<(), String> {
        if let Some(library) = &self.library {
            let others = Arc::new(AsOthers(library.clone()));
            self.watch = Some(Watch::start(others, wake, LOOK_EVERY)?);
        }
        Ok(())
    }

    pub fn shared(&self) -> bool {
        self.library.is_some()
    }

    pub fn arrived(&self) -> bool {
        self.watch.as_ref().is_some_and(Watch::arrived)
    }

    pub fn difference(&self) -> Option<String> {
        self.library.as_ref()?.difference()
    }

    pub fn admit(&self) -> Result<Option<RedshankModel>, String> {
        if let Some(watch) = &self.watch {
            watch.taken();
        }
        self.reload(|library, reload| library.admit(reload))
    }

    pub fn choose(&self, side: Side) -> Result<Option<RedshankModel>, String> {
        self.reload(|library, reload| library.choose(side, reload))
    }

    fn reload(
        &self,
        take: impl FnOnce(&dyn Library, Reload<'_>) -> Result<(), String>,
    ) -> Result<Option<RedshankModel>, String> {
        let Some(library) = &self.library else {
            return Ok(None);
        };
        let mut model = None;
        take(library.as_ref(), &mut || {
            model = Some(library.library()?);
            Ok(())
        })?;
        Ok(model)
    }
}

pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let directory = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(directory)?;
    let mut pending = tempfile::NamedTempFile::new_in(directory)?;
    io::Write::write_all(&mut pending, bytes)?;
    pending.as_file().sync_all()?;
    pending.persist(path)?;
    Ok(())
}

fn failed(reason: String) -> StoreError {
    StoreError::Io(io::Error::other(reason))
}

#[cfg(test)]
mod tests;
