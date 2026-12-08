//! One admission gate shared by pads, keys, controllers and opt-in scripts.
use super::*;
use ringdown_model::{ActionId, Phase, Press, Route, RouteState};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::time::{Duration, Instant};

/// A momentary press the OS may have accepted, awaiting its release.
pub(crate) struct Held {
    action: ActionId,
    label: String,
    press_id: u64,
    release: Vec<u8>,
    revision: u64,
    generation: Option<u64>,
}

enum Gesture {
    /// Press, then the binding's release after its `release_ms`.
    Tap,
    /// Press only; the release waits for [`Dispatcher::release`].
    Press,
    /// The release bytes frozen when the press was admitted.
    Release(Vec<u8>),
}

#[derive(Clone)]
pub(crate) struct Dispatcher {
    pub tx: Sender<ClockCmd>,
    pub state: Arc<Mutex<OutputState>>,
    pub selection: Arc<AtomicU64>,
    pub busy: Arc<AtomicBool>,
    pub sequence: Arc<AtomicU64>,
    pub last: Arc<Mutex<Option<Report>>>,
    /// The action list scripts may name; the host keeps it current.
    pub actions: Arc<Mutex<Vec<ActionDef>>>,
    pub held: Arc<Mutex<Option<Held>>>,
}
impl Dispatcher {
    pub fn new(
        tx: Sender<ClockCmd>,
        state: Arc<Mutex<OutputState>>,
        selection: Arc<AtomicU64>,
    ) -> Self {
        Self {
            tx,
            state,
            selection,
            busy: Arc::new(AtomicBool::new(false)),
            sequence: Arc::new(AtomicU64::new(0)),
            last: Arc::new(Mutex::new(None)),
            actions: Arc::new(Mutex::new(ringdown_model::Profile::seed().actions)),
            held: Arc::new(Mutex::new(None)),
        }
    }
    pub fn target(&self) -> Option<Target> {
        self.state
            .lock()
            .unwrap()
            .target(self.selection.load(Ordering::Acquire))
    }
    pub fn route(&self) -> RouteState {
        let selection = self.selection.load(Ordering::Acquire);
        let state = self.state.lock().unwrap();
        let phase = if state.target(selection).is_some() {
            Phase::Ready
        } else if state.settled_revision != selection {
            Phase::Connecting
        } else if state.connected.is_some() {
            if state.disconnects > 0 {
                Phase::Lost
            } else {
                Phase::Connecting
            }
        } else {
            Phase::Off
        };
        RouteState {
            route: Route::Pedal,
            phase,
            detail: state
                .status
                .clone()
                .or_else(|| state.error.clone())
                .unwrap_or_default(),
        }
    }
    /// One status projection for scripting and desktop diagnostic exports.
    pub fn status(&self, armed: bool) -> serde_json::Value {
        serde_json::json!({
            "output": self.state.lock().unwrap().clone(),
            "actions": self.actions.lock().unwrap().clone(),
            "pedal": self.last.lock().unwrap().clone(),
            "routes": [self.route()],
            "armed": armed,
            "diagnostics": diagnostics::snapshot(),
        })
    }

