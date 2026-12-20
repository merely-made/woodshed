use alloc::{
    string::{String, ToString},
    vec::Vec,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

macro_rules! define_effects {
    ($( $(#[$attr:meta])* $variant:ident => $wire:literal [ $($key:literal),* $(,)? ] ),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum EffectKind {
            $(
                $(#[$attr])*
                $variant,
            )*
        }

        impl EffectKind {
            pub const ALL: &'static [EffectKind] = &[ $(EffectKind::$variant),* ];

            pub const fn wire_name(self) -> &'static str {
                match self {
                    $(EffectKind::$variant => $wire),*
                }
            }

            pub const fn keys(self) -> &'static [&'static str] {
                match self {
                    $(EffectKind::$variant => &[$($key),*]),*
                }
            }

            pub fn from_wire_name(name: &str) -> Option<EffectKind> {
                match name {
                    $($wire => Some(EffectKind::$variant),)*
                    _ => None,
                }
            }

            pub fn canonical_key(self, key: &str) -> Option<&'static str> {
                self.keys()
                    .iter()
                    .copied()
                    .find(|k| k.eq_ignore_ascii_case(key))
            }
        }

        impl core::fmt::Display for EffectKind {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.write_str(self.wire_name())
            }
        }

        pub const PARAMETER_KEYS: &[(&str, &[&str])] = &[ $( ($wire, &[$($key),*]) ),* ];

        pub const EFFECT_TYPES: [&str; 13] = [ $($wire),* ];
    };
}

define_effects! {
    Chorus => "Chorus" ["Frequency", "DryWet"],
    Compressor => "Compressor" ["Attack", "Release", "Threshold", "Ratio", "DryGain", "WetGain"],
    Delay => "Delay" ["Sync", "DelayTime", "DelaySync", "Lowpass", "Highpass", "Feedback", "DryWet"],
    Distortion => "Distortion" ["Gain", "Volume", "Lowpass", "Highpass"],
    Equalizer => "Equalizer" [
        "GainBand1", "GainBand2", "GainBand3", "GainBand4",
        "GainBand5", "GainBand6", "GainBand7", "Gain",
    ],
    Gate => "Gate" ["Threshold", "Hysteresis", "Range", "Hold", "Release", "Attack"],
    Highpass => "Highpass" ["Frequency", "Q"],
    Lowpass => "Lowpass" ["Frequency", "Q"],
    Notch => "Notch" ["Frequency", "Q"],
    Phaser => "Phaser" ["Frequency", "Feedback", "DryWet"],
    Pitch => "Pitch" ["Shift"],
    Reverb => "Reverb" ["Decay", "DryWet"],
    Tremolo => "Tremolo" ["LFO"],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamError {
    UnknownKey {
        kind: EffectKind,
        key: String,
    },
    DenNotAccepted(i64),
}

impl core::fmt::Display for ParamError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ParamError::UnknownKey { kind, key } => {
                write!(f, "{kind} has no parameter `{key}`; it accepts")?;
                for (i, k) in kind.keys().iter().enumerate() {
                    write!(f, "{} `{k}`", if i == 0 { "" } else { "," })?;
                }
                Ok(())
            }
            ParamError::DenNotAccepted(den) => write!(
                f,
                "den {den} is outside the firmware's whitelist {{1, 2, 4, 16}}; \
                 the instrument would answer true and change nothing (H24)"
            ),
        }
    }
}

impl core::error::Error for ParamError {}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Parameter {
    pub key: String,
    pub value: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control: Option<Control>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Control {
    pub source: String,
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub preset: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub bypass: bool,
    pub params: Vec<Parameter>,
}

impl Effect {
    pub fn new(kind: EffectKind) -> Effect {
        Effect::unchecked(kind.wire_name())
    }

    pub fn unchecked(kind: &str) -> Effect {
        Effect {
            preset: String::from("default"),
            kind: String::from(kind),
            bypass: false,
            params: Vec::new(),
        }
    }

    pub fn checked_kind(&self) -> Option<EffectKind> {
        EffectKind::from_wire_name(&self.kind)
    }

    pub fn with(mut self, key: &str, value: f64) -> Result<Effect, ParamError> {
        let key = match self.checked_kind() {
            Some(kind) => kind
                .canonical_key(key)
                .ok_or_else(|| ParamError::UnknownKey {
                    kind,
                    key: key.to_string(),
                })?
                .to_string(),
            None => key.to_string(),
        };
        self.params.push(Parameter {
            key,
            value,
            control: None,
        });
        Ok(self)
    }

