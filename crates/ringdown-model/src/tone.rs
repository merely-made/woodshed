// SPDX-License-Identifier: MPL-2.0
//! Tones (GUI plan R6): neutral mirrors of the guitar's banks, the effect
//! catalog an app link reports, and the edits the Tones screen makes. No
//! private protocol type: the app-link adapter converts at its edge.
use serde::{Deserialize, Serialize};

/// Slots on the guitar, numbered 0..=8 on the wire and 1..=9 on screen.
pub const TONE_SLOTS: u8 = 9;

/// What Ringdown knows of a slot. Never "read from the guitar".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToneState {
    /// Edited here, not sent.
    Local,
    /// The last acknowledged write.
    Sent,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToneSlotView {
    /// 0..=8.
    pub slot: u8,
    pub state: ToneState,
    pub tone: Option<ToneSpec>,
    /// The last write's or import's result for this slot, in words.
    pub result: Option<String>,
}

/// Neutral mirror of one effect knob in a chain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToneParam {
    pub key: String,
    pub value: f64,
}

/// Neutral mirror of one effect in a chain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToneEffect {
    pub kind: String,
    pub preset: String,
    pub bypass: bool,
    pub params: Vec<ToneParam>,
}
impl ToneEffect {
    /// The kind at its default preset with no knob overrides.
    pub fn new(kind: &str) -> Self {
        Self {
            kind: kind.into(),
            preset: "default".into(),
            bypass: false,
            params: Vec::new(),
        }
    }
    /// The knob's override, if one is set.
    pub fn param(&self, key: &str) -> Option<f64> {
        self.params
            .iter()
            .find(|param| param.key.eq_ignore_ascii_case(key))
            .map(|param| param.value)
    }
}

/// Neutral mirror of a bank: name, gain, feedback suppression, chain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToneSpec {
    pub name: String,
    pub gain_db: f32,
    pub feedback_suppression: bool,
    pub chain: Vec<ToneEffect>,
    /// `None` means never written.
    #[serde(default)]
    pub sustain_killed: Option<bool>,
}
impl ToneSpec {
    pub const NAME_CHARS: std::ops::RangeInclusive<usize> = 1..=40;
    /// An empty bank at the catalog's starting gain, feedback suppression on.
    pub fn new(name: &str, gain_db: f32) -> Self {
        Self {
            name: name.into(),
            gain_db,
            feedback_suppression: true,
            chain: Vec::new(),
            sustain_killed: None,
        }
    }
    /// # Errors
    /// Names the first field the guitar could not take: a name outside
    /// 1–40 characters, a gain of 0 (a bank at 0 never plays) or not finite,
    /// or an effect kind or knob the catalog does not list.
    pub fn validate(&self, catalog: &EffectCatalog) -> Result<(), String> {
        if !Self::NAME_CHARS.contains(&self.name.chars().count()) {
            return Err("Tone name must be 1–40 characters".into());
        }
        check_gain(self.gain_db)?;
        for effect in &self.chain {
            let kind = catalog.kind(&effect.kind)?;
            for param in &effect.params {
                kind.key(&param.key)?;
                check_value(param.value)?;
            }
        }
        Ok(())
    }
    /// Apply one edit, refusing what the catalog does not list. Nothing
    /// changes on an error.
    ///
    /// # Errors
    /// Names the refused field.
    pub fn apply(&mut self, change: &ToneChange, catalog: &EffectCatalog) -> Result<(), String> {
        let mut next = self.clone();
        let effect = |tone: &mut ToneSpec, index: usize| -> Result<usize, String> {
            (index < tone.chain.len())
                .then_some(index)
                .ok_or_else(|| format!("No effect at position {}", index + 1))
        };
        match change {
            ToneChange::New | ToneChange::Clear => {},
            ToneChange::Name(name) => next.name = name.trim().into(),
            ToneChange::Gain(gain) => next.gain_db = *gain,
            ToneChange::FeedbackSuppression(on) => next.feedback_suppression = *on,
            ToneChange::SustainKilled(killed) => next.sustain_killed = Some(*killed),
            ToneChange::AddEffect { kind } => {
                let kind = catalog.kind(kind)?;
                next.chain.push(ToneEffect::new(&kind.name));
            },
            ToneChange::RemoveEffect { index } => {
                let index = effect(&mut next, *index)?;
                next.chain.remove(index);
            },
            ToneChange::MoveEffect { index, to } => {
                let index = effect(&mut next, *index)?;
                let moved = next.chain.remove(index);
                let to = (*to).min(next.chain.len());
                next.chain.insert(to, moved);
            },
            ToneChange::Bypass { index, bypass } => {
                let index = effect(&mut next, *index)?;
                next.chain[index].bypass = *bypass;
            },
            ToneChange::Param { index, key, value } => {
                let index = effect(&mut next, *index)?;
                let fx = &mut next.chain[index];
                let key = catalog.kind(&fx.kind)?.key(key)?.to_string();
                check_value(*value)?;
                match fx.params.iter_mut().find(|param| param.key == key) {
                    Some(param) => param.value = *value,
                    None => fx.params.push(ToneParam { key, value: *value }),
                }
            },
        }
        next.validate(catalog)?;
        *self = next;
        Ok(())
    }
}

