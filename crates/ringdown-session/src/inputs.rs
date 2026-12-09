//! Arming, triggers, keys and learning. One admission gate; nothing replayed.
use super::*;
use ringdown_model::{
    ActionKind, Binding, ControllerEvent, ControllerKind, LearnKind, MappingTarget, MessageKind,
    Route,
};

impl Inner {
    pub(crate) fn arm(&mut self) {
        if self.suspended {
            self.input_notice = Some("Pedal inputs cannot be armed right now".into());
            return;
        }
        let live = self.live();
        if ringdown_model::duplicate_mapping(&live).is_some() {
            self.input_notice = Some("Duplicate input mappings; assign distinct controls".into());
            return;
        }
        let Some(target) = self.pedal.target() else {
            self.input_notice = Some("Select a ready MIDI output before arming inputs".into());
            return;
        };
        let usable = live.iter().any(|action| {
            let mapped = action
                .mapping
                .keyboard
                .as_ref()
                .is_some_and(|key| key.valid())
                || action.mapping.controller.is_some_and(|c| c.valid());
            let sends = match action.route() {
                Route::Pedal => action.binding().is_some_and(|b| b.messages().is_ok()),
                Route::App => self.app.link.is_some(),
                Route::Usb => false,
            };
            mapped && action.mapping_target == MappingTarget::Ringdown && sends
        });
        if !usable {
            self.input_notice =
                Some("Configure an input mapping and enable its output binding first".into());
            return;
        }
        self.learning = None;
        self.armed = true;
        self.armed_target = Some(target);
        self.target = Some(target);
        self.input_notice = Some(
            "Pedal inputs armed. Release a learned controller once before its first trigger."
                .into(),
        );
    }

    pub(crate) fn learn(&mut self, action: ActionId, kind: LearnKind) {
        self.disarm();
        let Some(def) = self.action(&action) else {
            return;
        };
        let notice = match kind {
            LearnKind::Key => {
                "Press a letter/digit or navigation key; Shift/Alt optional. Escape cancels. Ctrl/Cmd shortcuts remain with the app."
            },
            LearnKind::Controller | LearnKind::Binding => {
                if !self.pedal.input_connected() {
                    self.input_notice = Some("Select a MIDI input first".into());
                    return;
                }
                if kind == LearnKind::Binding && def.binding().is_none() {
                    self.input_notice = Some("Only pedal actions have a MIDI binding".into());
                    return;
                }
                // The learning cursor starts at the click: earlier presses
                // are discarded so the first new press is the one learned.
                if self.pedal.input_events().invalidated {
                    self.input_notice =
                        Some("Controller connection changed; start learning again".into());
                    return;
                }
                if kind == LearnKind::Controller {
                    "Press a note or momentary CC control (64–127). Learning sends nothing; release it afterward."
                } else {
                    "Press the pedal switch to capture its message. Learning sends nothing."
                }
            },
        };
        self.learning = Some(Learning { action, kind });
        self.input_notice = Some(notice.into());
    }

    /// Pads always work; keys, controllers and scripts need arming (G8).
    /// The pedal gate's report, when the action reached it.
    pub(crate) fn trigger(
        &mut self,
        id: &ActionId,
        source: Source,
        edge: KeyEdge,
    ) -> Option<Report> {
        let Some(action) = self.action(id) else {
            self.notice = Some(format!("Unknown action `{id}`; nothing sent"));
            return None;
        };
        let target = if source.needs_arming() {
            if !self.armed || self.suspended {
                self.refuse(&action, "Inputs are disarmed; nothing sent");
                return None;
            }
            self.armed_target
        } else {
            None
        };
        match action.route() {
            Route::Pedal => {},
            Route::App if self.app.link.is_none() => {
                self.refuse(&action, "No app link in this build; nothing sent");
                return None;
            },
            Route::App => {
                self.trigger_app(&action);
                return None;
            },
            Route::Usb => {
                self.refuse(&action, "Not available on this route yet; nothing sent");
                return None;
            },
        }
        let report = match (target, edge) {
            // The pad is the old Trigger button: one tap, current receiver.
            (None, _) => self.pedal.trigger(&action),
            (Some(target), KeyEdge::Down) => self.pedal.press(&action, Some(target)),
            (Some(target), _) => self.pedal.trigger_for_target(&action, target),
        };
        self.outcomes.insert(action.id.clone(), report.outcome);
        self.last_report = Some(report.clone());
        Some(report)
    }

