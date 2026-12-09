//! The app link in the session (GUI plan R6): routes under the link policy,
//! app-link pads, answers to requests and setup loading. Every request is
//! sent once; an unknown outcome is reported and never retried.
use super::*;
use crate::app_link::{GuitarStatus, MetronomeRequest};
use crate::tones::Tones;
use ringdown_model::{
    ActionKind, FirmwareKey, LinkPolicy, Phase, PortRequest, Route, RouteState, Screen, Setup,
};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// A pedal lost this soon after an app-link connect, under Hold both links,
/// raises the policy suggestion on Connection.
pub const PEDAL_LOSS_WINDOW: Duration = Duration::from_secs(5);

/// What an outstanding request was for, so its answer lands in the right place.
pub(crate) enum Pending {
    Connect,
    Release,
    Status,
    Action(ActionDef),
    Setup,
    Push {
        slot: u8,
        revision: u64,
    },
    /// One live write; `key` is its coalescing key (one in flight per key).
    Live {
        slot: u8,
        revision: u64,
        key: String,
    },
    Restore {
        revisions: Vec<u64>,
    },
    Loop,
}

/// A connect waiting for the other Bluetooth link to let go.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Deferred {
    App,
    Pedal(RouteRequest),
}

pub(crate) struct SetupRun {
    name: String,
    parts: VecDeque<Part>,
    results: Vec<String>,
    reminder: Option<String>,
    waiting: Option<String>,
}

#[derive(Clone)]
enum Part {
    Tone(u8),
    Metronome {
        bpm: Option<f32>,
        meter: Option<(u8, u8)>,
    },
}
impl Part {
    fn label(&self) -> String {
        match self {
            Self::Tone(slot) => format!("tone slot {}", slot + 1),
            Self::Metronome { bpm, meter } => {
                let mut parts = Vec::new();
                if let Some(bpm) = bpm {
                    parts.push(format!("{bpm:.0} BPM"));
                }
                if let Some((beats, _)) = meter {
                    parts.push(format!("{beats} beats per bar, beat unit not sent"));
                }
                format!("metronome ({})", parts.join(", "))
            },
        }
    }
    fn request(&self) -> AppRequest {
        match self {
            Self::Tone(slot) => AppRequest::SwitchSlot(*slot),
            Self::Metronome { bpm, meter } => AppRequest::Metronome(MetronomeRequest::Set {
                bpm: bpm.map(|bpm| bpm.round() as u16),
                beats_per_bar: meter.map(|(beats, _)| beats),
            }),
        }
    }
}

/// An answer, in the four words the screens use.
pub(crate) enum Answer {
    Applied,
    Refused(String),
    Unknown(String),
}
pub(crate) fn classify(event: &AppEvent) -> Answer {
    match event {
        AppEvent::Sent { parsed: false, .. } => Answer::Refused("the guitar answered false".into()),
        AppEvent::Refused { reason, .. } => Answer::Refused(reason.clone()),
        AppEvent::Timeout { detail, .. } => Answer::Unknown(detail.clone()),
        _ => Answer::Applied,
    }
}

pub(crate) struct App {
    pub link: Option<Box<dyn AppLink>>,
    pub route: RouteState,
    next_id: u64,
    pub outstanding: BTreeMap<u64, Pending>,
    pub status: Option<GuitarStatus>,
    pub firmware: FirmwareKey,
    connected_at: Option<Instant>,
    pedal_was_ready: bool,
    pub link_notice: Option<String>,
    pub deferred: Option<Deferred>,
    pub setup_run: Option<SetupRun>,
    pub tones: Tones,
    /// Moves the session's clock forward under test.
    #[cfg(test)]
    pub skew: Duration,
}
impl Default for App {
    fn default() -> Self {
        Self {
            link: None,
            route: RouteState {
                detail: "No app link in this build".into(),
                ..RouteState::off(Route::App)
            },
            next_id: 0,
            outstanding: BTreeMap::new(),
            status: None,
            firmware: FirmwareKey::unknown(),
            connected_at: None,
            pedal_was_ready: false,
            link_notice: None,
            deferred: None,
            setup_run: None,
            tones: Tones::default(),
            #[cfg(test)]
            skew: Duration::ZERO,
        }
    }
}

impl Session {
    /// Copy the guitar's newest loop recording to `to` (a new file) over the
    /// app link. The host chooses the path; R7 hands the take to Hocket.
    /// False without a ready link: nothing is sent.
    pub fn fetch_latest_loop(&self, to: PathBuf) -> bool {
        let mut inner = self.0.borrow_mut();
        if !inner.app_ready() {
            inner.notice = Some("App link not connected; nothing sent".into());
            return false;
        }
        inner
            .app_request(AppRequest::FetchLatestLoop { to }, Pending::Loop)
            .is_some()
    }
}

