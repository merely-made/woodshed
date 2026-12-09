//! The per-machine settings file (G5): one path both hosts read, merged
//! before every save, written atomically.
//!
//! Each save reads the file again. If another host changed it since this one
//! last read or wrote it, this host's change is applied onto the fresh file
//! ([`Settings::merged`]) and the session adopts the result. A file written
//! by a newer Ringdown is read as far as this build understands it and never
//! written; a file this build refuses is never written either.
use ringdown_model::Settings;
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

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
    /// The file exists but cannot be written: refused, unreadable, or from a
    /// newer Ringdown. Nothing is written over it.
    pub read_problem: Option<String>,
    pub write_problem: Option<String>,
    /// The settings as this host last read or wrote them: what a save
    /// compares the fresh file with, and its own copy against.
    base: Settings,
}

/// What reading the file found.
enum Read {
    Missing,
    Current(Settings),
    /// From a newer Ringdown: what this build could take from it.
    Newer(u64, Settings),
    Problem(String),
}

fn read(path: &Path) -> Read {
    let bytes = match std::fs::read(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Read::Missing,
        Err(error) => return Read::Problem(format!("could not be read ({error})")),
        Ok(bytes) => bytes,
    };
    let version = serde_json::from_slice::<Value>(&bytes)
        .ok()
        .and_then(|value| value.get("version").and_then(Value::as_u64));
    match version {
        Some(version) if version > u64::from(Settings::VERSION) => {
            let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            Read::Newer(version, crate::newer::decode(&value))
        },
        _ => match decode(&bytes) {
            Ok(settings) => Read::Current(settings),
            Err(error) => Read::Problem(format!("were refused ({error})")),
        },
    }
}

impl SettingsFile {
    /// Read and validate. A missing file is defaults; an unreadable or
    /// refused one is defaults in memory and a standing problem; a newer one
    /// is what this build can read of it, read-only.
    pub fn open(path: PathBuf) -> (Self, Settings) {
        let mut file = Self {
            path,
            exists: true,
            read_problem: None,
            write_problem: None,
            base: Settings::default(),
        };
        let settings = match read(&file.path) {
            Read::Missing => {
                file.exists = false;
                Settings::default()
            },
            Read::Current(settings) => settings,
            Read::Newer(version, settings) => {
                file.read_problem = Some(file.newer(version));
                settings
            },
            Read::Problem(problem) => {
                file.read_problem = Some(format!(
                    "Ringdown settings at {} {problem}; changes are not saved",
                    file.path.display()
                ));
                Settings::default()
            },
        };
        file.base = settings.clone();
        (file, settings)
    }
    fn newer(&self, version: u64) -> String {
        format!(
            "Ringdown settings at {} are version {version}, newer than this build \
             (version {}); running on what it can read, and changes are not saved",
            self.path.display(),
            Settings::VERSION
        )
    }
    pub fn problem(&self) -> Option<String> {
        self.read_problem
            .clone()
            .or_else(|| self.write_problem.clone())
    }
    /// Save `settings` over whatever the file holds now: read it again, merge
    /// this host's change in if another host changed it, write atomically.
    /// Returns the settings now on disk when they differ from `settings`
    /// (the other host's edits), for the session to adopt.
    pub fn save(&mut self, settings: &Settings) -> Option<Settings> {
        if self.read_problem.is_some() {
            return None;
        }
        let merged = match read(&self.path) {
            Read::Missing => settings.clone(),
            Read::Current(fresh) if fresh == self.base => settings.clone(),
            Read::Current(fresh) => {
                let merged = Settings::merged(&self.base, settings, &fresh);
                if let Err(error) = merged.validate() {
                    self.write_problem = Some(format!(
                        "Ringdown settings were not saved: another Ringdown changed them and \
                         the two changes conflict ({error})"
                    ));
                    return None;
                }
                merged
            },
            Read::Newer(version, _) => {
                self.read_problem = Some(self.newer(version));
                return None;
            },
            Read::Problem(problem) => {
                self.write_problem = Some(format!(
                    "Ringdown settings were not saved: the file now {problem}"
                ));
                return None;
            },
        };
        self.write_problem = write_atomic(&self.path, &merged)
            .err()
            .map(|error| format!("Ringdown settings were not saved: {error}"));
        if self.write_problem.is_some() {
            return None;
        }
        self.exists = true;
        self.base = merged.clone();
        (merged != *settings).then_some(merged)
    }
}

/// A file this build writes: an older version is upgraded, then validated.
pub(crate) fn decode(bytes: &[u8]) -> Result<Settings, String> {
    let mut settings: Settings =
        serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    settings.upgrade();
    settings.validate().map_err(|error| error.to_string())?;
    Ok(settings)
}

/// Temp file beside `path` under a name no other writer uses (process id
/// and a counter), flushed, then renamed over it.
pub(crate) fn write_atomic(path: &Path, value: &impl serde::Serialize) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", path.display()))?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    let temp = temp_path(path);
    let result = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        std::fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result.map_err(|error| error.to_string())
}

/// `.<name>.<pid>.<n>.tmp` in the same directory as `path`.
pub(crate) fn temp_path(path: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .map_or("settings.json".into(), |name| name.to_string_lossy());
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(".{name}.{}.{n}.tmp", std::process::id()))
}
