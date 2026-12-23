#![forbid(unsafe_code)]

mod recovery;

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

#[cfg(not(windows))]
use std::fs::File;

use redshank_model::RedshankModel;

const RETAINED_GENERATIONS: usize = 3;

#[derive(Debug)]
pub enum StoreError {
    Io(io::Error),
    Encode(serde_json::Error),
    NoValidGeneration { paths: Vec<PathBuf> },
}

impl From<io::Error> for StoreError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for StoreError {
    fn from(error: serde_json::Error) -> Self {
        Self::Encode(error)
    }
}

pub trait ModelStore {
    fn load(&self) -> Result<Option<RedshankModel>, StoreError>;
    fn save(&self, model: &RedshankModel) -> Result<(), StoreError>;
}

impl<T: ModelStore + ?Sized> ModelStore for std::sync::Arc<T> {
    fn load(&self) -> Result<Option<RedshankModel>, StoreError> {
        (**self).load()
    }

    fn save(&self, model: &RedshankModel) -> Result<(), StoreError> {
        (**self).save(model)
    }
}

pub struct JsonDirectoryStore {
    root: PathBuf,
    #[cfg(test)]
    fail_before_publish: bool,
}

impl JsonDirectoryStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            #[cfg(test)]
            fail_before_publish: false,
        }
    }

    fn generations(&self) -> Result<Vec<(u64, PathBuf)>, StoreError> {
        let mut generations = Vec::new();
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(generations),
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let Some(number) = generation_number(name, ".json") else {
                continue;
            };
            generations.push((number, path));
        }
        generations.sort_unstable_by_key(|(number, _)| *number);
        Ok(generations)
    }

    fn next_generation(&self) -> Result<u64, StoreError> {
        let entries = match fs::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(1),
            Err(error) => return Err(error.into()),
        };
        let mut latest = 0;
        for entry in entries {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let number = generation_number(&name, ".json")
                .or_else(|| generation_number(&name, ".json.pending"));
            latest = latest.max(number.unwrap_or(0));
        }
        Ok(latest.saturating_add(1))
    }

    fn generation_path(&self, generation: u64) -> PathBuf {
        self.root.join(format!("state-{generation:020}.json"))
    }

    fn load_with_reader(
        &self,
        mut read: impl FnMut(&Path) -> io::Result<Vec<u8>>,
    ) -> Result<Option<RedshankModel>, StoreError> {
        let generations = self.generations()?;
        if generations.is_empty() {
            return Ok(None);
        }
        for (_, path) in generations.iter().rev() {
            let bytes = match read(path) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            if let Ok(model) = serde_json::from_slice(&bytes) {
                return Ok(Some(model));
            }
        }
        Err(StoreError::NoValidGeneration {
            paths: generations.into_iter().map(|(_, path)| path).collect(),
        })
    }

    fn prune_generations(&self) -> Result<(), StoreError> {
        let mut retained = 0;
        let mut removed = false;
        for (_, path) in self.generations()?.into_iter().rev() {
            let bytes = match fs::read(&path) {
                Ok(bytes) => bytes,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            if retained < RETAINED_GENERATIONS
                && serde_json::from_slice::<RedshankModel>(&bytes).is_ok()
            {
                retained += 1;
                continue;
            }
            match fs::remove_file(&path) {
                Ok(()) => removed = true,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {},
                Err(error) => return Err(error.into()),
            }
        }
        if removed {
            sync_directory(&self.root)?;
        }
        Ok(())
    }
}

fn generation_number(name: &str, suffix: &str) -> Option<u64> {
    name.strip_prefix("state-")?
        .strip_suffix(suffix)?
        .parse()
        .ok()
}

impl ModelStore for JsonDirectoryStore {
    fn load(&self) -> Result<Option<RedshankModel>, StoreError> {
        self.load_with_reader(|path| fs::read(path))
    }

    fn save(&self, model: &RedshankModel) -> Result<(), StoreError> {
        self.load()?;
        fs::create_dir_all(&self.root)?;
        let generation = self.next_generation()?;
        let final_path = self.generation_path(generation);
        let pending_path = pending_path(&final_path);
        let encoded = serde_json::to_vec_pretty(model)?;
        let mut pending = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&pending_path)?;
        pending.write_all(&encoded)?;
        pending.sync_all()?;
        drop(pending);

        #[cfg(test)]
        if self.fail_before_publish {
            return Err(StoreError::Io(io::Error::other(
                "injected pre-publish failure",
            )));
        }

        fs::rename(&pending_path, &final_path)?;
        sync_directory(&self.root)?;
        self.prune_generations()
    }
}

fn pending_path(final_path: &Path) -> PathBuf {
    let mut pending = final_path.as_os_str().to_owned();
    pending.push(".pending");
    PathBuf::from(pending)
}

#[cfg(not(windows))]
fn sync_directory(path: &Path) -> Result<(), StoreError> {
    File::open(path)?.sync_all()?;
    Ok(())
}

#[cfg(windows)]
fn sync_directory(_path: &Path) -> Result<(), StoreError> {
    Ok(())
}

#[cfg(test)]
mod tests;
