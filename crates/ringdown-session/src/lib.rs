mod app_link;
mod edit;
mod file;
pub mod guitar_export;
mod inputs;
mod link;
pub mod loopfile;
mod loops;
mod newer;
mod patterns;
mod project;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
mod tones;
mod usb;

pub use app_link::{
    AppEvent, AppLink, AppRequest, GuitarStatus, MetronomeRequest, SlotOutcome, ToneEdit,
};
pub use file::settings_path;
pub use guitar_export::GuitarFile;
pub use link::PEDAL_LOSS_WINDOW;
pub use loops::{FetchedLoop, LOOPS};
pub use midi_runtime::PedalHandle;
pub use patterns::USB_POLL;
pub use ringdown_model::{Command, Learning, RouteRequest, Snapshot, Source};
pub use tones::{LIVE_GAP, TONES_FILE};

use file::SettingsFile;
use ringdown_model::{ActionDef, ActionId, Outcome, Report, Settings, SetupId, Shortcut, Target};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyEdge {
    Down,
    Repeat,
    Up,
    Tap,
}

#[derive(Clone)]
pub struct Session(Rc<RefCell<Inner>>);

struct Inner {
    pedal: PedalHandle,
    settings: Settings,
    file: SettingsFile,
    armed: bool,
    armed_target: Option<Target>,
    target: Option<Target>,
    suspended: bool,
    learning: Option<Learning>,
    input_notice: Option<String>,
    notice: Option<String>,
    last_report: Option<Report>,
    outcomes: BTreeMap<ActionId, Outcome>,
    host_events: Vec<ActionId>,
    host_held: Vec<ringdown_model::ControllerBinding>,
    route_requests: Vec<RouteRequest>,
    app: link::App,
    current_setup: Option<SetupId>,
    diagnostics_notice: Option<String>,
    export_busy: bool,
    pending_export: Option<Vec<u8>>,
    patterns: patterns::Patterns,
    fetched_loops: Vec<loops::FetchedLoop>,
    key_hold: Option<(Shortcut, ActionDef)>,
}

