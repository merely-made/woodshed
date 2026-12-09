//! The handle hosts and the Ringdown session hold over the one gate.
use super::*;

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
