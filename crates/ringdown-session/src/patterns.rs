// SPDX-License-Identifier: MPL-2.0
//! Patterns over USB (GUI plan R5): the session-owned kit selection, the
//! guitar's `/Drums` folder and the explicit Send and Export clicks.
use super::*;
use crate::guitar_export::{self, GuitarFile};
use crate::usb::{self, Disk, StdDisk, Target};
use audio_packs::{PackEdit, PackSelection};
use ringdown_model::{DrumFile, GuitarExport, PatternsView, Phase, Route, RouteState};
use std::path::Path;
use std::time::{Duration, Instant};

/// How often a visible Patterns or Connection screen looks for the volume.
pub const USB_POLL: Duration = Duration::from_secs(2);

pub(crate) struct Patterns {
    kit: Option<PackSelection>,
    notice: Option<String>,
    /// A confirmed-replace question: the file and the bytes to write.
    replace: Option<(String, Vec<u8>)>,
    watch: bool,
    last_scan: Option<Instant>,
    volume: Option<PathBuf>,
    route: RouteState,
    files: Vec<DrumFile>,
    /// The volume a file was written to since it was last found missing.
    wrote_to: Option<PathBuf>,
    pub(crate) disk: Box<dyn Disk>,
}
impl Default for Patterns {
    fn default() -> Self {
        Self {
            kit: None,
            notice: None,
            replace: None,
            watch: false,
            last_scan: None,
            volume: None,
            route: RouteState {
                detail: format!("No {} volume found", usb::LABEL),
                ..RouteState::off(Route::Usb)
            },
            files: Vec::new(),
            wrote_to: None,
            disk: Box::new(StdDisk),
        }
    }
}

impl Session {
    /// The host shows (or hides) a screen that needs the volume: Patterns or
    /// Connection. While shown, `poll` looks for it every two seconds.
    pub fn watch_usb(&self, visible: bool) {
        let mut inner = self.0.borrow_mut();
        let starting = visible && !inner.patterns.watch;
        inner.patterns.watch = visible;
        if starting {
            inner.scan_usb();
        }
    }
    /// The session-owned kit selection the Patterns screen draws.
    pub fn kit(&self) -> Option<PackSelection> {
        self.0.borrow().patterns.kit.clone()
    }
    pub fn load_bundled_kit(&self) {
        let loaded = audio_packs::bundled_drum_kit().map_err(|error| error.to_string());
        self.0.borrow_mut().take_kit(loaded, "Basic drums");
    }
    pub fn load_kit_folder(&self, path: &Path) {
        let loaded =
            audio_packs::LoadedPack::from_directory(path).map_err(|error| error.to_string());
        self.0.borrow_mut().take_kit(loaded, "Kit");
    }
    pub fn clear_kit(&self) {
        let mut inner = self.0.borrow_mut();
        inner.patterns.kit = None;
        inner.patterns.replace = None;
        inner.patterns.notice = Some("Kit cleared".into());
    }
    pub fn select_pattern(&self, revision: &str, id: &str) {
        self.0
            .borrow_mut()
            .kit_edit(revision, |kit| kit.select_pattern(id));
    }
    pub fn edit_pattern(&self, revision: &str, edit: PackEdit) {
        self.0
            .borrow_mut()
            .kit_edit(revision, |kit| kit.edit(revision, edit));
    }
    /// The file Send and Export write, for a host that auditions or inspects.
    ///
    /// # Errors
    /// No kit is loaded, or the pattern cannot be exported.
    pub fn guitar_file(&self) -> Result<GuitarFile, String> {
        let inner = self.0.borrow();
        let kit = inner.patterns.kit.as_ref().ok_or("Load a kit first")?;
        guitar_export::build(kit, inner.settings.guitar_export)
    }
}