    pub fn submit(&self, action: &ActionDef) -> (Report, Option<Receiver<Report>>) {
        self.submit_expected(action, None)
    }
    /// A tap: press, then the release after `release_ms`, whatever the
    /// action's press mode. Scripts and pad clicks use this.
    pub fn submit_expected(
        &self,
        action: &ActionDef,
        expected: Option<(u64, Option<u64>)>,
    ) -> (Report, Option<Receiver<Report>>) {
        self.admit(action, expected, Gesture::Tap)
    }
    /// Key or pad down. A tap for `Press::Tap`; press only for momentary.
    pub fn press(
        &self,
        action: &ActionDef,
        expected: Option<(u64, Option<u64>)>,
    ) -> (Report, Option<Receiver<Report>>) {
        match action.press {
            Press::Tap => self.admit(action, expected, Gesture::Tap),
            Press::Momentary => self.admit(action, expected, Gesture::Press),
        }
    }
    /// Key or pad up: the second admission of a momentary action. `None` when
    /// nothing is held for it: a tap, a press without a release message, a
    /// refused press, or a hold that ended when the output changed.
    pub fn release(
        &self,
        action: &ActionDef,
        expected: Option<(u64, Option<u64>)>,
    ) -> Option<(Report, Option<Receiver<Report>>)> {
        self.drop_stale_hold();
        let held = {
            let mut held = self.held.lock().unwrap();
            if held.as_ref()?.action != action.id {
                return None;
            }
            held.take()?
        };
        let target = (held.revision, held.generation);
        if expected.is_some_and(|expected| expected != target) {
            return Some(self.refuse(
                self.next_id(),
                action,
                "Release target changed; release not sent, nothing replayed".into(),
            ));
        }
        Some(self.admit(action, Some(target), Gesture::Release(held.release)))
    }
    pub fn held_by(&self, action: &ActionDef) -> bool {
        self.held
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|held| held.action == action.id)
    }
    /// End a hold whose receiver is gone. Its release is never sent to a
    /// replacement and its press is never repeated. True when one ended.
    pub fn drop_stale_hold(&self) -> bool {
        let current = self.target();
        let mut held = self.held.lock().unwrap();
        let Some(hold) = held.as_ref() else {
            return false;
        };
        let target = Target {
            revision: hold.revision,
            generation: hold.generation,
        };
        if current == Some(target) {
            return false;
        }
        let hold = held.take().unwrap();
        drop(held);
        let report = Report {
            id: self.next_id(),
            action: hold.action,
            label: hold.label,
            outcome: Outcome::Refused,
            accepted_messages: 0,
            detail: "Output changed while held; release not sent, press not repeated".into(),
        };
        diagnostics::record(
            "hold-ended",
            Some(report.id),
            Some(hold.revision),
            hold.generation,
            &[],
            || format!("press={}; {}", hold.press_id, report.summary()),
        );
        *self.last.lock().unwrap() = Some(report);
        true
    }

    fn next_id(&self) -> u64 {
        self.sequence.fetch_add(1, Ordering::Relaxed) + 1
    }
    fn refuse(
        &self,
        id: u64,
        action: &ActionDef,
        detail: String,
    ) -> (Report, Option<Receiver<Report>>) {
        let report = Report::refused(id, action, detail);
        diagnostics::record("refused", Some(id), None, None, &[], || report.summary());
        *self.last.lock().unwrap() = Some(report.clone());
        (report, None)
    }
    fn admit(
        &self,
        action: &ActionDef,
        expected: Option<(u64, Option<u64>)>,
        gesture: Gesture,
    ) -> (Report, Option<Receiver<Report>>) {
        let id = self.next_id();
        diagnostics::record(
            "admission",
            Some(id),
            expected.map(|t| t.0),
            expected.and_then(|t| t.1),
            &[],
            || format!("action={}; kind={:?}", action.id, action.kind),
        );
        let Some(binding) = action.binding() else {
            return self.refuse(id, action, "Not a pedal action; nothing queued".into());
        };
        let (messages, release) = match gesture {
            Gesture::Release(bytes) => (vec![bytes], None),
            Gesture::Tap | Gesture::Press => match binding.messages() {
                Err(error) => return self.refuse(id, action, error),
                Ok(mut messages) if matches!(gesture, Gesture::Press) => {
                    let release = messages.get(1).cloned();
                    messages.truncate(1);
                    (messages, release)
                },
                Ok(messages) => (messages, None),
            },
        };
        let revision = self.selection.load(Ordering::Acquire);
        let (ready, generation) = {
            let state = self.state.lock().unwrap();
            (state.ready && state.revision == revision, state.generation)
        };
        if expected.is_some_and(|target| target != (revision, generation)) {
            return self.refuse(
                id,
                action,
                "Script target changed; request fresh status before another explicit trigger"
                    .into(),
            );
        }
        if !ready {
            return self.refuse(
                id,
                action,
                "Selected MIDI receiver is not ready; nothing queued".into(),
            );
        }
        if release.is_some() && self.held.lock().unwrap().is_some() {
            return self.refuse(
                id,
                action,
                "Another momentary action is held; nothing queued".into(),
            );
        }
        if self
            .busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return self.refuse(
                id,
                action,
                "A pedal action is still pending; nothing queued".into(),
            );
        }
        for (index, bytes) in messages.iter().enumerate() {
            diagnostics::record(
                "planned-message",
                Some(id),
                Some(revision),
                generation,
                bytes,
                || format!("index={index}; action={}", action.id),
            );
        }
        let report = Report {
            id,
            action: action.id.clone(),
            label: action.label.clone(),
            outcome: Outcome::Queued,
            accepted_messages: 0,
            detail: "Admitted for the current receiver only".into(),
        };
        *self.last.lock().unwrap() = Some(report.clone());
        if let Some(release) = release {
            *self.held.lock().unwrap() = Some(Held {
                action: action.id.clone(),
                label: action.label.clone(),
                press_id: id,
                release,
                revision,
                generation,
            });
        }
        let (reply, rx) = sync_channel(1);
        let request = Request {
            report: report.clone(),
            messages,
            revision,
            generation,
            release_delay: Duration::from_millis(binding.release_ms.into()),
            due: Instant::now(),
            expires: Instant::now() + Duration::from_millis(100),
            reply: Some(reply),
            busy: self.busy.clone(),
            last: self.last.clone(),
            output: self.state.clone(),
            hold: self.held.clone(),
        };
        // Dropping an unreceived Request records a terminal refusal and frees
        // the gate; no action can be left waiting for another output lifetime.
        if let Err(error) = self.tx.send(ClockCmd::Pedal(request)) {
            drop(error);
        }
        (report, Some(rx))
    }
}

