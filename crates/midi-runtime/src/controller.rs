//! Live input admission on the existing midir callback; no renderer or writer.
use super::{Dispatcher, MidiEvent, Outcome, Target, diagnostics};
use ringdown_model::{
    ActionDef, ControllerBatch, ControllerBinding, ControllerEdges, ControllerEvent,
    ControllerKind, Edge, Route,
};
use std::collections::VecDeque;

/// Controller presses kept for learning between two session polls.
pub(crate) const HISTORY: usize = 1024;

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
    /// Every live controller message of the current source, for learning and
    /// display only. Draining it never dispatches anything.
    history: VecDeque<ControllerEvent>,
    overflowed: bool,
    /// The input disappeared since the last drain.
    lost: bool,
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
    /// A new input (or none) replaces the current one. A hold the old input
    /// started ends here: its release is sent (or waits for its own press),
    /// so a lost control cannot leave the guitar pressed.
    pub fn replace_source(&mut self, active: bool, dispatcher: &Dispatcher) -> u64 {
        self.end_hold(dispatcher);
        self.invalidate();
        self.history.clear();
        self.overflowed = false;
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
    pub fn active(&self) -> bool {
        self.active
    }
    /// The input went away under the host: same as a source change, with
    /// the notice the old desktop panel showed.
    pub fn lost(&mut self, dispatcher: &Dispatcher) {
        self.replace_source(false, dispatcher);
        self.lost = true;
    }
    /// Release the momentary action this input pressed, if any. Nothing is
    /// sent when the press was refused or the receiver changed.
    fn end_hold(&mut self, dispatcher: &Dispatcher) {
        let Some((action, binding)) = self.holding.take() else {
            return;
        };
        if let Some((report, _)) = dispatcher.release(&action, None) {
            let event = ControllerEvent { binding, value: 0 };
            self.decision(&event, &report);
        }
    }
    /// History since the last drain, plus any lifetime change. Preparation
    /// and display only: live dispatch already happened in [`Self::receive`].
    pub fn drain(&mut self) -> ControllerBatch {
        let mut batch = ControllerBatch {
            events: self.history.drain(..).collect(),
            ..Default::default()
        };
        if std::mem::take(&mut self.lost) {
            batch.notice = Some(
                "MIDI controller disconnected; inputs disarmed. Reopen the input explicitly."
                    .into(),
            );
        }
        if std::mem::take(&mut self.overflowed) {
            self.invalidate();
            batch.events.clear();
            batch.notice.get_or_insert_with(|| {
                "MIDI controller history overflow/reset; inputs disarmed".into()
            });
        }
        if self.take_invalidation() {
            batch.invalidated = true;
            batch.notice.get_or_insert_with(|| {
                "Controller/receiver lifetime changed; inputs disarmed".into()
            });
        }
        if let Some(notice) = self.take_notice() {
            batch.notice.get_or_insert(notice);
        }
        batch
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
        if self.history.len() == HISTORY {
            self.history.pop_front();
            self.overflowed = true;
        }
        self.history.push_back(event);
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
