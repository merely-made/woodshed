use super::*;

#[derive(Clone)]
pub struct PedalHandle {
    pub(crate) dispatcher: Dispatcher,
    pub(crate) controller: Arc<Mutex<controller::Controller>>,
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
    pub fn input_events(&self) -> ringdown_model::ControllerBatch {
        self.controller.lock().unwrap().drain()
    }
    pub fn input_connected(&self) -> bool {
        self.controller.lock().unwrap().active()
    }
    pub fn scripts_enabled(&self) -> bool {
        self.scripts.load(Ordering::Acquire)
    }
    pub fn set_actions(&self, actions: &[ActionDef]) {
        let mut current = self.dispatcher.actions.lock().unwrap();
        if current.as_slice() != actions {
            *current = actions.to_vec();
        }
    }
    pub fn actions(&self) -> Vec<ActionDef> {
        self.dispatcher.actions.lock().unwrap().clone()
    }
    pub fn trigger(&self, action: &ActionDef) -> Report {
        self.dispatcher.submit(action).0
    }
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
    pub fn press(&self, action: &ActionDef, target: Option<Target>) -> Report {
        self.dispatcher
            .press(action, target.map(|t| (t.revision, t.generation)))
            .0
    }
    pub fn release(&self, action: &ActionDef, target: Option<Target>) -> Option<Report> {
        self.dispatcher
            .release(action, target.map(|t| (t.revision, t.generation)))
            .map(|(report, _)| report)
    }
    pub fn configure_inputs(&self, actions: &[ActionDef], armed: bool, target: Option<Target>) {
        self.controller
            .lock()
            .unwrap()
            .configure(actions, armed, target);
    }
    pub fn target(&self) -> Option<Target> {
        self.dispatcher.target()
    }
    pub fn report(&self) -> Option<Report> {
        self.dispatcher.last.lock().unwrap().clone()
    }
    pub fn route(&self) -> RouteState {
        self.dispatcher.route()
    }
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