fn check_gain(gain: f32) -> Result<(), String> {
    if !gain.is_finite() || gain == 0.0 {
        return Err("Gain must be a number other than 0 (a bank at 0 dB is silent)".into());
    }
    Ok(())
}
fn check_value(value: f64) -> Result<(), String> {
    if value.is_finite() {
        Ok(())
    } else {
        Err("Knob value must be a number".into())
    }
}

/// One edit on the Tones screen. Knob, bypass, gain and sustain edits can be
/// written live; the rest change the slot's shape and need Apply.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "change", rename_all = "kebab-case")]
pub enum ToneChange {
    /// Start an empty tone in an empty slot.
    New,
    /// Forget the local tone. Nothing is sent.
    Clear,
    Name(String),
    Gain(f32),
    FeedbackSuppression(bool),
    SustainKilled(bool),
    AddEffect {
        kind: String,
    },
    RemoveEffect {
        index: usize,
    },
    MoveEffect {
        index: usize,
        to: usize,
    },
    Bypass {
        index: usize,
        bypass: bool,
    },
    Param {
        index: usize,
        key: String,
        value: f64,
    },
}
impl ToneChange {
    /// The coalescing key of an edit a live write can carry: one per knob,
    /// bypass, gain or sustain of a slot. `None` for shape changes.
    pub fn live_key(&self) -> Option<String> {
        match self {
            Self::Gain(_) => Some("gain".into()),
            Self::SustainKilled(_) => Some("sustain".into()),
            Self::Bypass { index, .. } => Some(format!("fx{index}:bypass")),
            Self::Param { index, key, .. } => Some(format!("fx{index}:{key}")),
            _ => None,
        }
    }
}

/// One knob as the link knows it. The protocol establishes the keys; ranges,
/// defaults and units are `None` until a source states them (no guessing).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectParamInfo {
    pub key: String,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub default: Option<f64>,
    pub unit: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EffectKindInfo {
    pub name: String,
    pub params: Vec<EffectParamInfo>,
}
impl EffectKindInfo {
    /// The knob's canonical spelling; matched case-insensitively, as the
    /// firmware does.
    ///
    /// # Errors
    /// Names the kind and the refused key.
    pub fn key(&self, key: &str) -> Result<&str, String> {
        self.params
            .iter()
            .find(|param| param.key.eq_ignore_ascii_case(key))
            .map(|param| param.key.as_str())
            .ok_or_else(|| format!("{} has no knob `{key}`", self.name))
    }
}

/// The effect kinds and knobs an app link reports.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EffectCatalog {
    pub kinds: Vec<EffectKindInfo>,
    /// The gain a new tone starts at; a bank at 0 never plays.
    pub default_gain_db: Option<f32>,
}
impl EffectCatalog {
    /// # Errors
    /// Names a kind the catalog does not list.
    pub fn kind(&self, name: &str) -> Result<&EffectKindInfo, String> {
        self.kinds
            .iter()
            .find(|kind| kind.name == name)
            .ok_or_else(|| format!("Unknown effect `{name}`"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog() -> EffectCatalog {
        let kind = |name: &str, keys: &[&str]| EffectKindInfo {
            name: name.into(),
            params: keys
                .iter()
                .map(|key| EffectParamInfo {
                    key: (*key).into(),
                    min: None,
                    max: None,
                    default: None,
                    unit: None,
                })
                .collect(),
        };
        EffectCatalog {
            kinds: vec![
                kind("Pitch", &["Shift"]),
                kind("Reverb", &["Decay", "DryWet"]),
            ],
            default_gain_db: Some(20.0),
        }
    }

    #[test]
    fn edits_follow_the_catalog_and_refuse_without_changing() {
        let catalog = catalog();
        let mut tone = ToneSpec::new("Octave", 20.0);
        tone.apply(
            &ToneChange::AddEffect {
                kind: "Pitch".into(),
            },
            &catalog,
        )
        .unwrap();
        tone.apply(
            &ToneChange::Param {
                index: 0,
                key: "shift".into(),
                value: -12.0,
            },
            &catalog,
        )
        .unwrap();
        // Canonical spelling, one override per knob.
        assert_eq!(
            tone.chain[0].params,
            [ToneParam {
                key: "Shift".into(),
                value: -12.0
            }]
        );
        let before = tone.clone();
        for refused in [
            ToneChange::AddEffect {
                kind: "Fuzz".into(),
            },
            ToneChange::Param {
                index: 0,
                key: "Decay".into(),
                value: 1.0,
            },
            ToneChange::Param {
                index: 3,
                key: "Shift".into(),
                value: 1.0,
            },
            ToneChange::Gain(0.0),
            ToneChange::Name(String::new()),
        ] {
            assert!(tone.apply(&refused, &catalog).is_err(), "{refused:?}");
            assert_eq!(tone, before);
        }
    }

    #[test]
    fn only_knob_bypass_gain_and_sustain_edits_are_live() {
        assert_eq!(ToneChange::Gain(3.0).live_key().as_deref(), Some("gain"));
        assert_eq!(
            ToneChange::Param {
                index: 1,
                key: "Decay".into(),
                value: 2.0
            }
            .live_key()
            .as_deref(),
            Some("fx1:Decay")
        );
        assert!(
            ToneChange::AddEffect {
                kind: "Pitch".into()
            }
            .live_key()
            .is_none()
        );
        assert!(ToneChange::Name("x".into()).live_key().is_none());
        assert!(ToneChange::FeedbackSuppression(false).live_key().is_none());
    }
}