impl Inner {
    fn take_kit(&mut self, loaded: Result<audio_packs::LoadedPack, String>, name: &str) {
        let selection = loaded.and_then(|pack| {
            let first = pack
                .definition()
                .patterns
                .keys()
                .next()
                .cloned()
                .ok_or_else(|| "The kit has no patterns".to_string())?;
            PackSelection::new(pack, &first).map_err(|error| error.to_string())
        });
        match selection {
            Ok(selection) => {
                self.patterns.kit = Some(selection);
                self.patterns.replace = None;
                self.patterns.notice = Some(format!("{name} loaded"));
            },
            Err(error) => self.patterns.notice = Some(error),
        }
    }
    fn kit_edit(
        &mut self,
        revision: &str,
        edit: impl FnOnce(&PackSelection) -> Result<PackSelection, audio_packs::PackError>,
    ) {
        let Some(kit) = &self.patterns.kit else {
            self.patterns.notice = Some("Load a kit first".into());
            return;
        };
        if kit.revision() != revision {
            self.patterns.notice = Some("The pattern changed; try again".into());
            return;
        }
        match edit(kit) {
            Ok(next) => {
                self.patterns.kit = Some(next);
                self.patterns.replace = None;
            },
            Err(error) => self.patterns.notice = Some(error.to_string()),
        }
    }

    /// Look for the volume and list `/Drums`. Reads only.
    pub(crate) fn scan_usb(&mut self) {
        let p = &mut self.patterns;
        p.last_scan = Some(Instant::now());
        let was_ready = p.route.phase == Phase::Ready;
        p.volume = usb::find_volume(self.settings.usb_volume_override.as_deref());
        let Some(volume) = &p.volume else {
            p.files.clear();
            p.wrote_to = None;
            p.route = RouteState {
                route: Route::Usb,
                phase: if was_ready { Phase::Lost } else { Phase::Off },
                detail: format!("No {} volume found", usb::LABEL),
            };
            return;
        };
        let drums = volume.join(usb::DRUMS);
        match usb::list(&drums, &self.settings.written_files) {
            Ok(files) => {
                p.files = files;
                p.route = RouteState {
                    route: Route::Usb,
                    phase: Phase::Ready,
                    detail: volume.display().to_string(),
                };
            },
            Err(error) => {
                p.files.clear();
                p.route = RouteState {
                    route: Route::Usb,
                    phase: Phase::Lost,
                    detail: format!("{} is not readable: {error}", drums.display()),
                };
            },
        }
    }
    pub(crate) fn poll_usb(&mut self) {
        let due = self
            .patterns
            .last_scan
            .is_none_or(|last| last.elapsed() >= USB_POLL);
        if self.patterns.watch && due {
            self.scan_usb();
        }
    }
    pub(crate) fn usb_route(&mut self, request: &RouteRequest) {
        match request {
            RouteRequest::Release(_) => {
                self.patterns.notice = Some(
                    "Ringdown holds nothing open on the volume; eject it from the system".into(),
                )
            },
            _ => {
                self.scan_usb();
                self.patterns.notice = Some(if self.patterns.route.phase == Phase::Ready {
                    format!("Found the guitar at {}", self.patterns.route.detail)
                } else {
                    self.patterns.route.detail.clone()
                });
            },
        }
    }

