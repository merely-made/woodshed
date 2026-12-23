use alloc::{
    string::{String, ToString},
    vec::Vec,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const JSONRPC_VERSION: f32 = 2.0;

macro_rules! define_methods {
    ($( $(#[$attr:meta])* $variant:ident => $wire:literal ),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum Method {
            $(
                $(#[$attr])*
                #[serde(rename = $wire)]
                $variant,
            )*
        }

        impl Method {
            pub const ALL: &'static [Method] = &[ $(Method::$variant),* ];

            pub fn wire_name(self) -> &'static str {
                match self {
                    $(Method::$variant => $wire),*
                }
            }
        }
    };
}

define_methods! {
    GetStatus => "GetStatus",
    GetVersion => "GetVersion",
    SetDate => "SetDate",
    Calibrate => "Calibrate",

    ReadConfig => "ReadConfig",
    SaveConfig => "SaveConfig",
    SetConfig => "SetConfig",

    ReadBank => "ReadBank",
    SwitchBank => "SwitchBank",
    AddBank => "AddBank",
    RemoveBank => "RemoveBank",
    MoveBank => "MoveBank",
    SetBankName => "SetBankName",
    SetGainBank => "SetGainBank",

    AddEffect => "AddEffect",
    UpdateEffect => "UpdateEffect",
    RemoveEffect => "RemoveEffect",
    MoveEffect => "MoveEffect",
    SetController => "SetController",

    SetEqGain => "SetEQGain",
    SetEqBandGain => "SetEQBandGain",

    AuxIn => "AuxIn",
    AuxInDryWet => "AuxInDryWet",
    AuxOut => "AuxOut",
    AuxOutDryWet => "AuxOutDryWet",

    StartMetronome => "StartMetronome",
    StopMetronome => "StopMetronome",
    UpdateMetronome => "UpdateMetronome",

    StartRecording => "StartRecording",
    StopRecording => "StopRecording",

    SustainKiller => "SustainKiller",
    GetFileInfo => "GetFileInfo",
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Request {
    #[serde(rename = "jsonrpc")]
    pub version: f32,
    #[serde(rename = "id")]
    pub id: i64,
    pub method: Method,
    pub params: Value,
}

impl Request {
    pub fn new(id: i64, method: Method, params: Value) -> Request {
        Request {
            version: JSONRPC_VERSION,
            id,
            method,
            params,
        }
    }

    pub fn no_params(id: i64, method: Method) -> Request {
        Request::new(id, method, Value::Object(Default::default()))
    }

    pub fn encode(&self) -> Result<String, RpcError> {
        serde_json::to_string(self).map_err(|e| RpcError::Encode(e.to_string()))
    }
}

fn lenient_version<'de, D>(deserializer: D) -> Result<f32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    match Value::deserialize(deserializer)? {
        Value::Number(n) => Ok(n.as_f64().unwrap_or(0.0) as f32),
        Value::String(s) => Ok(s.trim().parse().unwrap_or(0.0)),
        _ => Ok(0.0),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceError {
    pub code: f32,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Response {
    #[serde(rename = "jsonrpc", default, deserialize_with = "lenient_version")]
    pub version: f32,
    #[serde(rename = "id")]
    pub id: f64,
    #[serde(default)]
    pub result: Option<Value>,
    #[serde(default)]
    pub error: Option<DeviceError>,
}

impl Response {
    pub fn decode(text: &str) -> Result<Response, RpcError> {
        serde_json::from_str(text.trim()).map_err(|e| RpcError::Decode(e.to_string()))
    }

    pub fn id_as_i64(&self) -> Option<i64> {
        let rounded = self.id as i64;
        (rounded as f64 == self.id).then_some(rounded)
    }

    pub fn answers(&self, request_id: i64) -> bool {
        self.id_as_i64() == Some(request_id)
    }

    pub fn into_result(self) -> Result<Value, RpcError> {
        match (self.result, self.error) {
            (_, Some(e)) => Err(RpcError::Device(e)),
            (Some(v), None) => Ok(v),
            (None, None) => Ok(Value::Null),
        }
    }

    pub fn result_as<T: for<'de> Deserialize<'de>>(self) -> Result<T, RpcError> {
        let value = self.into_result()?;
        serde_json::from_value(value).map_err(|e| RpcError::Decode(e.to_string()))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Status {
    #[serde(default)]
    pub device: String,
    #[serde(rename = "cpu_id", default)]
    pub cpu_id: String,
    #[serde(rename = "batt_left", default)]
    pub battery_percent: f32,
    #[serde(rename = "free_gb", default)]
    pub free_space_gb: f32,
    #[serde(rename = "free_pct", default)]
    pub free_space_fraction: f32,
    #[serde(rename = "version_esp", default)]
    pub version_esp: String,
    #[serde(rename = "version_stm", default)]
    pub version_stm: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RpcError {
    Device(DeviceError),
    Decode(String),
    Encode(String),
}

impl core::fmt::Display for RpcError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            RpcError::Device(e) => write!(f, "device error {}: {}", e.code, e.message),
            RpcError::Decode(m) => write!(f, "could not decode response: {m}"),
            RpcError::Encode(m) => write!(f, "could not encode request: {m}"),
        }
    }
}

impl core::error::Error for RpcError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParamKey {
    pub name: &'static str,
    pub required: bool,
}

const fn req(name: &'static str) -> ParamKey {
    ParamKey {
        name,
        required: true,
    }
}

const fn opt(name: &'static str) -> ParamKey {
    ParamKey {
        name,
        required: false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamShape {
    None,
    Object(&'static [ParamKey]),
}

pub fn param_shape(method: Method) -> ParamShape {
    use Method::*;
    match method {
        GetStatus | GetVersion => ParamShape::None,
        SetDate => ParamShape::Object(DATE),
        Calibrate => ParamShape::None,

        ReadConfig | SaveConfig => ParamShape::None,
        SetConfig => ParamShape::Object(CONFIG),

        ReadBank | SwitchBank | RemoveBank => ParamShape::Object(BANK),
        AddBank => ParamShape::Object(ADD_BANK),
        MoveBank => ParamShape::Object(MOVE_BANK),
        SetBankName => ParamShape::Object(BANK_NAME),
        SetGainBank => ParamShape::Object(BANK_GAIN),

        AddEffect => ParamShape::Object(ADD_EFFECT),
        UpdateEffect => ParamShape::Object(UPDATE_EFFECT),
        RemoveEffect => ParamShape::Object(EFFECT),
        MoveEffect => ParamShape::Object(MOVE_EFFECT),
        SetController => ParamShape::Object(CONTROLLER),

        SetEqGain => ParamShape::Object(EQ_GAIN),
        SetEqBandGain => ParamShape::Object(EQ_BAND_GAIN),

        AuxIn | AuxOut => ParamShape::Object(TOGGLE),
        AuxInDryWet | AuxOutDryWet => ParamShape::Object(VALUE),

        StartMetronome | UpdateMetronome => ParamShape::Object(METRONOME),
        StopMetronome => ParamShape::None,

        StartRecording => ParamShape::Object(RECORDING),
        StopRecording => ParamShape::None,

        SustainKiller => ParamShape::Object(SUSTAIN_KILLER),
        GetFileInfo => ParamShape::Object(FILE),
    }
}

const DATE: &[ParamKey] = &[
    req("year"),
    req("month"),
    req("day"),
    req("hour"),
    req("minute"),
    req("second"),
];

const BANK: &[ParamKey] = &[req("bank_num")];
const ADD_BANK: &[ParamKey] = &[req("bank_num"), req("bank")];
const MOVE_BANK: &[ParamKey] = &[req("src"), req("dst")];
const BANK_NAME: &[ParamKey] = &[req("bank_num"), req("name")];
const BANK_GAIN: &[ParamKey] = &[req("bank_num"), req("gain")];

const ADD_EFFECT: &[ParamKey] = &[req("bank_num"), req("effect")];
const UPDATE_EFFECT: &[ParamKey] = &[req("bank_num"), req("effect_num"), req("effect")];
const EFFECT: &[ParamKey] = &[req("bank_num"), req("effect_num")];
const MOVE_EFFECT: &[ParamKey] = &[req("bank_num"), req("effect_num"), req("effect_dest")];
const CONTROLLER: &[ParamKey] = &[
    req("bank_num"),
    req("effect_num"),
    req("parameter"),
    req("source"),
    opt("min"),
    opt("max"),
];

const EQ_GAIN: &[ParamKey] = &[req("gain")];
const EQ_BAND_GAIN: &[ParamKey] = &[req("band"), req("gain")];

const TOGGLE: &[ParamKey] = &[req("toggle")];
const VALUE: &[ParamKey] = &[req("value")];

const METRONOME: &[ParamKey] = &[opt("bpm"), opt("num"), opt("den"), opt("bars")];

const CONFIG: &[ParamKey] = &[
    req("file_type"),
    req("version"),
    req("favorite_banks"),
    req("calibration_on"),
    req("metronome"),
    req("equalizer"),
    req("aux_in_drywet"),
    req("aux_in_on"),
    req("aux_out_drywet"),
    req("aux_out_on"),
    req("factory_reset"),
    req("version_stm"),
    req("version_esp"),
    req("cpu_id"),
    req("free_space"),
];

const RECORDING: &[ParamKey] = &[req("free")];
const SUSTAIN_KILLER: &[ParamKey] = &[req("bank_num"), opt("killed"), opt("reset")];
const FILE: &[ParamKey] = &[req("name")];

pub use crate::effects::{
    BANK_CHAIN_KEY, BankSpec, EFFECT_TYPES, Effect, EffectKind, PARAMETER_KEYS, ParamError,
    Parameter,
};

pub const METRONOME_DEN_ACCEPTED: [i64; 4] = [1, 2, 4, 16];

pub mod params {
    use super::*;
    use serde_json::json;

    fn object(fields: &[(&str, Option<Value>)]) -> Value {
        let mut map = serde_json::Map::new();
        for (key, value) in fields {
            if let Some(value) = value {
                map.insert((*key).to_string(), value.clone());
            }
        }
        Value::Object(map)
    }

    pub fn none() -> Value {
        json!({})
    }

    pub fn bank(bank_num: i64) -> Value {
        json!({ "bank_num": bank_num })
    }

    pub fn value(v: f32) -> Value {
        json!({ "value": v })
    }

    pub fn toggle(on: bool) -> Value {
        json!({ "toggle": on })
    }

    pub fn eq_gain(gain: f32) -> Value {
        json!({ "gain": gain })
    }

    pub fn eq_band_gain(band: i64, gain: f32) -> Value {
        json!({ "band": band, "gain": gain })
    }

    pub fn bank_gain(bank_num: i64, gain: f32) -> Value {
        json!({ "bank_num": bank_num, "gain": gain })
    }

    pub fn bank_name(bank_num: i64, name: &str) -> Value {
        json!({ "bank_num": bank_num, "name": name })
    }

    pub fn move_bank(from: i64, to: i64) -> Value {
        json!({ "src": from, "dst": to })
    }

    pub fn move_effect(bank_num: i64, from: i64, to: i64) -> Value {
        json!({ "bank_num": bank_num, "effect_num": from, "effect_dest": to })
    }

    pub fn remove_effect(bank_num: i64, effect_num: i64) -> Value {
        json!({ "bank_num": bank_num, "effect_num": effect_num })
    }

    pub fn add_effect(bank_num: i64, effect: Value) -> Value {
        json!({ "bank_num": bank_num, "effect": effect })
    }

    pub fn update_effect(bank_num: i64, effect_num: i64, effect: Value) -> Value {
        json!({ "bank_num": bank_num, "effect_num": effect_num, "effect": effect })
    }

    pub fn add_bank(bank_num: i64, bank: Value) -> Value {
        json!({ "bank_num": bank_num, "bank": bank })
    }

    pub fn set_controller(
        bank_num: i64,
        effect_num: i64,
        parameter: &str,
        source: &str,
        min: Option<f32>,
        max: Option<f32>,
    ) -> Value {
        object(&[
            ("bank_num", Some(json!(bank_num))),
            ("effect_num", Some(json!(effect_num))),
            ("parameter", Some(json!(parameter))),
            ("source", Some(json!(source))),
            ("min", min.map(|v| json!(v))),
            ("max", max.map(|v| json!(v))),
        ])
    }

    pub fn sustain_killer(bank_num: i64, killed: Option<bool>, reset: Option<bool>) -> Value {
        object(&[
            ("bank_num", Some(json!(bank_num))),
            ("killed", killed.map(|v| json!(v))),
            ("reset", reset.map(|v| json!(v))),
        ])
    }

    pub fn start_recording(free: bool) -> Value {
        json!({ "free": free })
    }

    pub fn metronome(
        bpm: Option<i64>,
        num: Option<i64>,
        den: Option<i64>,
        bars: Option<i64>,
    ) -> Result<Value, ParamError> {
        if let Some(den) = den
            && !METRONOME_DEN_ACCEPTED.contains(&den)
        {
            return Err(ParamError::DenNotAccepted(den));
        }
        Ok(object(&[
            ("bpm", bpm.map(|v| json!(v))),
            ("num", num.map(|v| json!(v))),
            ("den", den.map(|v| json!(v))),
            ("bars", bars.map(|v| json!(v))),
        ]))
    }

    pub fn date(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> Value {
        json!({
            "year": year, "month": month, "day": day,
            "hour": hour, "minute": minute, "second": second,
        })
    }

    pub fn file_info(name: &str) -> Value {
        json!({ "name": name })
    }
}

#[derive(Debug, Clone)]
pub struct RequestIds {
    next: i64,
}

impl Default for RequestIds {
    fn default() -> Self {
        RequestIds { next: 1 }
    }
}

impl RequestIds {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn next_id(&mut self) -> i64 {
        let id = self.next;
        self.next = if self.next == i64::MAX {
            1
        } else {
            self.next + 1
        };
        id
    }
}

pub fn all_method_names() -> Vec<&'static str> {
    Method::ALL.iter().map(|m| m.wire_name()).collect()
}

#[cfg(test)]
pub(crate) fn assert_matches_shape(method: Method, params: &Value) {
    let object = params
        .as_object()
        .unwrap_or_else(|| panic!("{method:?} params are not an object: {params}"));
    match param_shape(method) {
        ParamShape::None => assert!(
            object.is_empty(),
            "{method:?} takes nothing but was given {params}"
        ),
        ParamShape::Object(keys) => {
            for emitted in object.keys() {
                assert!(
                    keys.iter().any(|k| k.name == emitted),
                    "{method:?} emitted undeclared key {emitted}"
                );
            }
            for key in keys.iter().filter(|k| k.required) {
                assert!(
                    object.contains_key(key.name),
                    "{method:?} omitted required key {}",
                    key.name
                );
            }
        }
    }
}

#[cfg(test)]
mod tests;
