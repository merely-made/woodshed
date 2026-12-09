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
    /// A release that found the one slot busy: its report id and action. It
    /// is admitted once, when the slot frees, unless the hold ends first.
    pending: Option<(u64, ActionDef)>,
}

/// Why an admission queued nothing.
enum Refusal {
    Busy,
    Other(String),
}
const BUSY: &str = "A pedal action is still pending; nothing queued";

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
    /// refused press, a hold that ended when the output changed, or a release
    /// already waiting. A release that finds the slot busy (its own press
    /// still in flight, or another tap) keeps the hold and is admitted once
    /// when the slot frees; it is reported `Queued` meanwhile.
    pub fn release(
        &self,
        action: &ActionDef,
        expected: Option<(u64, Option<u64>)>,
    ) -> Option<(Report, Option<Receiver<Report>>)> {
        self.drop_stale_hold();
        let mut held = self.held.lock().unwrap();
        let hold = held.as_mut().filter(|hold| hold.action == action.id)?;
        if hold.pending.is_some() {
            return None;
        }
        let target = (hold.revision, hold.generation);
        let id = self.next_id();
        if expected.is_some_and(|expected| expected != target) {
            *held = None;
            drop(held);
            return Some(self.refuse(
                id,
                action,
                "Release target changed; release not sent, nothing replayed".into(),
            ));
        }
        let bytes = hold.release.clone();
        match self.try_admit(id, action, Some(target), Gesture::Release(bytes)) {
            Ok((report, rx, request)) => {
                *held = None;
                drop(held);
                self.queue(request);
                Some((report, Some(rx)))
            },
            Err(Refusal::Busy) => {
                hold.pending = Some((id, action.clone()));
                let report = Report {
                    id,
                    action: action.id.clone(),
                    label: action.label.clone(),
                    outcome: Outcome::Queued,
                    accepted_messages: 0,
                    detail: "Release waits for the pending pedal action; sent once when it \
                             completes, never replayed"
                        .into(),
                };
                diagnostics::record("release-pending", Some(id), None, None, &[], || {
                    format!("press={}; {}", hold.press_id, report.summary())
                });
                *self.last.lock().unwrap() = Some(report.clone());
                Some((report, None))
            },
            Err(Refusal::Other(detail)) => {
                *held = None;
                drop(held);
                Some(self.refuse(id, action, detail))
            },
        }
    }
    /// Admit a release that waited for the slot. Called after any request
    /// frees the slot; a hold that ended meanwhile sends nothing.
    fn send_pending_release(&self) {
        self.drop_stale_hold();
        let mut held = self.held.lock().unwrap();
        let Some(hold) = held.as_mut() else { return };
        let Some((id, action)) = hold.pending.clone() else {
            return;
        };
        let target = (hold.revision, hold.generation);
        let bytes = hold.release.clone();
        match self.try_admit(id, &action, Some(target), Gesture::Release(bytes)) {
            Ok((_, _, request)) => {
                *held = None;
                drop(held);
                self.queue(request);
            },
            // Another admission took the slot first; its completion retries.
            Err(Refusal::Busy) => {},
            Err(Refusal::Other(detail)) => {
                *held = None;
                drop(held);
                self.refuse(id, &action, detail);
            },
        }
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
        match self.try_admit(id, action, expected, gesture) {
            Ok((report, rx, request)) => {
                self.queue(request);
                (report, Some(rx))
            },
            Err(Refusal::Busy) => self.refuse(id, action, BUSY.into()),
            Err(Refusal::Other(detail)) => self.refuse(id, action, detail),
        }
    }
    /// Admission without the refusal report or the send, so a release can
    /// tell a busy slot from an ended hold and send after dropping the hold
    /// lock. Never takes the hold lock for a release.
    fn try_admit(
        &self,
        id: u64,
        action: &ActionDef,
        expected: Option<(u64, Option<u64>)>,
        gesture: Gesture,
    ) -> Result<(Report, Receiver<Report>, Request), Refusal> {
        diagnostics::record(
            "admission",
            Some(id),
            expected.map(|t| t.0),
            expected.and_then(|t| t.1),
            &[],
            || format!("action={}; kind={:?}", action.id, action.kind),
        );
        let Some(binding) = action.binding() else {
            return Err(Refusal::Other("Not a pedal action; nothing queued".into()));
        };
        let (messages, release) = match gesture {
            Gesture::Release(bytes) => (vec![bytes], None),
            Gesture::Tap | Gesture::Press => match binding.messages() {
                Err(error) => return Err(Refusal::Other(error)),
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
            return Err(Refusal::Other(
                "Script target changed; request fresh status before another explicit trigger"
                    .into(),
            ));
        }
        if !ready {
            return Err(Refusal::Other(
                "Selected MIDI receiver is not ready; nothing queued".into(),
            ));
        }
        if release.is_some() && self.held.lock().unwrap().is_some() {
            return Err(Refusal::Other(
                "Another momentary action is held; nothing queued".into(),
            ));
        }
        if self
            .busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(Refusal::Busy);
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
                pending: None,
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
            gate: self.clone(),
        };
        Ok((report, rx, request))
    }
    /// Send outside every gate lock: dropping an unreceived Request records a
    /// terminal refusal and frees the gate, so no action is left waiting for
    /// another output lifetime.
    fn queue(&self, request: Request) {
        if let Err(error) = self.tx.send(ClockCmd::Pedal(request)) {
            drop(error);
        }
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
    /// The gate that admitted it: its slot, last report, output readout and
    /// hold, and the release that may be waiting for the slot.
    gate: Dispatcher,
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
                let mut state = self.gate.state.lock().unwrap();
                state.pedal_failure = Some(self.report.clone());
                state.failure(self.report.summary());
            }
            if outcome == Outcome::Refused {
                // A refused press holds nothing; its release is dropped.
                let mut hold = self.gate.held.lock().unwrap();
                if hold.as_ref().is_some_and(|h| h.press_id == self.report.id) {
                    *hold = None;
                }
            }
            *self.gate.last.lock().unwrap() = Some(self.report.clone());
            self.gate.busy.store(false, Ordering::Release);
            let _ = reply.send(self.report.clone());
            self.gate.send_pending_release();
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
mod handle;
pub use handle::PedalHandle;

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