    pub fn with_unchecked(mut self, key: &str, value: f64) -> Effect {
        self.params.push(Parameter {
            key: key.to_string(),
            value,
            control: None,
        });
        self
    }

    pub fn bound_to(mut self, source: &str, min: f64, max: f64) -> Effect {
        if let Some(last) = self.params.last_mut() {
            last.control = Some(Control {
                source: source.to_string(),
                min,
                max,
            });
        }
        self
    }

    pub fn bypassed(mut self) -> Effect {
        self.bypass = true;
        self
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).expect("an Effect is always serialisable")
    }
}

pub const BANK_CHAIN_KEY: &str = "effects";

pub const DEFAULT_BANK_GAIN: f32 = 20.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BankSpec {
    pub name: String,
    pub gain_db: f32,
    pub fbk_onoff: bool,
    pub fbk_params: Vec<Value>,
    pub chain: Vec<Effect>,
    #[serde(default)]
    pub sustain_killed: Option<bool>,
}

impl BankSpec {
    pub fn new(name: &str) -> BankSpec {
        BankSpec {
            name: String::from(name),
            gain_db: DEFAULT_BANK_GAIN,
            fbk_onoff: true,
            fbk_params: Vec::new(),
            chain: Vec::new(),
            sustain_killed: None,
        }
    }

    pub fn with_effect(mut self, effect: Effect) -> BankSpec {
        self.chain.push(effect);
        self
    }

    pub fn gain_db(mut self, gain: f32) -> BankSpec {
        self.gain_db = gain;
        self
    }

    pub fn feedback_suppression(mut self, on: bool) -> BankSpec {
        self.fbk_onoff = on;
        self
    }

    pub fn sustain_killed(mut self, killed: bool) -> BankSpec {
        self.sustain_killed = Some(killed);
        self
    }

