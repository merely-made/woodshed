//! R6: the session over a scripted app link. The link records every request
//! and answers only what a test pushes, so "sent once" is countable.
use super::*;
use crate::app_link::{AppEvent, AppRequest, GuitarStatus, MetronomeRequest, SlotOutcome};
use midi_runtime::testing::Bench;
use ringdown_model::{
    EffectCatalog, EffectKindInfo, EffectParamInfo, LinkPolicy, Outcome, Phase, Route, Screen,
    Setup, ToneChange, ToneState,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

#[derive(Clone, Default)]
pub(super) struct Fake {
    sent: Rc<RefCell<Vec<(u64, AppRequest)>>>,
    events: Rc<RefCell<Vec<AppEvent>>>,
}
impl Fake {
    pub(super) fn sent(&self) -> Vec<AppRequest> {
        self.sent.borrow().iter().map(|(_, r)| r.clone()).collect()
    }
    fn last_id(&self) -> u64 {
        self.sent.borrow().last().expect("a request").0
    }
    pub(super) fn push(&self, event: AppEvent) {
        self.events.borrow_mut().push(event);
    }
    /// Answer the newest request.
    pub(super) fn answer(&self, session: &Session, make: impl FnOnce(u64) -> AppEvent) {
        self.push(make(self.last_id()));
        session.poll();
    }
}
impl AppLink for Fake {
    fn request(&mut self, id: u64, request: AppRequest) {
        self.sent.borrow_mut().push((id, request));
    }
    fn poll(&mut self) -> Vec<AppEvent> {
        std::mem::take(&mut *self.events.borrow_mut())
    }
    fn effect_catalog(&self) -> EffectCatalog {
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
}

fn id(text: &str) -> ActionId {
    ActionId::new(text).unwrap()
}
pub(super) fn sent(parsed: bool) -> impl FnOnce(u64) -> AppEvent {
    move |request_id| AppEvent::Sent { request_id, parsed }
}
fn timeout(request_id: u64) -> AppEvent {
    AppEvent::Timeout {
        request_id,
        detail: "no answer within 10s".into(),
    }
}
fn skew(session: &Session, by: Duration) {
    session.0.borrow_mut().app.skew += by;
}

pub(super) fn linked() -> (Session, Bench, tempfile::TempDir, Fake) {
    let dir = tempfile::tempdir().unwrap();
    let bench = Bench::new();
    let session = Session::open(bench.handle.clone(), dir.path().join("settings.json"));
    let fake = Fake::default();
    session.set_app_link(Box::new(fake.clone()));
    (session, bench, dir, fake)
}
/// Connect, report Ready, answer the status read the session makes.
pub(super) fn ready(session: &Session, fake: &Fake) {
    session.send(Command::Connect(Route::App));
    assert_eq!(fake.sent().last(), Some(&AppRequest::Connect));
    fake.answer(session, |request_id| AppEvent::Done { request_id });
    fake.push(AppEvent::Phase {
        phase: Phase::Ready,
        detail: "H2S".into(),
    });
    session.poll();
    assert_eq!(fake.sent().last(), Some(&AppRequest::ReadStatus));
    fake.answer(session, |request_id| AppEvent::Status {
        request_id,
        status: GuitarStatus {
            identity: "H2S 0A1B".into(),
            firmware: "V1.2.2/V1.3.0".into(),
            battery: Some(81),
            storage_gb: Some(3.25),
        },
    });
}
/// Slot 1 holds an applied Pitch chain.
pub(super) fn applied_octave(session: &Session, fake: &Fake) {
    for change in [
        ToneChange::New,
        ToneChange::AddEffect {
            kind: "Pitch".into(),
        },
        ToneChange::Param {
            index: 0,
            key: "Shift".into(),
            value: -12.0,
        },
    ] {
        session.send(Command::EditTone { slot: 0, change });
    }
    session.send(Command::ApplyTone(0));
    assert!(matches!(
        fake.sent().last(),
        Some(AppRequest::PushSlot { slot: 0, .. })
    ));
    fake.answer(session, sent(true));
    assert_eq!(session.snapshot().tone_slots[0].state, ToneState::Sent);
}

#[test]
fn app_link_pads_switch_slots_and_status_keys_evidence() {
    let (session, _bench, _dir, fake) = linked();
    let snapshot = session.snapshot();
    assert!(snapshot.app_link_present);
    let ids: Vec<_> = snapshot.pads.iter().map(|p| p.action.to_string()).collect();
    assert!(ids.contains(&"tone-slot-9".into()) && ids.contains(&"metronome-stop".into()));
    assert_eq!(snapshot.pads.len(), 22);
    let tone3 = snapshot
        .pads
        .iter()
        .find(|p| p.action == id("tone-slot-3"))
        .unwrap();
    assert_eq!(tone3.unavailable.as_deref(), Some("App link not connected"));
    assert_eq!(snapshot.tone_slots.len(), 9);
    // Not connected: refused here, nothing reaches the link.
    session.send(Command::Trigger {
        action: id("tone-slot-3"),
        source: Source::Pad,
    });
    assert!(fake.sent().is_empty());

    ready(&session, &fake);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.battery, Some(81));
    assert_eq!(snapshot.firmware.0, "H2S 0A1B · V1.2.2/V1.3.0");
    assert!(snapshot.guitar_status.unwrap().contains("3.2 GB free"));
    session.send(Command::Trigger {
        action: id("tone-slot-3"),
        source: Source::Pad,
    });
    assert_eq!(fake.sent().last(), Some(&AppRequest::SwitchSlot(2)));
    assert_eq!(
        session.snapshot().last_report.unwrap().outcome,
        Outcome::Queued
    );
    fake.answer(&session, sent(true));
    assert_eq!(
        session.snapshot().last_report.unwrap().outcome,
        Outcome::Accepted
    );
    session.send(Command::Trigger {
        action: id("metronome-start"),
        source: Source::Pad,
    });
    assert_eq!(
        fake.sent().last(),
        Some(&AppRequest::Metronome(MetronomeRequest::Start))
    );
    // Evidence is keyed to the guitar the link read.
    session.send(Command::MarkEvidence {
        action: id("tone-slot-3"),
        evidence: ringdown_model::Evidence::Confirmed { on: "today".into() },
    });
    let snapshot = session.snapshot();
    let (_, evidence) = snapshot
        .evidence
        .iter()
        .find(|(action, _)| *action == id("tone-slot-3"))
        .unwrap();
    assert_ne!(*evidence, ringdown_model::Evidence::Untested);
}

#[test]
fn a_timeout_is_unknown_and_never_sent_again() {
    let (session, _bench, _dir, fake) = linked();
    ready(&session, &fake);
    session.send(Command::Trigger {
        action: id("tone-slot-2"),
        source: Source::Pad,
    });
    fake.answer(&session, timeout);
    let report = session.snapshot().last_report.unwrap();
    assert_eq!(report.outcome, Outcome::Uncertain);
    assert!(report.detail.contains("not retried"), "{}", report.detail);

    session.send(Command::EditTone {
        slot: 4,
        change: ToneChange::New,
    });
    session.send(Command::ApplyTone(4));
    let before = fake.sent().len();
    fake.answer(&session, timeout);
    for _ in 0..5 {
        skew(&session, Duration::from_secs(2));
        session.poll();
    }
    assert_eq!(fake.sent().len(), before, "nothing resent");
    let slot = &session.snapshot().tone_slots[4];
    assert_eq!(slot.state, ToneState::Unknown);
    assert!(slot.result.as_deref().unwrap().contains("not retried"));
}

#[test]
fn one_link_at_a_time_releases_the_other_first() {
    let (session, mut bench, _dir, fake) = linked();
    session.send(Command::SetLinkPolicy(LinkPolicy::OneAtATime {
        auto_switch_by_screen: true,
    }));
    // The pedal output is ready: the app connect waits for its release.
    session.send(Command::ScreenShown(Screen::Tones));
    assert_eq!(
        session.take_route_requests(),
        [RouteRequest::Release(Route::Pedal)]
    );
    session.poll();
    assert!(fake.sent().is_empty(), "nothing before the pedal lets go");
    bench.replace_output();
    session.poll();
    assert_eq!(fake.sent(), [AppRequest::Connect]);
    fake.answer(&session, |request_id| AppEvent::Done { request_id });
    fake.push(AppEvent::Phase {
        phase: Phase::Ready,
        detail: String::new(),
    });
    session.poll();
    // Play asks for the pedal: the app link is released first.
    session.send(Command::ScreenShown(Screen::Play));
    assert_eq!(fake.sent().last(), Some(&AppRequest::Release));
    assert!(session.take_route_requests().is_empty());
    fake.push(AppEvent::Phase {
        phase: Phase::Off,
        detail: "Released".into(),
    });
    session.poll();
    assert_eq!(
        session.take_route_requests(),
        [RouteRequest::Connect(Route::Pedal)]
    );
    let _ = bench.drain();
}

#[test]
fn hold_both_suggests_the_other_policy_but_never_switches() {
    let (session, bench, _dir, fake) = linked();
    session.send(Command::Connect(Route::App));
    assert!(session.take_route_requests().is_empty(), "pedal left alone");
    assert_eq!(fake.sent(), [AppRequest::Connect]);
    session.poll();
    bench.replace_output();
    session.poll();
    let snapshot = session.snapshot();
    assert!(snapshot.link_notice.unwrap().contains("One link at a time"));
    assert_eq!(snapshot.link_policy, LinkPolicy::HoldBoth);

    // Lost after the window: no notice.
    let (session, bench, _dir, _fake) = linked();
    session.send(Command::Connect(Route::App));
    session.poll();
    skew(&session, PEDAL_LOSS_WINDOW + Duration::from_millis(10));
    bench.replace_output();
    session.poll();
    assert!(session.snapshot().link_notice.is_none());
}

#[test]
fn live_edits_coalesce_to_one_write_per_knob_per_gap() {
    let (session, _bench, _dir, fake) = linked();
    ready(&session, &fake);
    applied_octave(&session, &fake);
    let edits = |fake: &Fake| {
        fake.sent()
            .into_iter()
            .filter(|r| matches!(r, AppRequest::ApplyEdit(_)))
            .count()
    };
    let shift = |value: f64| Command::EditTone {
        slot: 0,
        change: ToneChange::Param {
            index: 0,
            key: "shift".into(),
            value,
        },
    };
    // Live apply off: local only.
    session.send(shift(-11.0));
    assert_eq!(edits(&fake), 0);
    assert_eq!(session.snapshot().tone_slots[0].state, ToneState::Local);

    session.send(Command::SetLiveApply(true));
    // That local edit never reached the guitar: Apply before live writes.
    session.send(Command::ApplyTone(0));
    fake.answer(&session, sent(true));
    session.send(shift(-10.0));
    assert_eq!(edits(&fake), 1, "the first edit goes at once");
    session.send(shift(-9.0));
    session.send(shift(-8.0));
    session.send(Command::EditTone {
        slot: 0,
        change: ToneChange::Gain(12.0),
    });
    assert_eq!(edits(&fake), 2, "another knob has its own gap");
    session.poll();
    assert_eq!(edits(&fake), 2, "the same knob waits");
    // Its first write is answered; the gap still holds the next one back.
    let first = session.0.borrow().app.outstanding.keys().copied().min();
    fake.push(AppEvent::Sent {
        request_id: first.unwrap(),
        parsed: true,
    });
    session.poll();
    assert_eq!(edits(&fake), 2, "the gap still applies");
    skew(&session, LIVE_GAP);
    session.poll();
    assert_eq!(edits(&fake), 3, "one write carries the latest value");
    let AppRequest::ApplyEdit(ToneEdit::Effect { effect, .. }) =
        fake.sent().last().cloned().unwrap()
    else {
        panic!("an effect write");
    };
    assert_eq!(effect.param("Shift"), Some(-8.0));
    session.poll();
    skew(&session, LIVE_GAP);
    session.poll();
    assert_eq!(edits(&fake), 3, "nothing pending, nothing sent");
    // Answer every write: the slot is sent again.
    let ids: Vec<u64> = session.0.borrow().app.outstanding.keys().copied().collect();
    for request_id in ids {
        fake.push(AppEvent::Sent {
            request_id,
            parsed: true,
        });
    }
    session.poll();
    assert_eq!(session.snapshot().tone_slots[0].state, ToneState::Sent);
    // A shape change stops live writes until the next Apply.
    session.send(Command::EditTone {
        slot: 0,
        change: ToneChange::AddEffect {
            kind: "Reverb".into(),
        },
    });
    session.send(shift(-7.0));
    assert_eq!(edits(&fake), 3);
}

fn song() -> Setup {
    Setup {
        id: ringdown_model::SetupId::new("song-one").unwrap(),
        name: "Song One".into(),
        tone_slot: Some(2),
        bpm: Some(96.0),
        meter: Some((3, 4)),
        pattern: Some("06-Waltz".into()),
        note: String::new(),
    }
}
fn with_song(session: &Session) {
    session.send(Command::AddSetup {
        name: "Song One".into(),
    });
    session.send(Command::EditSetup(song()));
}

#[test]
fn setups_apply_part_by_part_and_stop_on_the_first_unknown() {
    // No app link in this build: every part is skipped.
    let dir = tempfile::tempdir().unwrap();
    let plain = Session::open(Bench::new().handle.clone(), dir.path().join("s.json"));
    with_song(&plain);
    plain.send(Command::LoadSetup(song().id));
    let notice = plain.snapshot().notice.unwrap();
    assert!(
        notice.contains("tone slot 3 skipped (no app link)"),
        "{notice}"
    );
    assert!(notice.contains("pattern reminder: 06-Waltz"), "{notice}");

    let (session, _bench, _dir, fake) = linked();
    with_song(&session);
    // A link that is not connected is no route.
    session.send(Command::LoadSetup(song().id));
    let notice = session.snapshot().notice.unwrap();
    assert!(notice.contains("skipped (no route)"), "{notice}");
    assert!(fake.sent().is_empty());

    ready(&session, &fake);
    session.send(Command::LoadSetup(song().id));
    assert_eq!(fake.sent().last(), Some(&AppRequest::SwitchSlot(2)));
    fake.answer(&session, |request_id| AppEvent::Refused {
        request_id,
        reason: "device error".into(),
    });
    assert_eq!(
        fake.sent().last(),
        Some(&AppRequest::Metronome(MetronomeRequest::Set {
            bpm: Some(96),
            beats_per_bar: Some(3),
        }))
    );
    fake.answer(&session, sent(true));
    let notice = session.snapshot().notice.unwrap();
    assert!(
        notice.contains("tone slot 3 refused (device error)"),
        "{notice}"
    );
    assert!(
        notice.contains("metronome (96 BPM, 3 beats per bar, beat unit not sent) applied"),
        "{notice}"
    );

    let before = fake.sent().len();
    session.send(Command::NextSetup);
    assert_eq!(fake.sent().len(), before + 1);
    fake.answer(&session, timeout);
    assert_eq!(fake.sent().len(), before + 1, "stopped after the unknown");
    let notice = session.snapshot().notice.unwrap();
    assert!(notice.contains("tone slot 3 unknown"), "{notice}");
    assert!(
        notice.contains("not sent (stopped after an unknown outcome)"),
        "{notice}"
    );
}

#[test]
fn snapshot_restore_and_usb_import_report_per_slot() {
    let (session, _bench, dir, fake) = linked();
    ready(&session, &fake);
    applied_octave(&session, &fake);
    session.send(Command::SnapshotTones { path: None });
    assert!(dir.path().join(TONES_FILE).exists());
    session.send(Command::EditTone {
        slot: 0,
        change: ToneChange::Clear,
    });
    session.send(Command::RestoreTones { path: None });
    let Some(AppRequest::RestoreProfile(slots)) = fake.sent().last().cloned() else {
        panic!("a restore");
    };
    assert_eq!(slots.len(), 9);
    assert!(slots[0].is_some() && slots[1].is_none());
    let request_id = fake.last_id();
    for (slot, outcome) in [
        (0, SlotOutcome::Sent { parsed: true }),
        (1, SlotOutcome::Skipped),
    ] {
        fake.push(AppEvent::Slot {
            request_id,
            slot,
            outcome,
        });
    }
    fake.push(AppEvent::Done { request_id });
    session.poll();
    let snapshot = session.snapshot();
    assert_eq!(snapshot.tone_slots[0].state, ToneState::Sent);
    assert_eq!(
        snapshot.tone_slots[1].result.as_deref(),
        Some("Nothing to restore")
    );
    assert!(snapshot.tone_notice.unwrap().contains("Restore finished"));

    // USB import fills local only.
    let volume = tempfile::tempdir().unwrap();
    std::fs::create_dir(volume.path().join("Drums")).unwrap();
    std::fs::write(
        volume.path().join("config_user.json"),
        r#"{"user_banks": [
            {"name": "Hall", "gain": 18, "effects": [{"type": "Reverb", "preset": "default",
             "bypass": false, "params": [{"key": "Decay", "value": 2.5}]}], "fbk_onoff": true},
            null,
            {"name": "Odd", "gain": 10, "effects": [{"type": "Fuzz", "params": []}]}
        ]}"#,
    )
    .unwrap();
    session.send(Command::SetUsbVolume(Some(volume.path().to_path_buf())));
    let before = fake.sent().len();
    session.send(Command::ImportTonesFromUsb);
    assert_eq!(fake.sent().len(), before, "import sends nothing");
    let snapshot = session.snapshot();
    let hall = &snapshot.tone_slots[0];
    assert_eq!(hall.state, ToneState::Local);
    assert_eq!(
        hall.tone.as_ref().unwrap().chain[0].param("Decay"),
        Some(2.5)
    );
    assert!(
        snapshot.tone_slots[2]
            .result
            .as_deref()
            .unwrap()
            .contains("Unknown effect")
    );
    assert!(snapshot.tone_notice.unwrap().contains("Imported 1 of 9"));
}

#[test]
fn a_build_without_a_link_shows_no_app_actions() {
    let (session, _bench, dir, _fake) = linked();
    session.send(Command::SetLinkPolicy(LinkPolicy::HoldBoth));
    // The appended actions are data in the file now; a default build reading
    // it shows none of them.
    let plain = Session::open(
        Bench::new().handle.clone(),
        dir.path().join("settings.json"),
    );
    let snapshot = plain.snapshot();
    assert!(!snapshot.app_link_present);
    assert_eq!(snapshot.pads.len(), 11);
    assert_eq!(snapshot.actions.len(), 11);
    assert!(snapshot.tone_slots.is_empty());
}