pub(crate) struct Request {
    pub report: Report,
    pub messages: Vec<Vec<u8>>,
    pub revision: u64,
    pub generation: Option<u64>,
    /// Gap between consecutive messages of one admission (the binding's
    /// `release_ms`). Scheduled in the worker so the gap does not block clock.
    pub release_delay: Duration,
    pub due: Instant,
    pub expires: Instant,
    reply: Option<SyncSender<Report>>,
    busy: Arc<AtomicBool>,
    last: Arc<Mutex<Option<Report>>>,
    output: Arc<Mutex<OutputState>>,
    hold: Arc<Mutex<Option<Held>>>,
}
impl Request {
    pub fn finish(&mut self, outcome: Outcome, detail: impl Into<String>) {
        self.report.outcome = outcome;
        self.report.detail = detail.into();
        diagnostics::record(
            "terminal",
            Some(self.report.id),
            Some(self.revision),
            self.generation,
            &[],
            || self.report.summary(),
        );
        if let Some(reply) = self.reply.take() {
            if outcome == Outcome::Uncertain {
                let mut state = self.output.lock().unwrap();
                state.pedal_failure = Some(self.report.clone());
                state.failure(self.report.summary());
            }
            if outcome == Outcome::Refused {
                // A refused press holds nothing; its release is dropped.
                let mut hold = self.hold.lock().unwrap();
                if hold.as_ref().is_some_and(|h| h.press_id == self.report.id) {
                    *hold = None;
                }
            }
            *self.last.lock().unwrap() = Some(self.report.clone());
            self.busy.store(false, Ordering::Release);
            let _ = reply.send(self.report.clone());
        }
    }
    pub fn cancel(&mut self, detail: &str) {
        let outcome = if self.report.accepted_messages == 0 {
            Outcome::Refused
        } else {
            Outcome::Uncertain
        };
        self.finish(outcome, detail);
    }
}
impl Drop for Request {
    fn drop(&mut self) {
        if self.reply.is_some() {
            self.cancel("Output worker closed; action not replayed");
        }
    }
}

