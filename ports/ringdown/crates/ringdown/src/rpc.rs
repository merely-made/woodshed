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
mod tests {
    use super::*;
    use alloc::format;

    #[test]
    fn the_protocol_version_is_a_number_not_a_string() {
        let req = Request::no_params(1, Method::GetStatus);
        let encoded = req.encode().unwrap();
        assert!(
            encoded.contains("\"jsonrpc\":2.0"),
            "must be numeric 2.0, not the spec's string: {encoded}"
        );
        assert!(
            !encoded.contains("\"jsonrpc\":\"2.0\""),
            "a string here would be spec-correct and device-wrong: {encoded}"
        );
    }

    #[test]
    fn a_minimal_request_has_the_expected_shape() {
        let encoded = Request::no_params(7, Method::GetStatus).encode().unwrap();
        let v: Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(v["id"], 7);
        assert_eq!(v["method"], "GetStatus");
        assert!(v["params"].is_object());
    }

    #[test]
    fn every_method_has_a_distinct_wire_name() {
        let names = all_method_names();
        assert_eq!(names.len(), 32);
        assert!(!names.iter().any(|n| n.is_empty()), "a name failed to map");
        let mut sorted = names.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 32, "wire names must be unique");
    }

    #[test]
    fn the_irregular_wire_names_are_exact() {
        assert_eq!(Method::SetEqGain.wire_name(), "SetEQGain");
        assert_eq!(Method::SetEqBandGain.wire_name(), "SetEQBandGain");
        assert_eq!(Method::GetStatus.wire_name(), "GetStatus");
        assert_eq!(Method::AuxInDryWet.wire_name(), "AuxInDryWet");
    }

    #[test]
    fn methods_round_trip_through_their_wire_names() {
        for &method in Method::ALL {
            let encoded = serde_json::to_string(&method).unwrap();
            let decoded: Method = serde_json::from_str(&encoded).unwrap();
            assert_eq!(method, decoded);
            assert_eq!(encoded, format!("\"{}\"", method.wire_name()));
        }
    }

    #[test]
    fn a_success_response_decodes() {
        let r = Response::decode(r#"{"jsonrpc":2.0,"id":3,"result":{"batt_left":0.87}}"#).unwrap();
        assert!(r.answers(3));
        assert_eq!(r.into_result().unwrap()["batt_left"], 0.87);
    }

    #[test]
    fn an_error_response_becomes_an_err() {
        let r =
            Response::decode(r#"{"jsonrpc":2.0,"id":4,"error":{"code":-32601,"message":"no"}}"#)
                .unwrap();
        match r.into_result() {
            Err(RpcError::Device(e)) => {
                assert_eq!(e.message, "no");
                assert_eq!(e.code, -32601.0);
            }
            other => panic!("expected a device error, got {other:?}"),
        }
    }

    #[test]
    fn ids_sent_as_floats_still_match() {
        let r = Response::decode(r#"{"jsonrpc":2.0,"id":3.0,"result":null}"#).unwrap();
        assert!(r.answers(3));
        assert_eq!(r.id_as_i64(), Some(3));
    }

    #[test]
    fn a_fractional_id_answers_nothing() {
        let r = Response::decode(r#"{"jsonrpc":2.0,"id":3.5,"result":null}"#).unwrap();
        assert_eq!(r.id_as_i64(), None);
        assert!(!r.answers(3));
        assert!(!r.answers(4));
    }

    const CAPTURED_GETSTATUS_REPLY: &str = concat!(
        r#"{"jsonrpc":"2.0","id":90,"result":{"free_gb":7.634,"free_pct":0.9949,"#,
        r#""batt_left":46,"version_stm":"V1.2.3","version_esp":"V1.3.0","#,
        r#""cpu_id":"PIdXXddxLAU=","device":"H2S"}}"#,
        "\n"
    );

    #[test]
    fn the_captured_reply_parses() {
        let r = Response::decode(CAPTURED_GETSTATUS_REPLY)
            .expect("a real reply from a real device must parse");
        assert!(r.answers(90));
        assert_eq!(r.version, 2.0, "the string \"2.0\" must read as 2.0");

        let s: Status = r.result_as().unwrap();
        assert_eq!(s.device, "H2S");
        assert_eq!(s.cpu_id, "PIdXXddxLAU=");
        assert_eq!(s.version_stm, "V1.2.3");
        assert_eq!(s.version_esp, "V1.3.0");
        assert_eq!(s.battery_percent, 46.0);
        assert!((s.free_space_gb - 7.634).abs() < 1e-4);
        assert!((s.free_space_fraction - 0.9949).abs() < 1e-6);
    }

    #[test]
    fn the_captured_versions_carry_a_v_prefix() {
        let r = Response::decode(CAPTURED_GETSTATUS_REPLY).unwrap();
        let s: Status = r.result_as().unwrap();
        assert!(s.version_stm.starts_with('V'));
        assert_eq!(
            crate::handshake::Version::parse(&s.version_stm),
            crate::handshake::Version::parse("1.2.3"),
            "a V-prefixed version must read the same as a bare one"
        );
    }

    #[test]
    fn a_numeric_jsonrpc_in_a_reply_also_parses() {
        let r = Response::decode(r#"{"jsonrpc":2.0,"id":5,"result":null}"#).unwrap();
        assert_eq!(r.version, 2.0);
        assert!(r.answers(5));
    }

    #[test]
    fn a_status_result_decodes_into_its_type() {
        let r = Response::decode(
            r#"{"jsonrpc":2.0,"id":1,"result":{"device":"HyVibe","cpu_id":"DEADBEEF",
                "batt_left":0.42,"free_gb":3.5,"free_pct":58.0,
                "version_esp":"2.7.0","version_stm":"1.2.3"}}"#,
        )
        .unwrap();
        let s: Status = r.result_as().unwrap();
        assert_eq!(s.device, "HyVibe");
        assert_eq!(s.cpu_id, "DEADBEEF");
        assert_eq!(s.version_stm, "1.2.3");
        assert_eq!(s.version_esp, "2.7.0");
        assert!((s.battery_percent - 0.42).abs() < 1e-6);
    }

    #[test]
    fn a_sparse_status_still_decodes() {
        let r = Response::decode(r#"{"jsonrpc":2.0,"id":1,"result":{"device":"HyVibe"}}"#).unwrap();
        let s: Status = r.result_as().unwrap();
        assert_eq!(s.device, "HyVibe");
        assert_eq!(s.cpu_id, "");
        assert_eq!(s.battery_percent, 0.0);
    }

    #[test]
    fn a_result_absent_response_is_null_not_an_error() {
        let r = Response::decode(r#"{"jsonrpc":2.0,"id":9}"#).unwrap();
        assert!(r.answers(9));
        assert_eq!(r.into_result().unwrap(), Value::Null);
    }

    #[test]
    fn params_use_the_wire_vocabulary() {
        assert_eq!(params::bank(3)["bank_num"], 3);
        assert_eq!(params::move_bank(1, 4)["src"], 1);
        assert_eq!(params::move_bank(1, 4)["dst"], 4);
        let me = params::move_effect(2, 0, 3);
        assert_eq!(me["bank_num"], 2);
        assert_eq!(me["effect_num"], 0);
        assert_eq!(me["effect_dest"], 3);
        assert_eq!(params::bank_name(1, "Clean")["name"], "Clean");
        assert_eq!(params::eq_band_gain(2, -3.5)["band"], 2);
        assert_eq!(params::toggle(true)["toggle"], true);
    }

    #[test]
    fn request_ids_are_unique_and_start_at_one() {
        let mut ids = RequestIds::new();
        assert_eq!(ids.next_id(), 1);
        assert_eq!(ids.next_id(), 2);
        assert_eq!(ids.next_id(), 3);
    }

    #[test]
    fn request_ids_wrap_rather_than_overflow() {
        let mut ids = RequestIds { next: i64::MAX };
        assert_eq!(ids.next_id(), i64::MAX);
        assert_eq!(
            ids.next_id(),
            1,
            "must wrap to a valid id, never to 0 or negative"
        );
    }

    #[test]
    fn a_large_request_survives_llt_framing() {
        use crate::llt;

        let big = Value::Array((0..500).map(|i| serde_json::json!({ "k": i })).collect());
        let req = Request::new(11, Method::SetConfig, big);
        let encoded = req.encode().unwrap();
        assert!(encoded.len() > 514);

        let out = llt::frame_message(&encoded, req.id, 514).unwrap();
        assert!(out.is_chunked());

        let mut rebuilt = String::new();
        for frame in out.frames() {
            let v: Value = serde_json::from_str(frame.trim_end()).unwrap();
            assert_eq!(
                v["oid"].as_i64().unwrap(),
                11,
                "object id must mirror the request id"
            );
            rebuilt.push_str(v["d"].as_str().unwrap());
        }
        assert_eq!(rebuilt, encoded);
    }

    #[test]
    fn the_shape_table_covers_every_method_with_variety() {
        let mut nones = 0;
        let mut objects = 0;
        for &m in Method::ALL {
            match param_shape(m) {
                ParamShape::None => nones += 1,
                ParamShape::Object(keys) => {
                    assert!(!keys.is_empty(), "{m:?} declares an object with no keys");
                    objects += 1;
                }
            }
        }
        assert_eq!(nones + objects, Method::ALL.len());
        assert!(nones > 0 && objects > 0, "the table lost its distinctions");
        assert!(matches!(
            param_shape(Method::SetConfig),
            ParamShape::Object(_)
        ));
    }

    #[test]
    fn no_method_declares_a_duplicate_key() {
        for &m in Method::ALL {
            if let ParamShape::Object(keys) = param_shape(m) {
                for (i, a) in keys.iter().enumerate() {
                    for b in &keys[i + 1..] {
                        assert_ne!(a.name, b.name, "{m:?} declares {} twice", a.name);
                    }
                }
            }
        }
    }

    #[test]
    fn every_constructor_matches_its_declared_shape() {
        let cases: alloc::vec::Vec<(Method, Value)> = alloc::vec![
            (Method::GetStatus, params::none()),
            (Method::GetVersion, params::none()),
            (Method::Calibrate, params::none()),
            (Method::ReadConfig, params::none()),
            (Method::SaveConfig, params::none()),
            (Method::StopMetronome, params::none()),
            (Method::StopRecording, params::none()),
            (Method::ReadBank, params::bank(0)),
            (Method::SwitchBank, params::bank(3)),
            (Method::RemoveBank, params::bank(2)),
            (Method::AddBank, params::add_bank(1, serde_json::json!({}))),
            (Method::MoveBank, params::move_bank(0, 1)),
            (Method::SetBankName, params::bank_name(0, "Clean")),
            (Method::SetGainBank, params::bank_gain(0, 0.5)),
            (
                Method::AddEffect,
                params::add_effect(0, serde_json::json!({}))
            ),
            (
                Method::UpdateEffect,
                params::update_effect(0, 1, serde_json::json!({})),
            ),
            (Method::RemoveEffect, params::remove_effect(0, 1)),
            (Method::MoveEffect, params::move_effect(0, 1, 2)),
            (
                Method::SetController,
                params::set_controller(0, 1, "DryWet", "knob", Some(0.0), Some(1.0)),
            ),
            (
                Method::SetController,
                params::set_controller(0, 1, "DryWet", "knob", None, None),
            ),
            (Method::SetEqGain, params::eq_gain(0.0)),
            (Method::SetEqBandGain, params::eq_band_gain(2, -3.0)),
            (Method::AuxIn, params::toggle(true)),
            (Method::AuxOut, params::toggle(false)),
            (Method::AuxInDryWet, params::value(0.5)),
            (Method::AuxOutDryWet, params::value(0.5)),
            (
                Method::StartMetronome,
                params::metronome(Some(120), Some(4), None, None).unwrap(),
            ),
            (
                Method::UpdateMetronome,
                params::metronome(Some(96), None, None, None).unwrap(),
            ),
            (Method::StartRecording, params::start_recording(true)),
            (
                Method::SustainKiller,
                params::sustain_killer(0, Some(true), None),
            ),
            (Method::SustainKiller, params::sustain_killer(0, None, None)),
            (
                Method::GetFileInfo,
                params::file_info("/Loops/loop0001.wav")
            ),
            (Method::SetDate, params::date(2026, 8, 28, 12, 0, 0)),
        ];

        for (method, value) in &cases {
            assert_matches_shape(*method, value);
        }
    }

    #[test]
    fn absent_optionals_are_omitted_rather_than_nulled() {
        let m = params::metronome(Some(120), None, None, None).unwrap();
        assert_eq!(m, serde_json::json!({ "bpm": 120 }));
        assert!(!m.as_object().unwrap().contains_key("den"));

        let sk = params::sustain_killer(4, None, None);
        assert_eq!(sk, serde_json::json!({ "bank_num": 4 }));

        let c = params::set_controller(0, 1, "DryWet", "knob", None, None);
        assert!(!c.as_object().unwrap().contains_key("min"));

        let full = params::metronome(Some(96), Some(5), Some(16), Some(2)).unwrap();
        assert_eq!(full.as_object().unwrap().len(), 4);
    }

    #[test]
    fn metronome_params_keep_wire_order_not_alphabetical() {
        let p = params::metronome(Some(93), Some(6), Some(4), None).unwrap();
        let text = serde_json::to_string(&p).unwrap();
        let pos = |k: &str| {
            text.find(k)
                .unwrap_or_else(|| panic!("{k} missing in {text}"))
        };
        assert!(
            pos("bpm") < pos("num") && pos("num") < pos("den"),
            "alphabetized params regressed: {text}"
        );
    }

    #[test]
    fn a_den_outside_the_whitelist_is_refused_not_sent() {
        for den in [8, 32, 3, 0, 256] {
            assert_eq!(
                params::metronome(Some(120), Some(4), Some(den), None),
                Err(ParamError::DenNotAccepted(den))
            );
        }
        for den in METRONOME_DEN_ACCEPTED {
            assert!(params::metronome(Some(120), Some(4), Some(den), None).is_ok());
        }
        assert_eq!(
            params::metronome(None, None, Some(4), None).unwrap(),
            serde_json::json!({ "den": 4 })
        );
    }

    #[test]
    fn bank_and_effect_reordering_keep_their_different_keys() {
        assert_eq!(
            param_shape(Method::MoveBank),
            ParamShape::Object(&[
                ParamKey {
                    name: "src",
                    required: true
                },
                ParamKey {
                    name: "dst",
                    required: true
                },
            ])
        );
        let effect = params::move_effect(0, 1, 2);
        assert!(effect.get("effect_dest").is_some());
        assert!(effect.get("dst").is_none());
    }
}
