//! Live input admission on the existing midir callback; no renderer or writer.
use super::{Dispatcher, MidiEvent, Outcome, Target, diagnostics};
use ringdown_model::{
    ActionDef, ControllerBinding, ControllerEdges, ControllerEvent, ControllerKind, Edge, Route,
};

/// A controller message as a mapping sees it. Clock and transport are not.
pub fn event(event: MidiEvent) -> Option<ControllerEvent> {
    let (kind, channel, number, value) = match event {
        MidiEvent::NoteOn {
            channel,
            note,
            velocity,
        } => (ControllerKind::Note, channel + 1, note, velocity),
        MidiEvent::NoteOff { channel, note, .. } => (ControllerKind::Note, channel + 1, note, 0),
        MidiEvent::ControlChange {
            channel,
            controller,
            value,
        } => (
            ControllerKind::ControlChange,
            channel + 1,
            controller,
            value,
        ),
        _ => return None,
    };
    Some(ControllerEvent {
        binding: ControllerBinding {
            channel,
            kind,
            number,
        },
        value,
    })
}

#[derive(Default)]
pub(crate) struct Controller {
    epoch: u64,
    active: bool,
    actions: Vec<ActionDef>,
    armed: bool,
    target: Option<Target>,
    edges: ControllerEdges,
    /// A momentary press this gate admitted, with the control that pressed
    /// it. Its release follows that control even across edits and disarming.
    holding: Option<(ActionDef, ControllerBinding)>,
    invalidated: bool,
    /// A stale UI frame cannot rearm a callback which observed a lifetime loss.
    needs_disarm: bool,
    /// A worker completion must not hide a callback refusal before the UI polls.
    notice: Option<String>,
}
impl Controller {
    pub fn armed(&self) -> bool {
        self.armed
    }
    pub fn invalidate(&mut self) {
        self.armed = false;
        self.needs_disarm = true;
        self.invalidated = true;
        self.edges.reset();
    }
    pub fn replace_source(&mut self, active: bool) -> u64 {
        self.invalidate();
        self.epoch = self.epoch.saturating_add(1);
        self.active = active;
        self.epoch
    }
    pub fn take_invalidation(&mut self) -> bool {
        std::mem::take(&mut self.invalidated)
    }
    pub fn take_notice(&mut self) -> Option<String> {
        self.notice.take()
    }
    pub fn configure(&mut self, actions: &[ActionDef], armed: bool, target: Option<Target>) {
        if self.actions != actions || self.target != target {
            self.edges.reset();
            if self.armed {
                self.invalidate();
            }
            self.actions = actions.to_vec();
            self.target = target;
        }
        // The view must acknowledge disarmed before a fresh explicit Arm.
        if !armed {
            self.needs_disarm = false;
        }
        self.armed = armed && self.active && target.is_some() && !self.needs_disarm;
    }
    pub fn receive(&mut self, epoch: u64, midi: MidiEvent, dispatcher: &Dispatcher) {
        diagnostics::record(
            "controller-input",
            None,
            self.target.map(|t| t.revision),
            self.target.and_then(|t| t.generation),
            &[],
            || {
                format!(
                    "{midi:?}; source_epoch={epoch}; active_epoch={}; armed={}",
                    self.epoch, self.armed
                )
            },
        );
        if !self.active || epoch != self.epoch {
            return;
        }
        let Some(event) = event(midi) else { return };
        if !event.pressed()
            && self
                .holding
                .as_ref()
                .is_some_and(|(_, binding)| *binding == event.binding)
        {
            let (action, _) = self.holding.take().unwrap();
            // The release carries the held receiver; a changed one drops it.
            if let Some((report, _)) = dispatcher.release(&action, None) {
                self.decision(&event, &report);
            }
        }
        if self.armed && dispatcher.target() != self.target {
            self.invalidate();
            return;
        }
        match self.edges.observe(&self.actions, event) {
            Ok(Some(Edge::Press(id))) if self.armed => {
                let Some(action) = self.actions.iter().find(|a| a.id == id).cloned() else {
                    return;
                };
                if action.route() != Route::Pedal {
                    // App-link actions belong to the Ringdown session (R3, R6).
                    return;
                }
                let target = self.target.unwrap();
                // Same slot, deadlines, expected receiver and partial-outcome
                // owner as buttons, keyboard and stdio. No callback I/O writer.
                let (report, _) =
                    dispatcher.press(&action, Some((target.revision, target.generation)));
                if report.outcome == Outcome::Queued && dispatcher.held_by(&action) {
                    self.holding = Some((action, event.binding));
                }
                self.decision(&event, &report);
            },
            Err(_) => self.invalidate(),
            _ => {},
        }
    }
    fn decision(&mut self, event: &ControllerEvent, report: &ringdown_model::Report) {
        diagnostics::record(
            "controller-decision",
            Some(report.id),
            self.target.map(|t| t.revision),
            self.target.and_then(|t| t.generation),
            &[],
            || format!("input={event:?}; {}", report.summary()),
        );
        if report.outcome == Outcome::Refused {
            self.notice = Some(format!("Controller input: {}", report.summary()));
        }
    }
}

#[cfg(test)]
mod tests;