impl Session {
    pub fn open(pedal: PedalHandle, settings_path: PathBuf) -> Session {
        let (file, settings) = SettingsFile::open(settings_path);
        let target = pedal.target();
        let inner = Inner {
            pedal,
            settings,
            file,
            armed: false,
            armed_target: None,
            target,
            suspended: false,
            learning: None,
            input_notice: None,
            notice: None,
            last_report: None,
            outcomes: BTreeMap::new(),
            host_events: Vec::new(),
            host_held: Vec::new(),
            route_requests: Vec::new(),
            app: link::App::default(),
            current_setup: None,
            diagnostics_notice: None,
            export_busy: false,
            pending_export: None,
            patterns: patterns::Patterns::default(),
            fetched_loops: Vec::new(),
            key_hold: None,
        };
        inner.publish();
        Session(Rc::new(RefCell::new(inner)))
    }
    pub fn set_app_link(&self, link: Box<dyn AppLink>) {
        let mut inner = self.0.borrow_mut();
        inner.install_app_link(link);
        inner.publish();
    }
    pub fn snapshot(&self) -> Snapshot {
        self.0.borrow().snapshot()
    }
    pub fn send(&self, command: Command) {
        let mut inner = self.0.borrow_mut();
        inner.command(command);
        inner.publish();
    }
    pub fn key(&self, key: &Shortcut, edge: KeyEdge) -> bool {
        let mut inner = self.0.borrow_mut();
        let consumed = inner.key(key, edge);
        inner.publish();
        consumed
    }
    pub fn poll(&self) {
        let mut inner = self.0.borrow_mut();
        inner.poll();
        inner.publish();
    }
    pub fn needs_service(&self) -> bool {
        let inner = self.0.borrow();
        let app = &inner.app;
        inner.pedal.busy()
            || inner.learning.is_some()
            || inner.pending_export.is_some()
            || (app.link.is_some()
                && (!app.outstanding.is_empty()
                    || app.deferred.is_some()
                    || app.tones.busy()
                    || app.route.phase == ringdown_model::Phase::Connecting))
    }
    pub fn suspend_inputs(&self, suspended: bool) {
        let mut inner = self.0.borrow_mut();
        if suspended && !inner.suspended && (inner.armed || inner.learning.is_some()) {
            inner.disarm();
            inner.input_notice = Some("Pedal inputs disarmed".into());
        }
        inner.suspended = suspended;
        inner.publish();
    }
    pub fn import_legacy(&self, persona: &str, profile: ringdown_model::Profile) -> bool {
        let mut inner = self.0.borrow_mut();
        let inner = &mut *inner;
        if inner.file.read_problem.is_some() || profile.validate().is_err() {
            return false;
        }
        if inner.settings.legacy_imports.iter().any(|p| p == persona) {
            return true;
        }
        let before = inner.settings.clone();
        let settings = &mut inner.settings;
        let mut profile = ringdown_model::Profile {
            name: link::unique_profile_name(settings, persona),
            ..profile
        };
        if settings.app_actions_seeded {
            link::add_app_actions(&mut profile);
        }
        let untouched = settings
            .active()
            .is_some_and(|active| link::is_untouched_seed(active));
        settings.profiles.push(profile);
        if untouched {
            settings.active_profile = settings.profiles.len() - 1;
        }
        settings.legacy_imports.push(persona.to_owned());
        inner.disarm();
        inner.save();
        let saved = inner.file.write_problem.is_none() && inner.file.read_problem.is_none();
        if !saved {
            inner.settings = before;
        }
        inner.publish();
        saved
    }
    pub fn take_route_requests(&self) -> Vec<RouteRequest> {
        std::mem::take(&mut self.0.borrow_mut().route_requests)
    }
    pub fn has_host_work(&self) -> bool {
        let inner = self.0.borrow();
        !inner.host_events.is_empty() || !inner.fetched_loops.is_empty()
    }
    pub fn take_host_events(&self) -> Vec<ActionId> {
        std::mem::take(&mut self.0.borrow_mut().host_events)
    }
    pub fn take_diagnostics_export(&self) -> Option<Vec<u8>> {
        self.0.borrow_mut().pending_export.take()
    }
    pub fn finish_diagnostics_export(&self, notice: String) {
        let mut inner = self.0.borrow_mut();
        inner.export_busy = false;
        inner.diagnostics_notice = Some(notice);
    }
    pub fn set_diagnostics_notice(&self, notice: String) {
        self.0.borrow_mut().diagnostics_notice = Some(notice);
    }
    pub fn learning(&self) -> Option<Learning> {
        self.0.borrow().learning.clone()
    }
    pub fn set_input_notice(&self, notice: String) {
        self.0.borrow_mut().input_notice = Some(notice);
    }
    pub fn settings_path(&self) -> PathBuf {
        self.0.borrow().file.path.clone()
    }
}

