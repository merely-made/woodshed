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
