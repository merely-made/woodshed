//! Every request over the scripted link from `ringdown-client`: what reaches
//! the wire, what comes back, and that an unknown outcome is never resent.
use super::*;
use ringdown_client::testing::{ScriptLog, ScriptedLink};
use ringdown_client::{Guitar, Transport};
use ringdown_model::{Phase, ToneEffect, ToneParam, ToneSpec};
use ringdown_session::{MetronomeRequest, SlotOutcome, ToneEdit};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

struct Scripted(Option<ScriptedLink>);
impl Opener for Scripted {
    type Device = Guitar<ScriptedLink>;
    async fn open(&mut self) -> Result<Guitar<ScriptedLink>, String> {
        self.0
            .take()
            .map(|link| Guitar::over(link, Transport::Llt))
            .ok_or_else(|| "no guitar found".into())
    }
}

fn spawn(script: Vec<Option<Value>>) -> (AppLinkWorker, ScriptLog) {
    let link = ScriptedLink::script(script);
    let log = link.log();
    (AppLinkWorker::spawn_with(Scripted(Some(link))), log)
}
/// Send one request and collect events until it is answered.
pub(super) fn ask(link: &mut AppLinkWorker, id: u64, request: AppRequest) -> Vec<AppEvent> {
    link.request(id, request);
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut events = Vec::new();
    while Instant::now() < deadline {
        events.extend(link.poll());
        if events.iter().any(|event| event.answers() == Some(id)) {
            return events;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("request {id} was not answered: {events:?}");
}
pub(super) fn last(events: Vec<AppEvent>) -> AppEvent {
    events.into_iter().last().expect("an answer")
}
pub(super) fn connected(script: Vec<Option<Value>>) -> (AppLinkWorker, ScriptLog) {
    let (mut link, log) = spawn(script);
    let events = ask(&mut link, 1, AppRequest::Connect);
    assert_eq!(
        events,
        [
            AppEvent::Phase {
                phase: Phase::Connecting,
                detail: "Looking for the guitar".into()
            },
            AppEvent::Phase {
                phase: Phase::Ready,
                detail: "Connected".into()
            },
            AppEvent::Done { request_id: 1 },
        ]
    );
    (link, log)
}
pub(super) fn yes() -> Option<Value> {
    Some(Value::Bool(true))
}
pub(super) fn octave() -> ToneSpec {
    ToneSpec {
        chain: vec![ToneEffect {
            params: vec![ToneParam {
                key: "shift".into(),
                value: -12.0,
            }],
            ..ToneEffect::new("Pitch")
        }],
        ..ToneSpec::new("Octave", 20.0)
    }
}
/// The request ids `ReadConfig` would need are never written.
fn no_read_config(log: &ScriptLog) {
    assert!(
        !log.methods()
            .iter()
            .any(|m| m.eq_ignore_ascii_case("ReadConfig")),
        "{:?}",
        log.methods()
    );
}

#[test]
fn connect_release_and_nothing_without_a_connection() {
    let (mut link, log) = spawn(vec![]);
    assert_eq!(
        last(ask(&mut link, 7, AppRequest::SwitchSlot(1))),
        AppEvent::Refused {
            request_id: 7,
            reason: "App link not connected; nothing sent".into(),
        }
    );
    assert_eq!(
        last(ask(&mut link, 8, AppRequest::Release)),
        AppEvent::Done { request_id: 8 }
    );
    let (mut link, _) = connected(vec![]);
    assert_eq!(
        ask(&mut link, 2, AppRequest::Release),
        [
            AppEvent::Phase {
                phase: Phase::Off,
                detail: "Released".into()
            },
            AppEvent::Done { request_id: 2 },
        ]
    );
    // The scripted guitar was handed back; a second connect finds none.
    assert!(matches!(
        last(ask(&mut link, 3, AppRequest::Connect)),
        AppEvent::Refused { request_id: 3, .. }
    ));
    assert!(log.written().is_empty());
}

#[test]
fn read_status_maps_identity_firmware_battery_and_storage() {
    let (mut link, log) = connected(vec![Some(json!({
        "device": "H2S", "cpu_id": "DEADBEEF", "batt_left": 80.6, "free_gb": 3.25,
        "free_pct": 0.41, "version_esp": "V1.3.0", "version_stm": "V1.2.2"
    }))]);
    let AppEvent::Status { request_id, status } = last(ask(&mut link, 2, AppRequest::ReadStatus))
    else {
        panic!("a status");
    };
    assert_eq!(request_id, 2);
    assert_eq!(status.identity, "H2S DEADBEEF");
    assert_eq!(status.firmware, "DSP V1.2.2 / wireless V1.3.0");
    assert_eq!(status.battery, Some(81));
    assert_eq!(status.storage_gb, Some(3.25));
    assert_eq!(log.methods(), ["GetStatus"]);
}

#[test]
fn switch_slot_sends_switch_bank_and_carries_the_reply() {
    let (mut link, log) = connected(vec![yes(), Some(Value::Bool(false))]);
    assert_eq!(
        last(ask(&mut link, 2, AppRequest::SwitchSlot(2))),
        AppEvent::Sent {
            request_id: 2,
            parsed: true,
        }
    );
    assert_eq!(
        last(ask(&mut link, 3, AppRequest::SwitchSlot(8))),
        AppEvent::Sent {
            request_id: 3,
            parsed: false,
        }
    );
    assert_eq!(log.methods(), ["SwitchBank", "SwitchBank"]);
    assert!(
        log.written()[0].contains(r#""params":{"bank_num":2}"#),
        "{}",
        log.written()[0]
    );
}

#[test]
fn live_edits_write_one_call_each_and_refuse_unknown_knobs_before_the_wire() {
    let (mut link, log) = connected(vec![yes(), yes(), yes()]);
    let edits = [
        ToneEdit::Effect {
            slot: 4,
            index: 0,
            effect: octave().chain[0].clone(),
        },
        ToneEdit::Gain {
            slot: 4,
            gain_db: 12.0,
        },
        ToneEdit::SustainKilled {
            slot: 4,
            killed: true,
        },
    ];
    for (id, edit) in (2..).zip(edits) {
        assert_eq!(
            last(ask(&mut link, id, AppRequest::ApplyEdit(edit))),
            AppEvent::Sent {
                request_id: id,
                parsed: true,
            }
        );
    }
    assert_eq!(
        log.methods(),
        ["UpdateEffect", "SetGainBank", "SustainKiller"]
    );
    // Canonical key spelling on the wire.
    assert!(
        log.written()[0].contains(r#""key":"Shift""#),
        "{}",
        log.written()[0]
    );
    let bad = ToneEdit::Effect {
        slot: 4,
        index: 0,
        effect: ToneEffect {
            params: vec![ToneParam {
                key: "Frequency".into(),
                value: 1.0,
            }],
            ..ToneEffect::new("Tremolo")
        },
    };
    assert!(matches!(
        last(ask(&mut link, 9, AppRequest::ApplyEdit(bad))),
        AppEvent::Refused { request_id: 9, .. }
    ));
    assert_eq!(log.methods().len(), 3, "nothing written for a refused knob");
}

#[test]
fn push_slot_drains_then_writes_chain_name_and_gain() {
    // Two effects drained (true, true, false), then add, name, gain.
    let script = vec![yes(), yes(), Some(Value::Bool(false)), yes(), yes(), yes()];
    let (mut link, log) = connected(script);
    let event = last(ask(
        &mut link,
        2,
        AppRequest::PushSlot {
            slot: 3,
            tone: octave(),
        },
    ));
    assert_eq!(
        event,
        AppEvent::Sent {
            request_id: 2,
            parsed: true,
        }
    );
    assert_eq!(
        log.methods(),
        [
            "RemoveEffect",
            "RemoveEffect",
            "RemoveEffect",
            "AddEffect",
            "SetBankName",
            "SetGainBank",
        ]
    );
}

#[test]
fn restore_reports_each_slot_and_stops_at_the_first_unknown() {
    // Slot 1: drain (false) and three writes; slot 3: silence on its drain.
    let script = vec![
        Some(Value::Bool(false)),
        yes(),
        yes(),
        yes(),
        None,
        yes(),
        yes(),
    ];
    let (mut link, log) = connected(script);
    let slots = vec![Some(octave()), None, Some(octave()), Some(octave())];
    let events = ask(&mut link, 2, AppRequest::RestoreProfile(slots));
    let outcomes: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            AppEvent::Slot { slot, outcome, .. } => Some((*slot, outcome.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(outcomes[0], (0, SlotOutcome::Sent { parsed: true }));
    assert_eq!(outcomes[1], (1, SlotOutcome::Skipped));
    assert!(matches!(outcomes[2], (2, SlotOutcome::Unknown(_))));
    assert_eq!(outcomes[3], (3, SlotOutcome::NotSent));
    assert_eq!(events.last(), Some(&AppEvent::Done { request_id: 2 }));
    assert_eq!(log.methods().len(), 5, "nothing after the silent write");
}

#[test]
fn metronome_start_stop_and_set_never_write_the_beat_unit() {
    let (mut link, log) = connected(vec![yes(), yes(), yes()]);
    for (id, request) in (2..).zip([
        MetronomeRequest::Start,
        MetronomeRequest::Set {
            bpm: Some(96),
            beats_per_bar: Some(3),
        },
        MetronomeRequest::Stop,
    ]) {
        assert_eq!(
            last(ask(&mut link, id, AppRequest::Metronome(request))),
            AppEvent::Sent {
                request_id: id,
                parsed: true,
            }
        );
    }
    assert_eq!(
        log.methods(),
        ["StartMetronome", "UpdateMetronome", "StopMetronome"]
    );
    assert!(
        log.written()[1].ends_with(r#""params":{"bpm":96,"num":3}}"#),
        "{}",
        log.written()[1]
    );
}

/// A minimal loop file: the vendor's six values in `JUNK`, then four bytes.
fn loop_wav() -> Vec<u8> {
    let mut bytes = Vec::new();
    let u32le = |v: u32| v.to_le_bytes();
    bytes.extend(b"RIFF");
    bytes.extend(u32le(88));
    bytes.extend(b"WAVEJUNK");
    bytes.extend(u32le(40));
    bytes.extend(b"HyVibe loop file");
    for value in [1, 200, 7, 8, 4, 0] {
        bytes.extend(u32le(value));
    }
    bytes.extend(b"fmt ");
    bytes.extend(u32le(16));
    bytes.extend([1, 0, 1, 0]);
    bytes.extend(u32le(44_100));
    bytes.extend(u32le(88_200));
    bytes.extend([2, 0, 16, 0]);
    bytes.extend(b"data");
    bytes.extend(u32le(4));
    bytes.extend([0, 0, 0, 0]);
    bytes
}

#[test]
fn fetch_latest_loop_checks_and_writes_a_new_file() {
    let wav = loop_wav();
    let info = json!({ "size": wav.len(), "crc32": ringdown::crc32::compute(&wav) });
    let hex: String = wav.iter().map(|b| format!("{b:02X}")).collect();
    let script = vec![
        Some(json!("/Loops/loop0002.wav")),
        Some(info.clone()),
        Some(info),
        Some(Value::String(hex)),
    ];
    let (mut link, log) = connected(script);
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("guitar-loop.wav");
    let event = last(ask(
        &mut link,
        2,
        AppRequest::FetchLatestLoop { to: to.clone() },
    ));
    assert_eq!(
        event,
        AppEvent::LoopFetched {
            request_id: 2,
            path: to.clone(),
            bpm: 200,
            meter: (7, 8),
            bars: 4,
        }
    );
    assert_eq!(std::fs::read(&to).unwrap(), wav);
    assert_eq!(
        log.methods(),
        [
            "GetLastRecordingName",
            "GetFileInfo",
            "GetFileInfo",
            "DumpFile"
        ]
    );
    assert!(log.written()[1].contains("loop0001.wav"));
}

#[test]
fn a_timeout_is_unknown_and_the_request_is_sent_once() {
    let (mut link, log) = connected(vec![None, yes()]);
    let AppEvent::Timeout { request_id, detail } =
        last(ask(&mut link, 2, AppRequest::SwitchSlot(5)))
    else {
        panic!("a timeout");
    };
    assert_eq!(request_id, 2);
    assert!(detail.contains("timed out"), "{detail}");
    assert_eq!(log.methods(), ["SwitchBank"], "sent once, not retried");
    // The connection stays; the next request is its own.
    assert_eq!(
        last(ask(&mut link, 3, AppRequest::SwitchSlot(6))),
        AppEvent::Sent {
            request_id: 3,
            parsed: true,
        }
    );
    assert_eq!(log.methods().len(), 2);
    no_read_config(&log);
}

#[test]
fn the_catalog_lists_the_thirteen_kinds_and_states_no_ranges() {
    let catalog = catalog();
    assert_eq!(catalog.kinds.len(), 13);
    let tremolo = catalog.kind("Tremolo").unwrap();
    assert_eq!(tremolo.key("lfo"), Ok("LFO"));
    assert!(
        catalog
            .kinds
            .iter()
            .flat_map(|k| &k.params)
            .all(|p| p.min.is_none() && p.max.is_none() && p.default.is_none() && p.unit.is_none())
    );
    assert_eq!(catalog.default_gain_db, Some(20.0));
    // Tones built against the catalog convert and round-trip.
    let tone = octave();
    tone.validate(&catalog).unwrap();
    let mut back = super::tone(&bank(&tone).unwrap());
    back.chain[0].params[0].key = "shift".into();
    assert_eq!(back, tone);
}

#[test]
fn a_session_switches_a_slot_through_the_worker() {
    let status = json!({ "device": "H2S", "cpu_id": "01", "batt_left": 50.0, "free_gb": 1.0,
        "free_pct": 0.1, "version_esp": "E", "version_stm": "S" });
    let (link, log) = spawn(vec![Some(status), yes()]);
    let dir = tempfile::tempdir().unwrap();
    let bench = midi_runtime::testing::Bench::new();
    let session = ringdown_session::Session::open(bench.handle.clone(), dir.path().join("s.json"));
    session.set_app_link(Box::new(link));
    session.send(ringdown_model::Command::Connect(ringdown_model::Route::App));
    let until = |done: &dyn Fn(&ringdown_model::Snapshot) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            session.poll();
            if done(&session.snapshot()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("{:?}", session.snapshot().routes);
    };
    until(&|s| s.battery.is_some());
    session.send(ringdown_model::Command::Trigger {
        action: ringdown_model::ActionId::new("tone-slot-3").unwrap(),
        source: ringdown_model::Source::Pad,
    });
    until(&|s| {
        s.last_report
            .as_ref()
            .is_some_and(|r| r.outcome == ringdown_model::Outcome::Accepted)
    });
    assert_eq!(log.methods(), ["GetStatus", "SwitchBank"]);
    no_read_config(&log);
}