/// The app-link actions a profile lacks, appended in their seed order.
pub(crate) fn add_app_actions(profile: &mut ringdown_model::Profile) {
    for action in ringdown_model::Profile::app_link_actions() {
        if profile.action(&action.id).is_none() {
            profile.actions.push(action);
        }
    }
}

/// The active profile is the seed nobody edited (app actions aside).
pub(crate) fn is_untouched_seed(profile: &ringdown_model::Profile) -> bool {
    let app: Vec<ActionId> = ringdown_model::Profile::app_link_actions()
        .into_iter()
        .map(|action| action.id)
        .collect();
    let seed = ringdown_model::Profile::seed();
    profile.name == seed.name
        && profile
            .actions
            .iter()
            .filter(|action| !app.contains(&action.id))
            .eq(seed.actions.iter())
}

/// `name`, or `name (2)`, `name (3)`… when a profile already has it.
pub(crate) fn unique_profile_name(settings: &Settings, name: &str) -> String {
    let taken = |candidate: &str| settings.profiles.iter().any(|p| p.name == candidate);
    let mut candidate = name.to_owned();
    let mut n = 1;
    while taken(&candidate) {
        n += 1;
        candidate = format!("{name} ({n})");
    }
    candidate
}

fn active(phase: Phase) -> bool {
    matches!(phase, Phase::Ready | Phase::Connecting)
}

impl Inner {
    pub(crate) fn now(&self) -> Instant {
        #[cfg(test)]
        return Instant::now() + self.app.skew;
        #[cfg(not(test))]
        Instant::now()
    }
    pub(crate) fn app_ready(&self) -> bool {
        self.app.link.is_some() && self.app.route.phase == Phase::Ready
    }
    /// Send one request; `None` without a link.
    pub(crate) fn app_request(&mut self, request: AppRequest, pending: Pending) -> Option<u64> {
        let link = self.app.link.as_mut()?;
        self.app.next_id += 1;
        let id = self.app.next_id;
        link.request(id, request);
        self.app.outstanding.insert(id, pending);
        Some(id)
    }
    pub(crate) fn install_app_link(&mut self, link: Box<dyn AppLink>) {
        self.app.link = Some(link);
        self.app.route = RouteState::off(Route::App);
        // The nine tone slots and the metronome join every profile once, as
        // data the player can map, hide, relabel or remove. Later installs
        // add nothing, so a removed app action stays removed.
        if self.settings.app_actions_seeded {
            return;
        }
        for profile in &mut self.settings.profiles {
            add_app_actions(profile);
        }
        self.settings.app_actions_seeded = true;
        if self.file.exists {
            self.save();
        }
    }
    fn one_at_a_time(&self) -> bool {
        matches!(self.settings.link_policy, LinkPolicy::OneAtATime { .. })
    }

    pub(crate) fn app_route(&mut self, request: RouteRequest) {
        if self.app.link.is_none() {
            self.notice = Some("No app link in this build".into());
            return;
        }
        match request {
            RouteRequest::Release(_) => {
                if self.app.deferred == Some(Deferred::App) {
                    self.app.deferred = None;
                }
                self.app_request(AppRequest::Release, Pending::Release);
            },
            RouteRequest::Connect(_) | RouteRequest::Reopen(_) => {
                // Reopen is an explicit release and connect; nothing replays.
                if matches!(request, RouteRequest::Reopen(_)) && active(self.app.route.phase) {
                    self.app_request(AppRequest::Release, Pending::Release);
                }
                if self.one_at_a_time() && active(self.pedal.route().phase) {
                    self.route_requests
                        .push(RouteRequest::Release(Route::Pedal));
                    self.app.deferred = Some(Deferred::App);
                    self.notice =
                        Some("Releasing the pedal link first (One link at a time)".into());
                    return;
                }
                self.connect_app();
            },
            RouteRequest::Port(_) => {},
        }
    }
    fn connect_app(&mut self) {
        self.app.route.phase = Phase::Connecting;
        self.app.route.detail = "Looking for the guitar".into();
        self.app.connected_at = Some(self.now());
        self.app_request(AppRequest::Connect, Pending::Connect);
    }
    /// A pedal connect or output choice. Under One link at a time a held app
    /// link is released first and the request waits for it.
    pub(crate) fn pedal_route(&mut self, request: RouteRequest) {
        let connects = matches!(
            request,
            RouteRequest::Connect(_)
                | RouteRequest::Reopen(_)
                | RouteRequest::Port(PortRequest::Output(Some(_)))
        );
        if connects
            && self.app.link.is_some()
            && self.one_at_a_time()
            && active(self.app.route.phase)
        {
            self.app_request(AppRequest::Release, Pending::Release);
            self.app.deferred = Some(Deferred::Pedal(request));
            self.notice = Some("Releasing the app link first (One link at a time)".into());
            return;
        }
        if matches!(request, RouteRequest::Release(_))
            && matches!(self.app.deferred, Some(Deferred::Pedal(_)))
        {
            self.app.deferred = None;
        }
        self.route_requests.push(request);
    }
    pub(crate) fn screen_shown(&mut self, screen: Screen) {
        let LinkPolicy::OneAtATime {
            auto_switch_by_screen: true,
        } = self.settings.link_policy
        else {
            return;
        };
        if self.app.link.is_none() || self.app.deferred.is_some() {
            return;
        }
        match screen {
            Screen::Tones if !active(self.app.route.phase) => {
                self.app_route(RouteRequest::Connect(Route::App));
            },
            Screen::Play if !active(self.pedal.route().phase) => {
                self.pedal_route(RouteRequest::Connect(Route::Pedal));
            },
            _ => {},
        }
    }

