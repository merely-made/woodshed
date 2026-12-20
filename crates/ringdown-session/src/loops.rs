use super::*;
use crate::link::Pending;
use crate::{loopfile, usb};
use ringdown_model::Route;
use std::io::Write as _;
use std::path::Path;

pub const LOOPS: &str = "Loops";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchedLoop {
    pub path: PathBuf,
    pub bpm: u32,
    pub meter: (u32, u32),
    pub bars: u32,
    pub partial: Option<bool>,
    pub route: Route,
}

impl Session {
    pub fn fetch_guitar_loop(&self, dir: &Path) {
        let mut inner = self.0.borrow_mut();
        let result = if inner.app_ready() {
            inner.fetch_over_app(dir)
        } else if let Some(volume) = usb::find_volume(inner.settings.usb_volume_override.as_deref())
        {
            inner.fetch_over_usb(&volume, dir)
        } else {
            Err(format!(
                "Connect the app link or mount the guitar's {} volume to fetch a loop",
                usb::LABEL
            ))
        };
        inner.notice =
            Some(result.unwrap_or_else(|error| format!("Guitar loop not copied: {error}")));
    }
    pub fn take_fetched_loops(&self) -> Vec<FetchedLoop> {
        std::mem::take(&mut self.0.borrow_mut().fetched_loops)
    }
}

impl Inner {
    fn fetch_over_app(&mut self, dir: &Path) -> Result<String, String> {
        std::fs::create_dir_all(dir)
            .map_err(|error| format!("{} cannot be created: {error}", dir.display()))?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let to = free_path(dir, &format!("guitar-loop-{stamp}"));
        self.app_request(AppRequest::FetchLatestLoop { to }, Pending::Loop)
            .map(|_| "Fetching the newest guitar loop over the app link…".into())
            .ok_or_else(|| "App link not connected; nothing sent".into())
    }

    fn fetch_over_usb(&mut self, volume: &Path, dir: &Path) -> Result<String, String> {
        let folder = volume.join(LOOPS);
        let source = newest_wav(&folder)?;
        let bytes = std::fs::read(&source)
            .map_err(|error| format!("{} is not readable: {error}", source.display()))?;
        let name = source
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        let name = name.unwrap_or_default();
        let meta = loopfile::parse(&bytes).map_err(|error| format!("{name}: {error}"))?;
        if meta.tempo_bpm == 0 || meta.beats_per_bar == 0 || meta.beat_unit == 0 || meta.bars == 0 {
            return Err(format!("{name}: the loop header has a zero field"));
        }
        std::fs::create_dir_all(dir)
            .map_err(|error| format!("{} cannot be created: {error}", dir.display()))?;
        let stem = Path::new(&name).file_stem().map_or_else(
            || "guitar-loop".into(),
            |stem| stem.to_string_lossy().into_owned(),
        );
        let path = free_path(dir, &stem);
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| format!("{} cannot be written: {error}", path.display()))?;
        file.write_all(&bytes)
            .and_then(|()| file.sync_all())
            .map_err(|error| format!("{} cannot be written: {error}", path.display()))?;
        let fetched = FetchedLoop {
            path,
            bpm: meta.tempo_bpm,
            meter: (meta.beats_per_bar, meta.beat_unit),
            bars: meta.bars,
            partial: Some(meta.is_partial()),
            route: Route::Usb,
        };
        let line = describe(&fetched, &name);
        self.fetched_loops.push(fetched);
        Ok(line)
    }

    pub(crate) fn loop_answer(&mut self, event: AppEvent) {
        self.notice = Some(match event {
            AppEvent::LoopFetched {
                path,
                bpm,
                meter,
                bars,
                ..
            } => {
                let fetched = FetchedLoop {
                    path,
                    bpm,
                    meter,
                    bars,
                    partial: None,
                    route: Route::App,
                };
                let line = describe(&fetched, "the newest loop");
                self.fetched_loops.push(fetched);
                line
            },
            other => match crate::link::classify(&other) {
                crate::link::Answer::Refused(reason) => format!("Guitar loop not copied: {reason}"),
                crate::link::Answer::Unknown(detail) => {
                    format!("Guitar loop copy unknown: {detail}")
                },
                crate::link::Answer::Applied => "Guitar loop copy answered without a file".into(),
            },
        });
    }
}

fn describe(fetched: &FetchedLoop, name: &str) -> String {
    let partial = if fetched.partial == Some(true) {
        " (stopped short of its bars)"
    } else {
        ""
    };
    format!(
        "Guitar loop copied from {name} to {}: {} BPM, {}/{}, {} bars{partial}",
        fetched.path.display(),
        fetched.bpm,
        fetched.meter.0,
        fetched.meter.1,
        fetched.bars
    )
}

fn newest_wav(folder: &Path) -> Result<PathBuf, String> {
    let entries = std::fs::read_dir(folder)
        .map_err(|error| format!("{} is not readable: {error}", folder.display()))?;
    let mut newest: Option<(std::time::SystemTime, String, PathBuf)> = None;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let wav = Path::new(&name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("wav"));
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !wav || !meta.is_file() || name.starts_with('.') {
            continue;
        }
        let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
        let candidate = (modified, name, entry.path());
        if newest
            .as_ref()
            .is_none_or(|best| (&candidate.0, &candidate.1) > (&best.0, &best.1))
        {
            newest = Some(candidate);
        }
    }
    newest
        .map(|(_, _, path)| path)
        .ok_or_else(|| format!("No loop recordings in {}", folder.display()))
}

fn free_path(dir: &Path, stem: &str) -> PathBuf {
    let mut path = dir.join(format!("{stem}.wav"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem}-{n}.wav"));
        n += 1;
    }
    path
}
