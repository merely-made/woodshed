use crate::{Binding, Mapping, MappingTarget, Shortcut};
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ActionId(String);
impl ActionId {
    pub const MAX_LEN: usize = 48;
    pub fn new(id: impl Into<String>) -> Result<Self, String> {
        let id = id.into();
        let shape = (1..=Self::MAX_LEN).contains(&id.len())
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if shape {
            Ok(Self(id))
        } else {
            Err(format!(
                "Action id `{id}` must be 1–{} of a–z, 0–9 and -",
                Self::MAX_LEN
            ))
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl TryFrom<String> for ActionId {
    type Error = String;
    fn try_from(id: String) -> Result<Self, String> {
        Self::new(id)
    }
}
impl From<ActionId> for String {
    fn from(id: ActionId) -> String {
        id.0
    }
}
impl fmt::Display for ActionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Route {
    Pedal,
    App,
    Usb,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case", deny_unknown_fields)]
pub enum ActionKind {
    Pedal {
        binding: Binding,
    },
    ToneSlot {
        slot: u8,
    },
    MetronomeStart,
    MetronomeStop,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Press {
    #[default]
    Tap,
    Momentary,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Risk {
    #[default]
    Plain,
    CanEraseOrRecord,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionDef {
    pub id: ActionId,
    pub label: String,
    pub kind: ActionKind,
    #[serde(default)]
    pub press: Press,
    #[serde(default)]
    pub risk: Risk,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub mapping: Mapping,
    #[serde(default)]
    pub mapping_target: MappingTarget,
}
impl ActionDef {
    pub const LABEL_CHARS: std::ops::RangeInclusive<usize> = 1..=40;
    pub fn pedal(id: &str, label: &str) -> Self {
        Self {
            id: ActionId::new(id).expect("literal action id"),
            label: label.into(),
            kind: ActionKind::Pedal {
                binding: Binding::default(),
            },
            press: Press::Tap,
            risk: Risk::Plain,
            hidden: false,
            mapping: Mapping::default(),
            mapping_target: MappingTarget::Ringdown,
        }
    }
    pub fn route(&self) -> Route {
        match self.kind {
            ActionKind::Pedal { .. } => Route::Pedal,
            ActionKind::ToneSlot { .. }
            | ActionKind::MetronomeStart
            | ActionKind::MetronomeStop => Route::App,
        }
    }
    pub fn live(&self, app_link: bool) -> bool {
        app_link || self.route() != Route::App
    }
    pub fn binding(&self) -> Option<&Binding> {
        match &self.kind {
            ActionKind::Pedal { binding } => Some(binding),
            _ => None,
        }
    }
    pub fn binding_mut(&mut self) -> Option<&mut Binding> {
        match &mut self.kind {
            ActionKind::Pedal { binding } => Some(binding),
            _ => None,
        }
    }
    pub fn validate(&self) -> Result<(), String> {
        if !Self::LABEL_CHARS.contains(&self.label.chars().count()) {
            return Err("Label must be 1–40 characters".into());
        }
        match &self.kind {
            ActionKind::Pedal { binding } => binding.validate()?,
            ActionKind::ToneSlot { slot } if *slot > 8 => {
                return Err("Tone slot must be 0–8".into());
            },
            _ => {},
        }
        if self.mapping.keyboard.as_ref().is_some_and(|k| !k.valid()) {
            return Err("Keyboard mapping is not a supported key".into());
        }
        if self.mapping.controller.is_some_and(|c| !c.valid()) {
            return Err("Controller mapping must be channel 1–16, number 0–127".into());
        }
        Ok(())
    }
}

pub const GUITAR_LOOP_ACTIONS: [&str; 5] = [
    "loop-record",
    "loop-record-met",
    "loop-play-stop",
    "looper-set-volume",
    "loop-record-met-bars",
];
impl ActionId {
    pub fn is_guitar_loop(&self) -> bool {
        GUITAR_LOOP_ACTIONS.contains(&self.as_str())
    }
}

const SEED: [(&str, &str, Risk); 11] = [
    ("loop-record", "Loop Record", Risk::CanEraseOrRecord),
    ("loop-record-met", "Loop Record Met", Risk::CanEraseOrRecord),
    ("loop-play-stop", "Loop Play Stop", Risk::Plain),
    ("looper-set-volume", "Looper Set Volume", Risk::Plain),
    ("effect-next", "Effect Next", Risk::Plain),
    ("effect-previous", "Effect Previous", Risk::Plain),
    ("effect-switch", "Effect Switch", Risk::Plain),
    ("effect-control", "Effect Control", Risk::Plain),
    ("effect-set-volume", "Effect Set Volume", Risk::Plain),
    ("effect-on-off", "Effect On/Off", Risk::Plain),
    ("loop-record-met-bars", "Loop Record Met Bars", Risk::Plain),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub name: String,
    pub actions: Vec<ActionDef>,
}
impl Profile {
    pub fn seed() -> Self {
        Self {
            name: "Default".into(),
            actions: SEED
                .iter()
                .map(|(id, label, risk)| ActionDef {
                    risk: *risk,
                    ..ActionDef::pedal(id, label)
                })
                .collect(),
        }
    }
    pub fn app_link_actions() -> Vec<ActionDef> {
        let mut actions: Vec<ActionDef> = (0..9u8)
            .map(|slot| ActionDef {
                id: ActionId(format!("tone-slot-{}", slot + 1)),
                label: format!("Tone Slot {}", slot + 1),
                kind: ActionKind::ToneSlot { slot },
                ..ActionDef::pedal("tone-slot", "")
            })
            .collect();
        for (id, label, kind) in [
            (
                "metronome-start",
                "Metronome Start",
                ActionKind::MetronomeStart,
            ),
            (
                "metronome-stop",
                "Metronome Stop",
                ActionKind::MetronomeStop,
            ),
        ] {
            actions.push(ActionDef {
                kind,
                ..ActionDef::pedal(id, label)
            });
        }
        actions
    }
    pub fn action(&self, id: &ActionId) -> Option<&ActionDef> {
        self.actions.iter().find(|action| &action.id == id)
    }
    pub fn action_mut(&mut self, id: &ActionId) -> Option<&mut ActionDef> {
        self.actions.iter_mut().find(|action| &action.id == id)
    }
    pub fn validate(&self) -> Result<(), ValidationError> {
        validate_actions(&self.actions)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValidationError {
    pub action: Option<ActionId>,
    pub message: String,
}
impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.action {
            Some(id) => write!(f, "{id}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}
impl std::error::Error for ValidationError {}

pub fn validate_actions(actions: &[ActionDef]) -> Result<(), ValidationError> {
    for (index, action) in actions.iter().enumerate() {
        action.validate().map_err(|message| ValidationError {
            action: Some(action.id.clone()),
            message,
        })?;
        if actions[..index].iter().any(|other| other.id == action.id) {
            return Err(ValidationError {
                action: Some(action.id.clone()),
                message: "Duplicate action id".into(),
            });
        }
    }
    let app = |action: &ActionDef| action.route() == Route::App;
    if let Some(conflict) = first_duplicate(actions, |a, b| app(a) == app(b)) {
        return Err(ValidationError {
            action: Some(conflict.second.clone()),
            message: conflict.to_string(),
        });
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MappingConflict {
    pub first: ActionId,
    pub second: ActionId,
    pub input: &'static str,
}
impl fmt::Display for MappingConflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Duplicate {} mapping: {} and {}",
            self.input, self.first, self.second
        )
    }
}

pub fn live_actions(actions: &[ActionDef], app_link: bool) -> Vec<ActionDef> {
    actions
        .iter()
        .filter(|action| action.live(app_link))
        .cloned()
        .collect()
}

pub fn duplicate_mapping(actions: &[ActionDef]) -> Option<MappingConflict> {
    first_duplicate(actions, |_, _| true)
}

fn first_duplicate(
    actions: &[ActionDef],
    counts: impl Fn(&ActionDef, &ActionDef) -> bool,
) -> Option<MappingConflict> {
    for (index, second) in actions.iter().enumerate() {
        for first in actions[..index]
            .iter()
            .filter(|first| counts(first, second))
        {
            let input = if second.mapping.keyboard.is_some()
                && first.mapping.keyboard == second.mapping.keyboard
            {
                "keyboard"
            } else if second.mapping.controller.is_some()
                && first.mapping.controller == second.mapping.controller
            {
                "controller"
            } else {
                continue;
            };
            return Some(MappingConflict {
                first: first.id.clone(),
                second: second.id.clone(),
                input,
            });
        }
    }
    None
}

pub fn keyboard_action<'a>(
    actions: &'a [ActionDef],
    key: &Shortcut,
) -> Result<Option<&'a ActionDef>, &'static str> {
    if !key.valid() {
        return Ok(None);
    }
    let mut found = None;
    for action in actions {
        if action.mapping.keyboard.as_ref() == Some(key) {
            if found.is_some() {
                return Err("Duplicate keyboard mapping; inputs disarmed");
            }
            found = Some(action);
        }
    }
    Ok(found.filter(|action| action.mapping_target == MappingTarget::Ringdown))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    Queued,
    Refused,
    Accepted,
    Uncertain,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub id: u64,
    pub action: ActionId,
    pub label: String,
    pub outcome: Outcome,
    pub accepted_messages: usize,
    pub detail: String,
}
impl Report {
    pub fn refused(id: u64, action: &ActionDef, detail: impl Into<String>) -> Self {
        Self {
            id,
            action: action.id.clone(),
            label: action.label.clone(),
            outcome: Outcome::Refused,
            accepted_messages: 0,
            detail: detail.into(),
        }
    }
    pub fn summary(&self) -> String {
        format!(
            "{} #{}: {:?} · {} message(s) accepted by OS · {}",
            if self.label.is_empty() {
                self.action.as_str()
            } else {
                &self.label
            },
            self.id,
            self.outcome,
            self.accepted_messages,
            self.detail
        )
    }
}

#[cfg(test)]
#[path = "action_tests.rs"]
mod tests;
