use ringdown_model::{DrumFile, WrittenFile};
use sha2::{Digest as _, Sha256};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const LABEL: &str = "HYVIBE";
pub const DRUMS: &str = "Drums";
/// The guitar cannot open a file whose whole name is longer.
const MAX_FILE_NAME: usize = 25;
/// What is left beside `NN-` and `.mid`.
const MAX_NAME: usize = MAX_FILE_NAME - 7;

pub(crate) trait Disk {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
    fn create(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    fn sync(&self, path: &Path) -> io::Result<()>;
    fn sync_dir(&self, dir: &Path) -> io::Result<()>;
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
    fn sync(&self, path: &Path) -> io::Result<()> {
        // Windows flushes only through a handle that may write.
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)?
            .sync_all()
    }
    #[cfg(unix)]
    fn sync_dir(&self, dir: &Path) -> io::Result<()> {
        std::fs::File::open(dir)?.sync_all()
    }
    #[cfg(not(unix))]
    fn sync_dir(&self, _dir: &Path) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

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

pub(crate) fn find_volume(over: Option<&Path>) -> Option<PathBuf> {
    candidates(over).into_iter().find(|path| path.is_dir())
}

pub(crate) fn list(drums: &Path, written: &[WrittenFile]) -> io::Result<Vec<DrumFile>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(drums)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !entry.file_type()?.is_file() || !is_pattern(&name) {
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

fn is_pattern(name: &str) -> bool {
    !name.starts_with('.') && is_midi(name)
}

fn is_midi(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mid"))
}

fn split(file: &str) -> Option<(u32, &str)> {
    let stem = file.get(..file.len().checked_sub(4)?)?;
    if !is_pattern(file) {
        return None;
    }
    let (number, name) = stem.split_once('-')?;
    (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
        .then(|| number.parse().ok().map(|n| (n, name)))
        .flatten()
}

pub(crate) fn clean_name(name: &str) -> Result<String, String> {
    let cleaned: String = name
        .trim()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('_'),
            c if c.is_ascii_alphanumeric() || c == '_' || c == '-' => Some(c),
            _ => None,
        })
        .take(MAX_NAME)
        .collect();
    if cleaned.is_empty() {
        return Err("Name the pattern with letters or digits".into());
    }
    Ok(cleaned)
}

pub(crate) enum Target {
    Existing(DrumFile),
    New(String),
}
pub(crate) fn target(files: &[DrumFile], name: &str) -> Result<Target, String> {
    if let Some(file) = files.iter().find(|file| {
        !file.locked && split(&file.name).is_some_and(|(_, part)| part.eq_ignore_ascii_case(name))
    }) {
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
    let new = format!("{next:02}-{name}.mid");
    if new.len() > MAX_FILE_NAME {
        return Err(format!(
            "{new} is over the guitar's {MAX_FILE_NAME} characters; choose a shorter name"
        ));
    }
    if let Some(file) = files
        .iter()
        .find(|file| file.name.eq_ignore_ascii_case(&new))
    {
        return Err(format!(
            "{} was not written by Ringdown and is locked; choose another name",
            file.name
        ));
    }
    Ok(Target::New(new))
}

const TEMP_TRIES: u32 = 64;

fn temp_name() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    format!(".ringdown-{}-{n}.tmp", std::process::id())
}

pub(crate) fn write(
    disk: &dyn Disk,
    drums: &Path,
    name: &str,
    bytes: &[u8],
) -> Result<WrittenFile, String> {
    let path = drums.join(name);
    let mut tries = 0;
    let temp = loop {
        let temp = drums.join(temp_name());
        match disk.create(&temp, bytes) {
            Ok(()) => break temp,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && tries < TEMP_TRIES => {
                tries += 1;
            },
            Err(error) => return Err(format!("Could not write {name}: {error}")),
        }
    };
    disk.rename(&temp, &path)
        .map_err(|error| format!("Could not move {name} into place: {error}"))?;
    disk.sync(&path)
        .and_then(|()| disk.sync_dir(drums))
        .map_err(|error| format!("Could not flush {name} to the guitar: {error}"))?;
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