impl Inner {
    fn actions(&self) -> &[ActionDef] {
        self.settings
            .active()
            .map_or(&[][..], |profile| profile.actions.as_slice())
    }
    fn action(&self, id: &ActionId) -> Option<ActionDef> {
        self.actions()
            .iter()
            .find(|action| &action.id == id)
            .cloned()
    }
    fn live(&self) -> Vec<ActionDef> {
        ringdown_model::live_actions(self.actions(), self.app.link.is_some())
    }
    fn publish(&self) {
        let live = self.live();
        self.pedal.set_actions(&live);
        self.pedal
            .configure_inputs(&live, self.armed && !self.suspended, self.armed_target);
    }
    fn disarm(&mut self) {
        self.armed = false;
        self.armed_target = None;
        self.learning = None;
    }
    fn save(&mut self) {
        if let Some(merged) = self.file.save(&self.settings) {
            self.settings = merged;
        }
    }
    fn refuse(&mut self, action: &ActionDef, detail: &str) {
        let report = Report::refused(0, action, detail);
        self.outcomes.insert(action.id.clone(), report.outcome);
        self.last_report = Some(report);
    }
    fn observe_report(&mut self) {
        let Some(report) = self.pedal.report() else {
            return;
        };
        if self.last_report.as_ref() == Some(&report) {
            return;
        }
        self.outcomes.insert(report.action.clone(), report.outcome);
        self.last_report = Some(report);
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Trigger { action, source } => {
                self.trigger(&action, source, KeyEdge::Tap);
            },
            Command::Release { action } => self.release(&action),
            Command::Arm(true) => self.arm(),
            Command::Arm(false) => {
                self.disarm();
                self.input_notice = Some("Pedal inputs disarmed".into());
            },
            Command::Learn { action, kind } => self.learn(action, kind),
            Command::CancelLearn => {
                self.disarm();
                self.input_notice = Some("Learning cancelled; inputs disarmed".into());
            },
            Command::RecordDiagnostics(recording) => {
                self.pedal.set_diagnostics_recording(recording);
                self.diagnostics_notice = Some(
                    if recording {
                        "Recording MIDI diagnostics for this session."
                    } else {
                        "Recording stopped; captured history is retained for export."
                    }
                    .into(),
                );
            },
            Command::ExportDiagnostics => {
                if self.export_busy {
                    return;
                }
                match self.pedal.diagnostics_export() {
                    Ok(bytes) => {
                        self.pending_export = Some(bytes);
                        self.export_busy = true;
                        self.diagnostics_notice =
                            Some("Choose a new JSON file for the captured snapshot.".into());
                    },
                    Err(error) => self.diagnostics_notice = Some(error),
                }
            },
            Command::Connect(route) => self.route(RouteRequest::Connect(route)),
            Command::ReleaseRoute(route) => self.route(RouteRequest::Release(route)),
            Command::Reopen(route) => self.route(RouteRequest::Reopen(route)),
            Command::MidiPort(request) => self.route(RouteRequest::Port(request)),
            command @ (Command::SendPattern { .. }
            | Command::ConfirmReplace
            | Command::CancelReplace
            | Command::ExportPattern { .. }
            | Command::SetGuitarExport(_)
            | Command::SetPatternTempo(_)
            | Command::SetUsbVolume(_)) => self.pattern_command(command),
            Command::ScreenShown(screen) => self.screen_shown(screen),
            command @ (Command::SwitchToneSlot(_)
            | Command::EditTone { .. }
            | Command::ApplyTone(_)
            | Command::SnapshotTones { .. }
            | Command::RestoreTones { .. }
            | Command::ImportTonesFromUsb
            | Command::SetLiveApply(_)) => self.tone_command(command),
            edit => self.edit(edit),
        }
    }
    fn route(&mut self, request: RouteRequest) {
        let route = match &request {
            RouteRequest::Connect(route)
            | RouteRequest::Release(route)
            | RouteRequest::Reopen(route) => *route,
            RouteRequest::Port(ringdown_model::PortRequest::Output(_)) => {
                return self.pedal_route(request);
            },
            RouteRequest::Port(_) => return self.route_requests.push(request),
        };
        match route {
            ringdown_model::Route::Pedal => self.pedal_route(request),
            ringdown_model::Route::App => self.app_route(request),
            ringdown_model::Route::Usb => self.usb_route(&request),
        }
    }
    fn poll(&mut self) {
        let target = self.pedal.target();
        if target != self.target {
            if self.armed || self.learning.is_some() {
                self.disarm();
            }
            self.input_notice = Some("Output connection changed; pedal inputs disarmed".into());
            self.key_hold = None;
            self.target = target;
        }
        self.poll_inputs();
        self.observe_report();
        self.poll_usb();
        self.poll_app();
    }
}

#[cfg(test)]
mod file_tests;
#[cfg(test)]
mod inert_tests;
#[cfg(test)]
mod link_tests;
#[cfg(test)]
mod loops_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tones_tests;