    pub fn to_value(&self) -> Value {
        let mut map = serde_json::Map::new();
        map.insert("name".to_string(), Value::from(self.name.as_str()));
        map.insert("gain".to_string(), Value::from(self.gain_db));
        map.insert(
            BANK_CHAIN_KEY.to_string(),
            Value::Array(self.chain.iter().map(Effect::to_value).collect()),
        );
        map.insert("fbk_onoff".to_string(), Value::from(self.fbk_onoff));
        map.insert(
            "fbk_params".to_string(),
            Value::Array(self.fbk_params.clone()),
        );
        Value::Object(map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::format;

    #[test]
    fn the_parameter_table_covers_every_effect_exactly_once() {
        assert_eq!(EffectKind::ALL.len(), 13);
        assert_eq!(PARAMETER_KEYS.len(), 13);
        for (kind, keys) in PARAMETER_KEYS {
            assert!(EFFECT_TYPES.contains(kind), "{kind} is not an effect type");
            assert!(!keys.is_empty());
            for (i, a) in keys.iter().enumerate() {
                assert!(!keys[i + 1..].contains(a), "{kind} lists {a} twice");
            }
            let from_enum = EffectKind::from_wire_name(kind).unwrap();
            assert_eq!(from_enum.keys(), *keys);
            assert_eq!(from_enum.wire_name(), *kind);
        }
        for kind in EffectKind::ALL {
            assert_eq!(EffectKind::from_wire_name(kind.wire_name()), Some(*kind));
        }
    }

    #[test]
    fn a_typed_effect_serialises_in_wire_order() {
        let e = Effect::new(EffectKind::Distortion)
            .with("Gain", 50.0)
            .unwrap()
            .with("Volume", -25.0)
            .unwrap()
            .with("Lowpass", 1800.0)
            .unwrap()
            .with("Highpass", 94.0)
            .unwrap()
            .bypassed();
        let text = serde_json::to_string(&e.to_value()).unwrap();
        assert_eq!(
            text,
            r#"{"preset":"default","type":"Distortion","bypass":true,"params":[{"key":"Gain","value":50.0},{"key":"Volume","value":-25.0},{"key":"Lowpass","value":1800.0},{"key":"Highpass","value":94.0}]}"#
        );
    }

    #[test]
    fn a_bare_effect_still_sends_an_empty_params_array() {
        let v = Effect::new(EffectKind::Tremolo).to_value();
        assert_eq!(v["params"], serde_json::json!([]));
        assert_eq!(v["preset"], "default");
        assert_eq!(v["type"], "Tremolo");
    }

    #[test]
    fn a_key_from_the_wrong_effect_is_refused_with_the_right_list() {
        let err = Effect::new(EffectKind::Chorus)
            .with("Gain", 1.0)
            .unwrap_err();
        assert_eq!(
            err,
            ParamError::UnknownKey {
                kind: EffectKind::Chorus,
                key: "Gain".into()
            }
        );
        let text = format!("{err}");
        assert!(text.contains("Chorus has no parameter `Gain`"), "{text}");
        assert!(text.contains("`Frequency`, `DryWet`"), "{text}");
    }

    #[test]
    fn gate_and_delay_take_the_keys_the_app_writes() {
        assert!(
            Effect::new(EffectKind::Gate)
                .with("Hysteresis", 3.0)
                .is_ok()
        );
        assert!(Effect::new(EffectKind::Gate).with("Hold", 10.0).is_ok());
        assert!(
            Effect::new(EffectKind::Delay)
                .with("DelaySync", 375.0)
                .is_ok()
        );
    }

    #[test]
    fn tremolo_takes_lfo_and_not_frequency() {
        assert!(Effect::new(EffectKind::Tremolo).with("LFO", 4.0).is_ok());
        assert!(
            Effect::new(EffectKind::Tremolo)
                .with("Frequency", 4.0)
                .is_err()
        );
    }

    #[test]
    fn keys_are_matched_case_insensitively_and_sent_canonically() {
        let e = Effect::new(EffectKind::Pitch).with("shift", -12.0).unwrap();
        assert_eq!(e.params[0].key, "Shift");
    }

    #[test]
    fn the_unchecked_path_sends_what_it_is_given() {
        let e = Effect::unchecked("Octaver")
            .with("Anything", 1.0)
            .unwrap()
            .with_unchecked("More", 2.0);
        assert_eq!(e.checked_kind(), None);
        assert_eq!(e.params.len(), 2);
        assert_eq!(e.params[0].key, "Anything");

        let d = Effect::new(EffectKind::Delay).with_unchecked("NoteValue", 0.25);
        assert_eq!(d.params[0].key, "NoteValue");
    }

    #[test]
    fn the_captured_bank_object_is_reproducible() {
        let bank = BankSpec::new("Crystals").gain_db(20.0).with_effect(
            Effect::unchecked("Chorus")
                .with_unchecked("Frequency", 0.7)
                .bound_to("Slider", 0.6, 3.0)
                .with_unchecked("DryWet", 0.6),
        );
        assert_eq!(
            serde_json::to_string(&bank.to_value()).unwrap(),
            r#"{"name":"Crystals","gain":20.0,"effects":[{"preset":"default","type":"Chorus","bypass":false,"params":[{"key":"Frequency","value":0.7,"control":{"source":"Slider","min":0.6,"max":3.0}},{"key":"DryWet","value":0.6}]}],"fbk_onoff":true,"fbk_params":[]}"#
        );
        let e: Effect = serde_json::from_value(bank.chain[0].to_value()).unwrap();
        assert_eq!(e.params[0].control.as_ref().unwrap().source, "Slider");
        assert_eq!(e.params[1].control, None);
    }

    #[test]
    fn a_bank_spec_serialises_in_model_order_and_omits_absent_fields() {
        let bare = BankSpec::new("octave").to_value();
        assert_eq!(
            serde_json::to_string(&bare).unwrap(),
            r#"{"name":"octave","gain":20.0,"effects":[],"fbk_onoff":true,"fbk_params":[]}"#
        );

        let full = BankSpec::new("octave")
            .gain_db(-5.0)
            .feedback_suppression(false)
            .with_effect(Effect::new(EffectKind::Pitch).with("Shift", -12.0).unwrap())
            .to_value();
        assert_eq!(
            serde_json::to_string(&full).unwrap(),
            r#"{"name":"octave","gain":-5.0,"effects":[{"preset":"default","type":"Pitch","bypass":false,"params":[{"key":"Shift","value":-12.0}]}],"fbk_onoff":false,"fbk_params":[]}"#
        );
    }

    #[test]
    fn a_new_bank_does_not_default_to_a_silent_gain() {
        assert_ne!(BankSpec::new("x").gain_db, 0.0);
        assert_eq!(BankSpec::new("x").gain_db, DEFAULT_BANK_GAIN);
    }

    #[test]
    fn den_error_names_the_whitelist() {
        let text = format!("{}", ParamError::DenNotAccepted(8));
        assert!(text.contains("den 8"), "{text}");
        assert!(text.contains("{1, 2, 4, 16}"), "{text}");
    }
}