    pub(crate) fn pattern_command(&mut self, command: Command) {
        let result = match command {
            Command::SendPattern { name } => self.send_pattern(&name),
            Command::ConfirmReplace => match self.patterns.replace.take() {
                Some((file, bytes)) => self.write_drum(&file, &bytes, true),
                None => Ok(()),
            },
            Command::CancelReplace => {
                self.patterns.replace = None;
                Err("Nothing was written".into())
            },
            Command::ExportPattern { path } => self.export_pattern(&path),
            Command::SetGuitarExport(export) => self.set_export(export),
            Command::SetPatternTempo(bpm) => match &self.patterns.kit {
                Some(kit) => kit
                    .at_tempo(bpm)
                    .map(|next| self.patterns.kit = Some(next))
                    .map_err(|error| error.to_string()),
                None => Err("Load a kit first".into()),
            },
            Command::SetUsbVolume(path) => {
                // A place, not an action edit: inputs stay armed.
                self.settings.usb_volume_override = path;
                self.patterns.replace = None;
                self.save();
                self.scan_usb();
                Ok(())
            },
            other => Err(format!("{other:?} is not a pattern command")),
        };
        if let Err(error) = result {
            self.patterns.notice = Some(error);
        }
    }
    fn set_export(&mut self, export: GuitarExport) -> Result<(), String> {
        let mut settings = self.settings.clone();
        settings.guitar_export = export;
        settings.validate().map_err(|error| error.to_string())?;
        self.settings = settings;
        self.patterns.replace = None;
        self.save();
        Ok(())
    }
    fn send_pattern(&mut self, name: &str) -> Result<(), String> {
        let kit = self.patterns.kit.as_ref().ok_or("Load a kit first")?;
        let name = usb::clean_name(if name.trim().is_empty() {
            kit.pattern_id()
        } else {
            name
        })?;
        let file = guitar_export::build(kit, self.settings.guitar_export)?;
        self.scan_usb();
        if self.patterns.route.phase != Phase::Ready {
            return Err(format!(
                "No {} volume with a {} folder; use Export to file",
                usb::LABEL,
                usb::DRUMS
            ));
        }
        match usb::target(&self.patterns.files, &name)? {
            Target::Existing(existing) => {
                self.patterns.notice = Some(format!("Replace {} on the guitar?", existing.name));
                self.patterns.replace = Some((existing.name, file.bytes));
                Ok(())
            },
            Target::New(target) => self.write_drum(&target, &file.bytes, false),
        }
    }
    /// Write one file into `/Drums` and record it. A replacement is checked
    /// against the manifest again first: the file may have changed since the
    /// question was asked.
    fn write_drum(&mut self, name: &str, bytes: &[u8], replacing: bool) -> Result<(), String> {
        self.scan_usb();
        let volume = self
            .patterns
            .volume
            .clone()
            .filter(|_| self.patterns.route.phase == Phase::Ready)
            .ok_or_else(|| format!("The {} volume is gone; nothing written", usb::LABEL))?;
        // FAT names ignore case, so a rename onto another case replaces.
        let existing = self
            .patterns
            .files
            .iter()
            .find(|file| file.name.eq_ignore_ascii_case(name));
        match (existing, replacing) {
            (Some(file), _) if file.locked => {
                return Err(format!("{name} is locked; nothing written"));
            },
            (Some(_), false) => return Err(format!("{name} appeared; nothing written")),
            _ => {},
        }
        let written = usb::write(
            self.patterns.disk.as_ref(),
            &volume.join(usb::DRUMS),
            name,
            bytes,
        );
        let result = written.map(|entry| {
            self.settings
                .written_files
                .retain(|file| file.name != entry.name);
            self.settings.written_files.push(entry);
            self.save();
            self.patterns.wrote_to = Some(volume.clone());
            self.patterns.notice = Some(format!(
                "Wrote {name} to the guitar. Eject the volume before unplugging, then start \
                 it from the guitar's Beats menu."
            ));
        });
        self.scan_usb();
        result
    }
    fn export_pattern(&mut self, path: &Path) -> Result<(), String> {
        let kit = self.patterns.kit.as_ref().ok_or("Load a kit first")?;
        let file = guitar_export::build(kit, self.settings.guitar_export)?;
        std::fs::write(path, &file.bytes)
            .map_err(|error| format!("Could not write {}: {error}", path.display()))?;
        self.patterns.notice = Some(format!("Exported {}", path.display()));
        Ok(())
    }

    pub(crate) fn usb_state(&self) -> RouteState {
        self.patterns.route.clone()
    }
    pub(crate) fn drum_files(&self) -> Vec<DrumFile> {
        self.patterns.files.clone()
    }
    pub(crate) fn patterns_view(&self) -> PatternsView {
        let p = &self.patterns;
        let kit = p.kit.as_ref();
        let export = self.settings.guitar_export;
        let built = kit.map(|kit| guitar_export::build(kit, export));
        PatternsView {
            kit: kit.map(|kit| {
                format!(
                    "{} · {}",
                    kit.name().unwrap_or(&kit.identity().id),
                    kit.pattern_id()
                )
            }),
            pattern_id: kit.map(|kit| kit.pattern_id().to_string()),
            meter: kit.map(|kit| {
                let meter = kit.pattern().time_signature;
                (meter.numerator, meter.denominator)
            }),
            bpm: kit.map(|kit| kit.pattern().bpm),
            export,
            bars: built
                .as_ref()
                .and_then(|file| file.as_ref().ok())
                .map(|file| file.bars),
            untested_on_guitar: built
                .as_ref()
                .and_then(|file| file.as_ref().ok())
                .is_some_and(|file| file.untested_on_guitar),
            problem: built.and_then(Result::err),
            volume: p.volume.as_ref().map(|path| path.display().to_string()),
            volume_override: self.settings.usb_volume_override.is_some(),
            replace: p.replace.as_ref().map(|(name, _)| name.clone()),
            notice: p.notice.clone(),
            eject: p.wrote_to.is_some() && p.wrote_to == p.volume,
        }
    }
}

#[cfg(test)]
#[path = "patterns_tests.rs"]
mod tests;
