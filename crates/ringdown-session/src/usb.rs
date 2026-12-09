// SPDX-License-Identifier: MPL-2.0
//! The guitar's USB disk (GUI plan R5): find the `HYVIBE` volume, list
//! `/Drums/*.mid`, and write a pattern file only on an explicit click.
//!
//! Rules (G7): a file Ringdown did not write is locked, known by the
//! manifest of names and SHA-256 hashes it keeps in settings. A locked target
//! is refused; an unlocked one is replaced only after the player confirms.
//! Writes go to a temporary name, are renamed into place, read back and
//! compared before the manifest records them. Nothing is ever deleted, and no
//! folder other than `/Drums` is touched.
use ringdown_model::{DrumFile, WrittenFile};
use sha2::{Digest as _, Sha256};
use std::io;
use std::path::{Path, PathBuf};

/// The volume's label and its pattern folder.
pub const LABEL: &str = "HYVIBE";
pub const DRUMS: &str = "Drums";

/// The file operations a write needs, so a test can stand in for the disk.
pub(crate) trait Disk {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
    /// Create a new file (refusing an existing one), write and flush it.
    fn create(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
}

pub(crate) struct StdDisk;
impl Disk for StdDisk {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }
    fn create(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        use io::Write as _;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        file.write_all(bytes)?;
        file.sync_all()
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        std::fs::rename(from, to)
    }
}

pub(crate) fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Where a mounted guitar may be, in order. The override, when set, is the
/// only candidate. Windows has no label lookup yet: it needs the override.
pub(crate) fn candidates(over: Option<&Path>) -> Vec<PathBuf> {
    if let Some(path) = over {
        return vec![path.to_path_buf()];
    }
    let mut paths = Vec::new();
    if cfg!(target_os = "macos") {
        paths.push(Path::new("/Volumes").join(LABEL));
    } else if cfg!(target_os = "linux") {
        if let Some(user) = std::env::var_os("USER") {
            paths.push(Path::new("/media").join(&user).join(LABEL));
            paths.push(Path::new("/run/media").join(&user).join(LABEL));
        }
    }
    paths
}

/// The first candidate that is a directory.
pub(crate) fn find_volume(over: Option<&Path>) -> Option<PathBuf> {
    candidates(over).into_iter().find(|path| path.is_dir())
}

/// `/Drums/*.mid` in name order. `locked` unless name and hash match a file
/// Ringdown wrote.
///
/// # Errors
/// The folder cannot be read.
pub(crate) fn list(drums: &Path, written: &[WrittenFile]) -> io::Result<Vec<DrumFile>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(drums)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !entry.file_type()?.is_file() || !is_midi(&name) {
            continue;
        }
        let bytes = std::fs::read(entry.path())?;
        let hash = sha256(&bytes);
        let locked = !written
            .iter()
            .any(|file| file.name == name && file.sha256 == hash);
        files.push(DrumFile {
            name,
            bytes: bytes.len() as u64,
            locked,
        });
    }
    files.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(files)
}

fn is_midi(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mid"))
}

/// The guitar's `NN-Name.mid` form: the number and the name part.
fn split(file: &str) -> Option<(u32, &str)> {
    let stem = file.get(..file.len().checked_sub(4)?)?;
    if !is_midi(file) {
        return None;
    }
    let (number, name) = stem.split_once('-')?;
    (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
        .then(|| number.parse().ok().map(|n| (n, name)))
        .flatten()
}

/// A file name part the guitar's list can show: letters, digits, `_` and
/// `-`; spaces become `_`. Empty after cleaning is refused.
pub(crate) fn clean_name(name: &str) -> Result<String, String> {
    let cleaned: String = name
        .trim()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('_'),
            c if c.is_ascii_alphanumeric() || c == '_' || c == '-' => Some(c),
            _ => None,
        })
        .take(40)
        .collect();
    if cleaned.is_empty() {
        return Err("Name the pattern with letters or digits".into());
    }
    Ok(cleaned)
}

/// Where a pattern named `name` goes: the existing file with that name part,
/// or a new `NN-name.mid` with `NN` one past the highest number present.
pub(crate) enum Target {
    Existing(DrumFile),
    New(String),
}
/// # Errors
/// No number is free past the highest one on the volume.
pub(crate) fn target(files: &[DrumFile], name: &str) -> Result<Target, String> {
    if let Some(file) = files
        .iter()
        .find(|file| split(&file.name).is_some_and(|(_, part)| part.eq_ignore_ascii_case(name)))
    {
        return Ok(Target::Existing(file.clone()));
    }
    let highest = files
        .iter()
        .filter_map(|file| split(&file.name).map(|(number, _)| number))
        .max();
    let next = match highest {
        None => 1,
        Some(highest) => highest.checked_add(1).ok_or_else(|| {
            format!(
                "No file number is free after {highest} in {DRUMS}; rename that file on the \
                 guitar's disk to send a new pattern. Nothing was written"
            )
        })?,
    };
    Ok(Target::New(format!("{next:02}-{name}.mid")))
}

/// Write `bytes` as `drums/name`: temp file, rename, read back, compare.
/// Returns the manifest entry to record; on a mismatch the file stays where
/// it is (nothing is deleted) and nothing is recorded.
///
/// # Errors
/// Any step failed, in words for the Patterns screen.
pub(crate) fn write(
    disk: &dyn Disk,
    drums: &Path,
    name: &str,
    bytes: &[u8],
) -> Result<WrittenFile, String> {
    let temp = drums.join(format!(".ringdown-{name}.tmp"));
    let path = drums.join(name);
    disk.create(&temp, bytes)
        .map_err(|error| format!("Could not write {name}: {error}"))?;
    disk.rename(&temp, &path)
        .map_err(|error| format!("Could not move {name} into place: {error}"))?;
    let back = disk
        .read(&path)
        .map_err(|error| format!("Could not read {name} back: {error}"))?;
    let expected = sha256(bytes);
    if sha256(&back) != expected {
        return Err(format!(
            "{name} read back differently from what was written; it is left as found and not recorded"
        ));
    }
    Ok(WrittenFile {
        name: name.into(),
        sha256: expected,
    })
}
