// SPDX-License-Identifier: MPL-2.0
//! Prepared input mappings and momentary-controller edges. No device or writer.
use crate::{ActionDef, ActionId, Press};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shortcut {
    /// Lowercase ASCII letter/digit, or a supported navigation key name.
    pub key: String,
    pub shift: bool,
    pub alt: bool,
}
impl Shortcut {
    pub fn valid(&self) -> bool {
        (self.key.len() == 1
            && self
                .key
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
            || matches!(
                self.key.as_str(),
                "ArrowLeft"
                    | "ArrowRight"
                    | "ArrowUp"
                    | "ArrowDown"
                    | "PageUp"
                    | "PageDown"
                    | "Home"
                    | "End"
            )
    }
    pub fn label(&self) -> String {
        format!(
            "{}{}{}",
            if self.alt { "Alt+" } else { "" },
            if self.shift { "Shift+" } else { "" },
            self.key
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ControllerKind {
    #[default]
    Note,
    ControlChange,
}
impl ControllerKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Note => "Note",
            Self::ControlChange => "CC",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControllerBinding {
    pub channel: u8,
    pub kind: ControllerKind,
    pub number: u8,
}
impl ControllerBinding {
    pub fn valid(self) -> bool {
        (1..=16).contains(&self.channel) && self.number <= 127
    }
    pub fn label(self) -> String {
        format!(
            "Ch {} · {} {}",
            self.channel,
            self.kind.label(),
            self.number
        )
    }
}
#[derive(Clone, Copy, Debug)]
pub struct ControllerEvent {
    pub binding: ControllerBinding,
    pub value: u8,
}
impl ControllerEvent {
    pub fn pressed(self) -> bool {
        match self.binding.kind {
            ControllerKind::Note => self.value > 0,
            ControllerKind::ControlChange => self.value >= 64,
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Mapping {
    pub keyboard: Option<Shortcut>,
    pub controller: Option<ControllerBinding>,
}

/// Who consumes an action's keyboard and controller mapping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MappingTarget {
    /// Ringdown dispatches the action itself.
    #[default]
    Ringdown,
    /// Reported to the host to route; never dispatched by Ringdown.
    Host,
}

/// A fresh controller transition for one Ringdown-targeted action.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edge {
    Press(ActionId),
    /// Reported only for [`Press::Momentary`] actions whose press was reported.
    Release(ActionId),
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct Slot {
    /// Unknown/held until an actual release is observed.
    released: bool,
    /// A press was reported and its release has not been seen yet.
    pressed: bool,
}

#[derive(Default)]
pub struct ControllerEdges {
    mappings: Vec<(ActionId, Mapping, MappingTarget, Press)>,
    /// Unknown/held until an actual release is observed. Changes and gaps cannot
    /// turn a held control into a new press. No held state is persisted.
    slots: Vec<Slot>,
}
impl ControllerEdges {
    pub fn reset(&mut self) {
        self.slots
            .iter_mut()
            .for_each(|slot| *slot = Slot::default());
    }
    /// Observe one live controller message against the whole action list.
    ///
    /// # Errors
    /// Refuses while two actions share a keyboard or controller mapping.
    pub fn observe(
        &mut self,
        actions: &[ActionDef],
        event: ControllerEvent,
    ) -> Result<Option<Edge>, &'static str> {
        let same = self.mappings.len() == actions.len()
            && self.mappings.iter().zip(actions).all(|(old, new)| {
                old.0 == new.id
                    && old.1 == new.mapping
                    && old.2 == new.mapping_target
                    && old.3 == new.press
            });
        if !same {
            self.mappings = actions
                .iter()
                .map(|a| (a.id.clone(), a.mapping.clone(), a.mapping_target, a.press))
                .collect();
            self.slots = vec![Slot::default(); actions.len()];
        }
        if !event.binding.valid() || event.value > 127 {
            return Ok(None);
        }
        if crate::duplicate_mapping(actions).is_some() {
            return Err("Duplicate input mappings; inputs disarmed");
        }
        for (index, (id, mapping, target, press)) in self.mappings.iter().enumerate() {
            if *target != MappingTarget::Ringdown || mapping.controller != Some(event.binding) {
                continue;
            }
            let slot = &mut self.slots[index];
            if !event.pressed() {
                slot.released = true;
                let was_pressed = std::mem::take(&mut slot.pressed);
                return Ok(
                    (was_pressed && *press == Press::Momentary).then(|| Edge::Release(id.clone()))
                );
            }
            let fresh = std::mem::replace(&mut slot.released, false);
            slot.pressed |= fresh;
            return Ok(fresh.then(|| Edge::Press(id.clone())));
        }
        Ok(None)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Target {
    pub revision: u64,
    pub generation: Option<u64>,
}
#[derive(Default)]
pub struct ControllerBatch {
    pub events: Vec<ControllerEvent>,
    /// Input disappearance, history overflow/reset or a fresh source lifetime.
    pub invalidated: bool,
    pub notice: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Profile;
    fn event(kind: ControllerKind, value: u8) -> ControllerEvent {
        ControllerEvent {
            binding: ControllerBinding {
                channel: 1,
                kind,
                number: 67,
            },
            value,
        }
    }
    fn id(text: &str) -> ActionId {
        ActionId::new(text).unwrap()
    }
    fn press(text: &str) -> Option<Edge> {
        Some(Edge::Press(id(text)))
    }
    fn mapping<'a>(profile: &'a mut Profile, action: &str) -> &'a mut Mapping {
        &mut profile.action_mut(&id(action)).unwrap().mapping
    }
    #[test]
    fn controller_hold_repeats_once_per_release_and_fresh_press() {
        for kind in [ControllerKind::Note, ControllerKind::ControlChange] {
            let mut profile = Profile::seed();
            mapping(&mut profile, "effect-next").controller = Some(event(kind, 127).binding);
            let actions = &profile.actions;
            let mut edges = ControllerEdges::default();
            // A held control at startup/configuration cannot turn into a press.
            for _ in 0..64 {
                assert_eq!(edges.observe(actions, event(kind, 127)).unwrap(), None);
            }
            assert_eq!(edges.observe(actions, event(kind, 0)).unwrap(), None);
            assert_eq!(
                edges.observe(actions, event(kind, 127)).unwrap(),
                press("effect-next")
            );
            for _ in 0..64 {
                assert_eq!(edges.observe(actions, event(kind, 100)).unwrap(), None);
            }
            assert_eq!(edges.observe(actions, event(kind, 0)).unwrap(), None);
            assert_eq!(
                edges.observe(actions, event(kind, 127)).unwrap(),
                press("effect-next")
            );
        }
    }
    #[test]
    fn mapping_change_reset_and_duplicates_do_not_rearm_a_held_controller() {
        let e = event(ControllerKind::ControlChange, 127);
        let mut profile = Profile::seed();
        mapping(&mut profile, "effect-next").controller = Some(e.binding);
        let mut edges = ControllerEdges::default();
        assert_eq!(
            edges
                .observe(&profile.actions, ControllerEvent { value: 0, ..e })
                .unwrap(),
            None
        );
        edges.reset();
        assert_eq!(edges.observe(&profile.actions, e).unwrap(), None);
        mapping(&mut profile, "effect-previous").controller = Some(e.binding);
        assert!(edges.observe(&profile.actions, e).is_err());
        mapping(&mut profile, "effect-previous").controller = None;
        assert_eq!(edges.observe(&profile.actions, e).unwrap(), None);
    }
    #[test]
    fn cc_threshold_and_channel_number_isolation() {
        let e = event(ControllerKind::ControlChange, 127);
        let mut profile = Profile::seed();
        mapping(&mut profile, "effect-previous").controller = Some(e.binding);
        let actions = &profile.actions;
        let mut edges = ControllerEdges::default();
        assert_eq!(
            edges
                .observe(actions, ControllerEvent { value: 63, ..e })
                .unwrap(),
            None
        );
        let other = ControllerEvent {
            binding: ControllerBinding {
                channel: 2,
                ..e.binding
            },
            ..e
        };
        assert_eq!(edges.observe(actions, other).unwrap(), None);
        assert_eq!(
            edges
                .observe(actions, ControllerEvent { value: 64, ..e })
                .unwrap(),
            press("effect-previous")
        );
        assert_eq!(edges.observe(actions, e).unwrap(), None);
    }
    #[test]
    fn keyboard_exact_modifiers_and_duplicate_mapping_refusal() {
        let key = Shortcut {
            key: "n".into(),
            shift: false,
            alt: true,
        };
        let mut profile = Profile::seed();
        mapping(&mut profile, "effect-next").keyboard = Some(key.clone());
        let found = crate::keyboard_action(&profile.actions, &key).unwrap();
        assert_eq!(found.map(|a| a.id.as_str()), Some("effect-next"));
        assert!(
            crate::keyboard_action(
                &profile.actions,
                &Shortcut {
                    alt: false,
                    ..key.clone()
                }
            )
            .unwrap()
            .is_none()
        );
        mapping(&mut profile, "effect-previous").keyboard = Some(key.clone());
        assert!(crate::keyboard_action(&profile.actions, &key).is_err());
        assert!(
            !Shortcut {
                key: "Escape".into(),
                ..key
            }
            .valid()
        );
    }
    #[test]
    fn momentary_controller_reports_release_only_after_its_press() {
        let e = event(ControllerKind::Note, 127);
        let mut profile = Profile::seed();
        let action = profile.action_mut(&id("effect-on-off")).unwrap();
        action.press = Press::Momentary;
        action.mapping.controller = Some(e.binding);
        let mut edges = ControllerEdges::default();
        // Unknown initial hold: neither press nor release is reported.
        assert_eq!(edges.observe(&profile.actions, e).unwrap(), None);
        let up = ControllerEvent { value: 0, ..e };
        assert_eq!(edges.observe(&profile.actions, up).unwrap(), None);
        assert_eq!(
            edges.observe(&profile.actions, e).unwrap(),
            press("effect-on-off")
        );
        assert_eq!(
            edges.observe(&profile.actions, up).unwrap(),
            Some(Edge::Release(id("effect-on-off")))
        );
        assert_eq!(edges.observe(&profile.actions, up).unwrap(), None);
    }
    #[test]
    fn host_targeted_mappings_are_not_dispatched() {
        let e = event(ControllerKind::Note, 127);
        let mut profile = Profile::seed();
        let action = profile.action_mut(&id("effect-next")).unwrap();
        action.mapping.controller = Some(e.binding);
        action.mapping_target = MappingTarget::Host;
        let mut edges = ControllerEdges::default();
        let up = ControllerEvent { value: 0, ..e };
        assert_eq!(edges.observe(&profile.actions, up).unwrap(), None);
        assert_eq!(edges.observe(&profile.actions, e).unwrap(), None);
    }
}