    /// Once per frame: answers, the policy's waits, the pedal-loss notice
    /// and live writes that came due.
    pub(crate) fn poll_app(&mut self) {
        let Some(link) = self.app.link.as_mut() else {
            return;
        };
        for event in link.poll() {
            self.app_event(event);
        }
        let pedal = self.pedal.route().phase;
        let ready = pedal == Phase::Ready;
        if self.app.pedal_was_ready
            && !ready
            && self.settings.link_policy == LinkPolicy::HoldBoth
            && self
                .app
                .connected_at
                .is_some_and(|at| self.now().saturating_duration_since(at) <= PEDAL_LOSS_WINDOW)
        {
            self.app.link_notice = Some(
                "The pedal link dropped within 5 s of connecting the app link. If this repeats, \
                 choose One link at a time under Link policy."
                    .into(),
            );
        }
        self.app.pedal_was_ready = ready;
        match self.app.deferred.clone() {
            Some(Deferred::App) if !active(pedal) => {
                self.app.deferred = None;
                self.connect_app();
            },
            Some(Deferred::Pedal(request)) if !active(self.app.route.phase) => {
                self.app.deferred = None;
                self.route_requests.push(request);
            },
            _ => {},
        }
        self.flush_live();
    }

    fn app_event(&mut self, event: AppEvent) {
        match &event {
            AppEvent::Phase { phase, detail } => {
                self.app.route.phase = *phase;
                self.app.route.detail.clone_from(detail);
                if *phase == Phase::Ready {
                    self.app.connected_at = Some(self.now());
                    self.app_request(AppRequest::ReadStatus, Pending::Status);
                } else if *phase != Phase::Connecting {
                    self.app.status = None;
                    self.app.tones.link_lost();
                }
                return;
            },
            AppEvent::Slot {
                request_id,
                slot,
                outcome,
            } => {
                return self.restore_slot(*request_id, *slot, outcome);
            },
            _ => {},
        }
        let Some(pending) = event
            .answers()
            .and_then(|id| self.app.outstanding.remove(&id))
        else {
            return;
        };
        match pending {
            Pending::Connect | Pending::Release => {
                if let Answer::Refused(reason) | Answer::Unknown(reason) = classify(&event) {
                    self.app.route.detail = reason;
                }
            },
            Pending::Status => match event {
                AppEvent::Status { status, .. } => {
                    self.app.firmware =
                        FirmwareKey(format!("{} · {}", status.identity, status.firmware));
                    self.app.status = Some(status);
                },
                other => {
                    if let Answer::Refused(reason) | Answer::Unknown(reason) = classify(&other) {
                        self.app.route.detail = format!("Status not read: {reason}");
                    }
                },
            },
            Pending::Action(action) => self.action_answer(&action, &event),
            Pending::Setup => self.setup_answer(&event),
            Pending::Loop => self.loop_answer(event),
            pending @ (Pending::Push { .. } | Pending::Live { .. } | Pending::Restore { .. }) => {
                self.tone_answer(pending, &event);
            },
        }
    }

