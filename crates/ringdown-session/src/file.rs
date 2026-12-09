//! The per-machine settings file (G5): one path, read once, atomic writes.
use ringdown_model::Settings;
use std::io::Write;
use std::path::{Path, PathBuf};

/// `<config dir>/merely/ringdown/settings.json`, the one place both hosts
/// read. `None` when the platform reports no configuration directory.
pub fn settings_path() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|dirs| {
        dirs.config_dir()
            .join("merely")
            .join("ringdown")
            .join("settings.json")
    })
}

pub(crate) struct SettingsFile {
    pub path: PathBuf,
    /// The file was there (or has been written) this session.
    pub exists: bool,
    /// The file exists but could not be admitted. Nothing is written over it.
    pub read_problem: Option<String>,
    pub write_problem: Option<String>,
}
impl SettingsFile {
    /// Read and validate. A missing file is defaults; an unreadable or
    /// invalid one is defaults in memory and a standing problem.
    pub fn open(path: PathBuf) -> (Self, Settings) {
        let mut file = Self {
            path,
            exists: false,
            read_problem: None,
            write_problem: None,
        };
        let settings = match std::fs::read(&file.path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Settings::default(),
            Err(error) => {
                file.exists = true;
                file.read_problem = Some(format!(
                    "Ringdown settings could not be read ({error}); changes are not saved"
                ));
                Settings::default()
            },
            Ok(bytes) => {
                file.exists = true;
                match decode(&bytes) {
                    Ok(settings) => settings,
                    Err(error) => {
                        file.read_problem = Some(format!(
                            "Ringdown settings at {} were refused ({error}); changes are not saved",
                            file.path.display()
                        ));
                        Settings::default()
                    },
                }
            },
        };
        (file, settings)
    }
    pub fn problem(&self) -> Option<String> {
        self.read_problem
            .clone()
            .or_else(|| self.write_problem.clone())
    }
    /// Write the whole file: temp file beside it, flushed, then renamed over.
    pub fn save(&mut self, settings: &Settings) {
        if self.read_problem.is_some() {
            return;
        }
        self.write_problem = write_atomic(&self.path, settings)
            .err()
            .map(|error| format!("Ringdown settings were not saved: {error}"));
        if self.write_problem.is_none() {
            self.exists = true;
        }
    }
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Settings, String> {
    let settings: Settings = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    settings.validate().map_err(|error| error.to_string())?;
    Ok(settings)
}

/// Temp file beside `path`, flushed, then renamed over it.
pub(crate) fn write_atomic(path: &Path, value: &impl serde::Serialize) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", path.display()))?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    let name = path
        .file_name()
        .map_or("settings.json".into(), |name| name.to_string_lossy());
    let temp = parent.join(format!(".{name}.tmp"));
    let result = (|| {
        let mut file = std::fs::File::create(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        std::fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result.map_err(|error| error.to_string())
}
