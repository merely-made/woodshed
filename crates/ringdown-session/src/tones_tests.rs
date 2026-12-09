//! Tone slot state over the scripted app link: a slot reads Sent only when
//! every edit since the last acknowledged write reached the guitar.
use super::link_tests::{Fake, applied_octave, linked, ready, sent};
use super::*;
use crate::app_link::{AppEvent, AppRequest, ToneEdit};
use ringdown_model::{Phase, ToneChange, ToneState};

#[test]
fn a_slot_reads_sent_only_when_every_edit_reached_the_guitar() {
    let (session, _bench, _dir, fake) = linked();
    ready(&session, &fake);
    applied_octave(&session, &fake);
    let edits = |fake: &Fake| {
        fake.sent()
            .into_iter()
            .filter(|r| matches!(r, AppRequest::ApplyEdit(_)))
            .count()
    };
    let gain = |gain_db: f32| Command::EditTone {
        slot: 0,
        change: ToneChange::Gain(gain_db),
    };
    // Shift with live apply off, then Gain with it on: Gain alone would
    // reach the guitar, so nothing is written and the slot stays local.
    session.send(Command::EditTone {
        slot: 0,
        change: ToneChange::Param {
            index: 0,
            key: "Shift".into(),
            value: -5.0,
        },
    });
    session.send(Command::SetLiveApply(true));
    session.send(gain(12.0));
    assert_eq!(edits(&fake), 0);
    let snapshot = session.snapshot();
    assert_eq!(snapshot.tone_slots[0].state, ToneState::Local);
    assert!(snapshot.tone_notice.unwrap().contains("Apply the slot"));
    session.send(Command::ApplyTone(0));
    fake.answer(&session, sent(true));
    assert_eq!(session.snapshot().tone_slots[0].state, ToneState::Sent);
    session.send(gain(13.0));
    assert_eq!(edits(&fake), 1, "after an Apply live edits go out");
    fake.answer(&session, sent(true));
    assert_eq!(session.snapshot().tone_slots[0].state, ToneState::Sent);

    // An edit while the link is down stays local, and a reconnect does not
    // restore the baseline: the vendor app may have rewritten the profile.
    fake.push(AppEvent::Phase {
        phase: Phase::Lost,
        detail: "link dropped".into(),
    });
    session.poll();
    session.send(gain(14.0));
    assert_eq!(session.snapshot().tone_slots[0].state, ToneState::Local);
    ready(&session, &fake);
    session.send(gain(15.0));
    assert_eq!(edits(&fake), 1, "no live write after a reconnect");
    assert_eq!(session.snapshot().tone_slots[0].state, ToneState::Local);
}
#[test]
fn a_reconnect_needs_an_apply_before_live_writes() {
    let (session, _bench, _dir, fake) = linked();
    ready(&session, &fake);
    applied_octave(&session, &fake);
    session.send(Command::SetLiveApply(true));
    fake.push(AppEvent::Phase {
        phase: Phase::Off,
        detail: String::new(),
    });
    session.poll();
    ready(&session, &fake);
    session.send(Command::EditTone {
        slot: 0,
        change: ToneChange::Gain(9.0),
    });
    assert!(
        !fake
            .sent()
            .iter()
            .any(|r| matches!(r, AppRequest::ApplyEdit(_))),
        "a stale baseline addresses nothing"
    );
    assert_eq!(session.snapshot().tone_slots[0].state, ToneState::Local);
}

/// The outstanding live writes, oldest first.
fn live_writes(session: &Session) -> Vec<u64> {
    let inner = session.0.borrow();
    inner
        .app
        .outstanding
        .iter()
        .filter(|(_, p)| matches!(p, crate::link::Pending::Live { .. }))
        .map(|(id, _)| *id)
        .collect()
}

#[test]
fn one_live_write_per_knob_in_flight_and_the_latest_value_wins() {
    let (session, _bench, _dir, fake) = linked();
    ready(&session, &fake);
    applied_octave(&session, &fake);
    session.send(Command::SetLiveApply(true));
    let writes = |fake: &Fake| -> Vec<ToneEdit> {
        fake.sent()
            .into_iter()
            .filter_map(|r| match r {
                AppRequest::ApplyEdit(edit) => Some(edit),
                _ => None,
            })
            .collect()
    };
    let shift = |value: f64| Command::EditTone {
        slot: 0,
        change: ToneChange::Param {
            index: 0,
            key: "Shift".into(),
            value,
        },
    };
    let later = |session: &Session| {
        session.0.borrow_mut().app.skew += LIVE_GAP * 3;
        session.poll();
    };
    session.send(shift(-10.0));
    assert_eq!(writes(&fake).len(), 1);
    // A slow link: gaps pass, but the knob's write is still in flight, so
    // nothing more goes out for it and only the latest value is kept.
    for value in [-9.0, -8.0, -7.0] {
        later(&session);
        session.send(shift(value));
        later(&session);
    }
    assert_eq!(writes(&fake).len(), 1, "no backlog behind the first write");
    // Another knob is its own key.
    session.send(Command::EditTone {
        slot: 0,
        change: ToneChange::Gain(12.0),
    });
    assert_eq!(writes(&fake).len(), 2);
    // The first write ends: the latest waiting value goes out at once.
    let first = live_writes(&session)[0];
    fake.push(AppEvent::Sent {
        request_id: first,
        parsed: true,
    });
    session.poll();
    let sent = writes(&fake);
    assert_eq!(sent.len(), 3);
    let ToneEdit::Effect { effect, .. } = &sent[2] else {
        panic!("an effect write, not {:?}", sent[2]);
    };
    assert_eq!(effect.param("Shift"), Some(-7.0));
    for request_id in live_writes(&session) {
        fake.push(AppEvent::Sent {
            request_id,
            parsed: true,
        });
    }
    later(&session);
    later(&session);
    assert_eq!(writes(&fake).len(), 3, "nothing stale lands afterwards");
    assert_eq!(session.snapshot().tone_slots[0].state, ToneState::Sent);
    // A timeout is unknown; the value waiting behind it is never sent.
    session.send(shift(-6.0));
    session.send(shift(-5.0));
    assert_eq!(writes(&fake).len(), 4);
    fake.push(AppEvent::Timeout {
        request_id: live_writes(&session)[0],
        detail: "no answer within 10s".into(),
    });
    later(&session);
    later(&session);
    assert_eq!(writes(&fake).len(), 4);
    assert_eq!(session.snapshot().tone_slots[0].state, ToneState::Unknown);
}