    /// A pad, key or controller on an app-link action.
    pub(crate) fn trigger_app(&mut self, action: &ActionDef) {
        if !self.app_ready() {
            return self.refuse(action, "App link not connected; nothing sent");
        }
        let request = match &action.kind {
            ActionKind::ToneSlot { slot } => AppRequest::SwitchSlot(*slot),
            ActionKind::MetronomeStart => AppRequest::Metronome(MetronomeRequest::Start),
            ActionKind::MetronomeStop => AppRequest::Metronome(MetronomeRequest::Stop),
            ActionKind::Pedal { .. } => return,
        };
        let Some(id) = self.app_request(request, Pending::Action(action.clone())) else {
            return;
        };
        let report = Report {
            id,
            outcome: Outcome::Queued,
            detail: "Sent over the app link".into(),
            ..Report::refused(id, action, "")
        };
        self.outcomes.insert(action.id.clone(), report.outcome);
        self.last_report = Some(report);
    }
    fn action_answer(&mut self, action: &ActionDef, event: &AppEvent) {
        let id = event.answers().unwrap_or_default();
        let (outcome, detail) = match classify(event) {
            Answer::Applied => (Outcome::Accepted, "Parsed by the guitar".to_string()),
            Answer::Refused(reason) => (Outcome::Refused, reason),
            Answer::Unknown(detail) => (
                Outcome::Uncertain,
                format!("{detail}; outcome unknown, not retried"),
            ),
        };
        let report = Report {
            outcome,
            detail,
            ..Report::refused(id, action, "")
        };
        self.outcomes.insert(action.id.clone(), report.outcome);
        self.last_report = Some(report);
    }

    /// Validate first, then apply each part over a route that exists, in
    /// order, stopping at the first unknown outcome. The pattern is a
    /// reminder; nothing selects it remotely.
    pub(crate) fn load_setup(&mut self, id: &SetupId) {
        let Some(setup) = self.settings.setups.iter().find(|s| &s.id == id).cloned() else {
            self.notice = Some(format!("Setup `{id}` is missing"));
            return;
        };
        if let Some(run) = &self.app.setup_run {
            self.notice = Some(format!("{} is still loading", run.name));
            return;
        }
        if let Err(error) = setup.validate() {
            self.notice = Some(format!("{}: {error}; nothing applied", setup.name));
            return;
        }
        let Setup {
            tone_slot,
            bpm,
            meter,
            ..
        } = setup;
        let mut parts = VecDeque::new();
        if let Some(slot) = tone_slot {
            parts.push_back(Part::Tone(slot));
        }
        if bpm.is_some() || meter.is_some() {
            parts.push_back(Part::Metronome { bpm, meter });
        }
        self.current_setup = Some(setup.id.clone());
        self.app.setup_run = Some(SetupRun {
            name: setup.name.clone(),
            parts,
            results: Vec::new(),
            reminder: setup
                .pattern
                .map(|pattern| format!("pattern reminder: {pattern}")),
            waiting: None,
        });
        self.advance_setup();
    }
    fn advance_setup(&mut self) {
        let ready = self.app_ready();
        let Some(run) = self.app.setup_run.as_mut() else {
            return;
        };
        while let Some(part) = run.parts.pop_front() {
            if !ready {
                let why = if self.app.link.is_none() {
                    "no app link"
                } else {
                    "no route"
                };
                run.results
                    .push(format!("{} skipped ({why})", part.label()));
                continue;
            }
            run.waiting = Some(part.label());
            let progress = format!("{}: sending {}…", run.name, part.label());
            self.notice = Some(progress);
            self.app_request(part.request(), Pending::Setup);
            return;
        }
        let run = self.app.setup_run.take().expect("a run");
        let mut parts = run.results;
        parts.extend(run.reminder);
        if parts.is_empty() {
            parts.push("nothing to apply".into());
        }
        self.notice = Some(format!("{}: {}", run.name, parts.join(" · ")));
    }
    fn setup_answer(&mut self, event: &AppEvent) {
        let Some(run) = self.app.setup_run.as_mut() else {
            return;
        };
        let label = run.waiting.take().unwrap_or_default();
        match classify(event) {
            Answer::Applied => run.results.push(format!("{label} applied")),
            Answer::Refused(reason) => run.results.push(format!("{label} refused ({reason})")),
            Answer::Unknown(detail) => {
                run.results.push(format!("{label} unknown ({detail})"));
                for part in run.parts.drain(..) {
                    run.results.push(format!(
                        "{} not sent (stopped after an unknown outcome)",
                        part.label()
                    ));
                }
            },
        }
        self.advance_setup();
    }
}