    pub(crate) fn release(&mut self, id: &ActionId) {
        let held = self.key_hold.take_if(|(_, held)| &held.id == id);
        if let Some(action) = held.map(|(_, held)| held).or_else(|| self.action(id)) {
            self.release_def(&action);
        }
    }
    fn release_def(&mut self, action: &ActionDef) {
        if let Some(report) = self.pedal.release(action, None) {
            self.outcomes.insert(action.id.clone(), report.outcome);
            self.last_report = Some(report);
        }
    }

    pub(crate) fn key(&mut self, key: &Shortcut, edge: KeyEdge) -> bool {
        // The key that pressed a held momentary action releases it, whatever
        // happened since (disarm, suspend, learning, the action's removal).
        // Modifiers may be let go first, so the key alone matches.
        if edge == KeyEdge::Up {
            if let Some((_, action)) = self.key_hold.take_if(|(held, _)| held.key == key.key) {
                self.release_def(&action);
                return true;
            }
        }
        if self.suspended {
            return false;
        }
        if let Some(learning) = self.learning.clone() {
            if learning.kind != LearnKind::Key {
                return false;
            }
            if matches!(edge, KeyEdge::Down | KeyEdge::Tap) && key.valid() {
                self.capture_key(&learning.action, key);
            }
            return true;
        }
        if !self.armed {
            return false;
        }
        let live = self.live();
        let host = live.iter().find(|action| {
            action.mapping_target == MappingTarget::Host
                && action.mapping.keyboard.as_ref() == Some(key)
        });
        let found = match ringdown_model::keyboard_action(&live, key) {
            Err(error) => {
                self.disarm();
                self.input_notice = Some(error.into());
                return true;
            },
            Ok(found) => found.cloned(),
        };
        if let (None, Some(host)) = (&found, host) {
            if matches!(edge, KeyEdge::Down | KeyEdge::Tap) {
                self.host_events.push(host.id.clone());
            }
            return true;
        }
        let Some(action) = found else {
            return false;
        };
        let target = self.armed_target;
        midi_runtime::diagnostic_history::record(
            "keyboard-input",
            None,
            target.map(|t| t.revision),
            target.and_then(|t| t.generation),
            &[],
            || format!("key={}; edge={edge:?}; action={}", key.label(), action.id),
        );
        match edge {
            // Fresh key-down only; releasing the key permits the next press.
            KeyEdge::Repeat => {},
            KeyEdge::Up => self.release(&action.id),
            KeyEdge::Down => {
                let report = self.trigger(&action.id, Source::Key, edge);
                if action.press == ringdown_model::Press::Momentary
                    && report.is_some_and(|r| r.outcome == Outcome::Queued)
                {
                    self.key_hold = Some((key.clone(), action));
                }
            },
            KeyEdge::Tap => {
                self.trigger(&action.id, Source::Key, edge);
            },
        }
        true
    }

    fn capture_key(&mut self, id: &ActionId, key: &Shortcut) {
        if let Some(other) = self
            .live()
            .into_iter()
            .find(|other| &other.id != id && other.mapping.keyboard.as_ref() == Some(key))
        {
            self.input_notice = Some(format!(
                "That shortcut belongs to {}; choose another",
                other.label
            ));
            return;
        }
        let Some(action) = self.settings.active_mut().and_then(|p| p.action_mut(id)) else {
            return;
        };
        action.mapping.keyboard = Some(key.clone());
        let label = action.label.clone();
        self.disarm();
        self.input_notice = Some(format!(
            "{label} shortcut: {}. Inputs remain disarmed.",
            key.label()
        ));
        self.save();
    }

