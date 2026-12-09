//! Tone slot state over the scripted app link: a slot reads Sent only when
//! every edit since the last acknowledged write reached the guitar.
use super::link_tests::{Fake, applied_octave, linked, ready, sent};
use super::*;
use crate::app_link::{AppEvent, AppRequest};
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