/// What a host or the Ringdown session holds: the one admission gate and the
/// live controller gate of the process's MIDI owner. Cloning shares both.
#[derive(Clone)]
pub struct PedalHandle {
    pub(crate) dispatcher: Dispatcher,
    pub(crate) controller: Arc<Mutex<controller::Controller>>,
    /// Set once the opt-in stdio script channel starts.
    pub(crate) scripts: Arc<AtomicBool>,
    pub(crate) diagnostics: Arc<Mutex<Option<crate::diagnostic_status::Cache>>>,
}
impl PedalHandle {
    pub(crate) fn new(
        dispatcher: Dispatcher,
        controller: Arc<Mutex<controller::Controller>>,
    ) -> Self {
        Self {
            dispatcher,
            controller,
            scripts: Arc::new(AtomicBool::new(false)),
            diagnostics: Arc::new(Mutex::new(None)),
        }
    }
    /// Controller history since the last call, for learning and display,
    /// with any input or receiver lifetime change. Never dispatches: live
    /// controller actions already went through the callback-side gate.
    pub fn input_events(&self) -> ringdown_model::ControllerBatch {
        self.controller.lock().unwrap().drain()
    }
    /// Whether a MIDI input is open for controller mappings and learning.
    pub fn input_connected(&self) -> bool {
        self.controller.lock().unwrap().active()
    }
    /// Whether the opt-in stdio script channel is running.
    pub fn scripts_enabled(&self) -> bool {
        self.scripts.load(Ordering::Acquire)
    }
    /// The list scripts may name and status reports. Configuration only:
    /// nothing is sent.
    pub fn set_actions(&self, actions: &[ActionDef]) {
        let mut current = self.dispatcher.actions.lock().unwrap();
        if current.as_slice() != actions {
            *current = actions.to_vec();
        }
    }
    pub fn actions(&self) -> Vec<ActionDef> {
        self.dispatcher.actions.lock().unwrap().clone()
    }
    /// One explicit tap, never retained for a future connection.
    pub fn trigger(&self, action: &ActionDef) -> Report {
        self.dispatcher.submit(action).0
    }
    /// A tap addressed to the receiver the input was armed for.
    pub fn trigger_for_target(&self, action: &ActionDef, target: Target) -> Report {
        let report = self
            .dispatcher
            .submit_expected(action, Some((target.revision, target.generation)))
            .0;
        diagnostics::record(
            "desktop-decision",
            Some(report.id),
            Some(target.revision),
            target.generation,
            &[],
            || report.summary(),
        );
        report
    }
    /// Key or pad down; see [`ringdown_model::Press`].
    pub fn press(&self, action: &ActionDef, target: Option<Target>) -> Report {
        self.dispatcher
            .press(action, target.map(|t| (t.revision, t.generation)))
            .0
    }
    /// Key or pad up. `None` when nothing was held for this action.
    pub fn release(&self, action: &ActionDef, target: Option<Target>) -> Option<Report> {
        self.dispatcher
            .release(action, target.map(|t| (t.revision, t.generation)))
            .map(|(report, _)| report)
    }
    /// Prepare the live controller gate. Learning and history polling do not
    /// authorize actions. Arming and target identity are live, never saved.
    pub fn configure_inputs(&self, actions: &[ActionDef], armed: bool, target: Option<Target>) {
        self.controller
            .lock()
            .unwrap()
            .configure(actions, armed, target);
    }
    /// Actual receiver identity, independent of the pending-action slot.
    pub fn target(&self) -> Option<Target> {
        self.dispatcher.target()
    }
    pub fn report(&self) -> Option<Report> {
        self.dispatcher.last.lock().unwrap().clone()
    }
    pub fn route(&self) -> RouteState {
        self.dispatcher.route()
    }
    /// Whether the live controller gate is armed right now.
    pub fn armed(&self) -> bool {
        self.controller.lock().unwrap().armed()
    }
    pub fn busy(&self) -> bool {
        self.dispatcher.busy.load(Ordering::Acquire)
    }
    pub fn status(&self) -> serde_json::Value {
        self.dispatcher.status(self.armed())
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn fixture() -> (Dispatcher, std::sync::mpsc::Receiver<ClockCmd>) {
    let (tx, rx) = channel();
    let dispatcher = Dispatcher::new(
        tx,
        Arc::new(Mutex::new(OutputState {
            connected: Some("fixture".into()),
            revision: 1,
            settled_revision: 1,
            ready: true,
            generation: Some(7),
            ..Default::default()
        })),
        Arc::new(AtomicU64::new(1)),
    );
    (dispatcher, rx)
}
/// A seed action with an enabled binding, for admission fixtures.
#[cfg(test)]
pub(crate) fn action(id: &str, binding: ringdown_model::Binding) -> ActionDef {
    let mut def = ringdown_model::Profile::seed()
        .actions
        .into_iter()
        .find(|a| a.id.as_str() == id)
        .unwrap();
    *def.binding_mut().unwrap() = binding;
    def
}
#[cfg(test)]
mod tests;