    /// Learning and host-targeted controllers read the drained history.
    /// Live controller actions were already admitted on the input callback.
    pub(crate) fn poll_inputs(&mut self) {
        let batch = self.pedal.input_events();
        if batch.invalidated {
            self.disarm();
            self.host_held.clear();
            self.input_notice = Some(
                batch
                    .notice
                    .unwrap_or_else(|| "Controller connection changed; inputs disarmed".into()),
            );
            return;
        }
        if let Some(notice) = batch.notice {
            self.input_notice = Some(notice);
        }
        for event in batch.events {
            match self.learning.clone() {
                Some(learning) if event.pressed() => match learning.kind {
                    LearnKind::Controller => self.capture_controller(&learning.action, event),
                    LearnKind::Binding => self.capture_binding(&learning.action, event),
                    LearnKind::Key => {},
                },
                Some(_) => {},
                None => self.host_controller(event),
            }
        }
    }

    fn host_controller(&mut self, event: ControllerEvent) {
        if !event.pressed() {
            self.host_held.retain(|held| *held != event.binding);
            return;
        }
        if !self.armed || self.host_held.contains(&event.binding) {
            return;
        }
        let live = self.live();
        if let Some(action) = live.iter().find(|action| {
            action.mapping_target == MappingTarget::Host
                && action.mapping.controller == Some(event.binding)
        }) {
            let id = action.id.clone();
            self.host_held.push(event.binding);
            self.host_events.push(id);
            return;
        }
        // The gate admits pedal actions on the input callback; app-link
        // actions are the session's (R6). One send per press.
        if let Some(action) = live.iter().find(|action| {
            action.mapping_target == MappingTarget::Ringdown
                && action.route() == Route::App
                && action.mapping.controller == Some(event.binding)
        }) {
            let id = action.id.clone();
            self.host_held.push(event.binding);
            self.trigger(&id, Source::Controller, KeyEdge::Tap);
        }
    }

    fn capture_controller(&mut self, id: &ActionId, event: ControllerEvent) {
        if let Some(other) = self
            .live()
            .into_iter()
            .find(|other| &other.id != id && other.mapping.controller == Some(event.binding))
        {
            self.input_notice = Some(format!(
                "That MIDI control belongs to {}; choose another",
                other.label
            ));
            return;
        }
        let Some(action) = self.settings.active_mut().and_then(|p| p.action_mut(id)) else {
            return;
        };
        action.mapping.controller = Some(event.binding);
        let label = action.label.clone();
        self.disarm();
        self.input_notice = Some(format!(
            "{label} controller: {}. Release it, then arm inputs.",
            event.binding.label()
        ));
        self.save();
    }

    /// A real pedal's press becomes the binding. Enabled state, release
    /// value and delay stay as they were; nothing is sent.
    fn capture_binding(&mut self, id: &ActionId, event: ControllerEvent) {
        let Some(action) = self.settings.active_mut().and_then(|p| p.action_mut(id)) else {
            return;
        };
        let ActionKind::Pedal { binding } = &mut action.kind else {
            return;
        };
        *binding = Binding {
            channel: event.binding.channel,
            kind: match event.binding.kind {
                ControllerKind::Note => MessageKind::NoteOn,
                ControllerKind::ControlChange => MessageKind::ControlChange,
            },
            number: event.binding.number,
            value: event.value,
            ..binding.clone()
        };
        let summary = format!(
            "{} · ch {} · {} · value {}",
            binding.kind.label(),
            binding.channel,
            binding.number,
            binding.value
        );
        let label = action.label.clone();
        self.disarm();
        self.input_notice = Some(format!(
            "{label} binding: {summary}. Learning sent nothing."
        ));
        self.save();
    }
}
