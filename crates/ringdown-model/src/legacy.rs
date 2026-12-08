// SPDX-License-Identifier: MPL-2.0
//! The two-action pedal bindings Woodshed stored before actions were data.
//!
//! Real user data, not a code path: Woodshed's settings still hold this shape
//! until its Guitar section lands (GUI plan R3), and the one-time import into
//! Ringdown settings reads it after that. [`Bindings::profile`] is that
//! conversion. Everything else here delegates to the data-defined rules.
use crate::{ActionDef, ActionId, Binding, Mapping, Profile};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Action {
    EffectNext,
    EffectPrevious,
}
impl Action {
    pub const ALL: [Self; 2] = [Self::EffectPrevious, Self::EffectNext];
    pub fn label(self) -> &'static str {
        match self {
            Self::EffectNext => "Effect Next",
            Self::EffectPrevious => "Effect Previous",
        }
    }
    /// The seed action this one became; also its stdio wire spelling.
    ///
    /// # Panics
    /// Never: both ids are literal slugs.
    pub fn id(self) -> ActionId {
        ActionId::new(match self {
            Self::EffectNext => "effect-next",
            Self::EffectPrevious => "effect-previous",
        })
        .expect("seed id")
    }
    pub fn from_id(id: &ActionId) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.id() == *id)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Mappings {
    pub effect_next: Mapping,
    pub effect_previous: Mapping,
}
impl Mappings {
    pub fn get(&self, action: Action) -> &Mapping {
        match action {
            Action::EffectNext => &self.effect_next,
            Action::EffectPrevious => &self.effect_previous,
        }
    }
    pub fn get_mut(&mut self, action: Action) -> &mut Mapping {
        match action {
            Action::EffectNext => &mut self.effect_next,
            Action::EffectPrevious => &mut self.effect_previous,
        }
    }
    fn actions(&self) -> Vec<ActionDef> {
        Action::ALL
            .into_iter()
            .map(|action| ActionDef {
                mapping: self.get(action).clone(),
                ..ActionDef::pedal(action.id().as_str(), action.label())
            })
            .collect()
    }
    /// # Errors
    /// Refuses when both actions hold the key.
    pub fn keyboard_action(&self, key: &crate::Shortcut) -> Result<Option<Action>, &'static str> {
        let actions = self.actions();
        Ok(crate::keyboard_action(&actions, key)?.and_then(|def| Action::from_id(&def.id)))
    }
    pub fn conflict(&self) -> bool {
        crate::duplicate_mapping(&self.actions()).is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bindings {
    pub inputs: Mappings,
    pub effect_next: Binding,
    pub effect_previous: Binding,
}
impl Bindings {
    pub fn get(&self, action: Action) -> &Binding {
        match action {
            Action::EffectNext => &self.effect_next,
            Action::EffectPrevious => &self.effect_previous,
        }
    }
    pub fn get_mut(&mut self, action: Action) -> &mut Binding {
        match action {
            Action::EffectNext => &mut self.effect_next,
            Action::EffectPrevious => &mut self.effect_previous,
        }
    }
    /// The seed profile with `effect-next` and `effect-previous` carrying
    /// these bindings and mappings. The import a Ringdown settings file
    /// starts from when Woodshed held non-default pedal bindings.
    ///
    /// # Panics
    /// Never: both actions are pedal actions in the seed.
    pub fn profile(&self) -> Profile {
        let mut profile = Profile::seed();
        for action in Action::ALL {
            let def = profile.action_mut(&action.id()).expect("seed action");
            *def.binding_mut().expect("seed pedal") = self.get(action).clone();
            def.mapping = self.inputs.get(action).clone();
        }
        profile
    }
    /// One action as the dispatcher admits it.
    ///
    /// # Panics
    /// Never: the definition is built as a pedal action here.
    pub fn action_def(&self, action: Action) -> ActionDef {
        let mut def = ActionDef::pedal(action.id().as_str(), action.label());
        *def.binding_mut().expect("pedal") = self.get(action).clone();
        def.mapping = self.inputs.get(action).clone();
        def
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ControllerBinding, ControllerKind, MessageKind, Shortcut};

    /// Woodshed's stored `midi_pedal` before release delays were a setting.
    const OLD: &str = r#"{
        "inputs": {
            "effect_next": {"keyboard": {"key": "n", "shift": false, "alt": true}, "controller": null},
            "effect_previous": {"keyboard": null,
                "controller": {"channel": 3, "kind": "note", "number": 36}}
        },
        "effect_next": {"enabled": true, "channel": 16, "kind": "note-on", "number": 127,
            "value": 64, "release": 0},
        "effect_previous": {"enabled": true, "channel": 1, "kind": "program-change",
            "number": 5, "value": 0, "release": null}
    }"#;

    #[test]
    fn stored_bindings_import_into_the_seed_profile() {
        let old: Bindings = serde_json::from_str(OLD).unwrap();
        assert_eq!(old.effect_next.release_ms, 50);
        let profile = old.profile();
        assert_eq!(profile.actions.len(), 11);
        assert_eq!(profile.validate(), Ok(()));
        let next = profile.action(&Action::EffectNext.id()).unwrap();
        assert_eq!(
            next.binding().unwrap().messages().unwrap(),
            [vec![0x9f, 127, 64], vec![0x8f, 127, 0]]
        );
        assert_eq!(next.mapping.keyboard.as_ref().unwrap().key, "n");
        let previous = profile.action(&Action::EffectPrevious.id()).unwrap();
        assert_eq!(previous.binding().unwrap().kind, MessageKind::ProgramChange);
        assert_eq!(
            previous.mapping.controller,
            Some(ControllerBinding {
                channel: 3,
                kind: ControllerKind::Note,
                number: 36,
            })
        );
        // The other nine are untouched seeds.
        let untouched = profile
            .actions
            .iter()
            .filter(|a| a.id != next.id && a.id != previous.id);
        for (action, seed) in untouched.zip(
            Profile::seed()
                .actions
                .into_iter()
                .filter(|a| a.id != next.id && a.id != previous.id),
        ) {
            assert_eq!(action, &seed);
        }
        assert_eq!(old.action_def(Action::EffectNext), *next);
        assert_eq!(Bindings::default().profile(), Profile::seed());
    }

    #[test]
    fn legacy_keyboard_and_conflict_use_the_list_rules() {
        let key = Shortcut {
            key: "p".into(),
            shift: false,
            alt: false,
        };
        let mut mappings = Mappings::default();
        mappings.effect_previous.keyboard = Some(key.clone());
        assert_eq!(
            mappings.keyboard_action(&key).unwrap(),
            Some(Action::EffectPrevious)
        );
        assert!(!mappings.conflict());
        mappings.effect_next.keyboard = Some(key.clone());
        assert!(mappings.conflict());
        assert!(mappings.keyboard_action(&key).is_err());
        assert_eq!(
            Action::from_id(&Action::EffectNext.id()),
            Some(Action::EffectNext)
        );
    }
}
