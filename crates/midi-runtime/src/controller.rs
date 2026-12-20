use super::{Dispatcher, MidiEvent, Outcome, Target, diagnostics};
use ringdown_model::{
    ActionDef, ControllerBatch, ControllerBinding, ControllerEdges, ControllerEvent,
    ControllerKind, Edge, Route,
};
use std::collections::VecDeque;

pub(crate) const HISTORY: usize = 1024;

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
    holding: Option<(ActionDef, ControllerBinding)>,
    invalidated: bool,
    needs_disarm: bool,
    notice: Option<String>,
    history: VecDeque<ControllerEvent>,
    overflowed: bool,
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
    pub fn lost(&mut self, dispatcher: &Dispatcher) {
        self.replace_source(false, dispatcher);
        self.lost = true;
    }
    fn end_hold(&mut self, dispatcher: &Dispatcher) {
        let Some((action, binding)) = self.holding.take() else {
            return;
        };
        if let Some((report, _)) = dispatcher.release(&action, None) {
            let event = ControllerEvent { binding, value: 0 };
            self.decision(&event, &report);
        }
    }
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
                    return;
                }
                let target = self.target.unwrap();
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
