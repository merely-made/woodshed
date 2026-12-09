//! Outcomes that must read unknown: a slot rewritten part way, a split
//! message rejected after earlier frames went out, and a worker that died
//! holding requests.
use super::tests::{ask, connected, last, octave, yes};
use super::*;
use crate::worker::{Failure, failure};
use ringdown::llt::LltCode;
use ringdown_client::TransportError;
use ringdown_client::testing::ScriptedLink;
use ringdown_model::{Phase, ToneSpec};
use ringdown_session::SlotOutcome;
use serde_json::Value;
use std::sync::Mutex;
use std::time::{Duration, Instant};

fn no() -> Option<Value> {
    Some(Value::Bool(false))
}
fn push(tone: ToneSpec) -> AppRequest {
    AppRequest::PushSlot { slot: 3, tone }
}

#[test]
fn a_false_answer_after_the_drain_is_unknown_not_refused() {
    // One effect drained (true, false), then add, a refused name, gain.
    let (mut link, log) = connected(vec![yes(), no(), yes(), no(), yes()]);
    let event = last(ask(&mut link, 2, push(octave())));
    assert!(
        matches!(&event, AppEvent::Timeout { request_id: 2, detail } if detail.contains("unknown")),
        "{event:?}"
    );
    assert_eq!(log.methods().len(), 5, "nothing resent");
}

#[test]
fn a_chain_that_never_drains_is_unknown() {
    let script = std::iter::repeat_with(yes)
        .take(ringdown_client::MAX_DRAIN)
        .collect();
    let (mut link, log) = connected(script);
    let event = last(ask(&mut link, 2, push(octave())));
    assert!(
        matches!(event, AppEvent::Timeout { request_id: 2, .. }),
        "{event:?}"
    );
    assert_eq!(log.methods().len(), ringdown_client::MAX_DRAIN);
}

#[test]
fn a_restore_stops_when_a_rewritten_slot_answers_false() {
    // Slot 1: empty chain, add, name answered false. Slot 2 is not sent.
    let (mut link, log) = connected(vec![no(), yes(), no(), yes()]);
    let events = ask(
        &mut link,
        2,
        AppRequest::RestoreProfile(vec![Some(octave()), Some(octave())]),
    );
    let outcomes: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            AppEvent::Slot { outcome, .. } => Some(outcome.clone()),
            _ => None,
        })
        .collect();
    assert!(
        matches!(outcomes[0], SlotOutcome::Unknown(_)),
        "{outcomes:?}"
    );
    assert_eq!(outcomes[1], SlotOutcome::NotSent);
    assert_eq!(log.methods().len(), 4);
}

#[test]
fn a_chunk_rejected_after_earlier_frames_is_unknown() {
    let rejected = |frame| TransportError::ChunkRejected {
        frame,
        code: LltCode::Abort,
    };
    assert!(matches!(failure(&rejected(1)), Failure::Refused(_)));
    assert!(matches!(failure(&rejected(2)), Failure::Unknown(_)));
}

/// Opens only when the test says so, and then panics on the worker thread.
struct Dies(Mutex<std::sync::mpsc::Receiver<()>>);
impl Opener for Dies {
    type Device = ringdown_client::Guitar<ScriptedLink>;
    async fn open(&mut self) -> Result<Self::Device, String> {
        let _ = self.0.lock().unwrap().recv();
        panic!("fixture: the app-link worker dies");
    }
}

#[test]
fn a_dead_worker_ends_every_request_once_as_unknown() {
    let (go, gate) = std::sync::mpsc::channel();
    let mut link = AppLinkWorker::spawn_with(Dies(Mutex::new(gate)));
    link.request(1, AppRequest::Connect);
    link.request(2, AppRequest::SwitchSlot(1));
    link.request(3, AppRequest::ReadStatus);
    go.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut events = Vec::new();
    while !events.iter().any(|e| {
        matches!(
            e,
            AppEvent::Phase {
                phase: Phase::Lost,
                ..
            }
        )
    }) {
        assert!(Instant::now() < deadline, "{events:?}");
        events.extend(link.poll());
        std::thread::sleep(Duration::from_millis(1));
    }
    for id in 1..=3 {
        let answers: Vec<_> = events.iter().filter(|e| e.answers() == Some(id)).collect();
        assert!(
            matches!(answers[..], [AppEvent::Timeout { .. }]),
            "{id}: {events:?}"
        );
    }
    assert!(link.poll().is_empty(), "nothing more once settled");
    // A later request is refused at once: nothing was sent.
    link.request(4, AppRequest::SwitchSlot(2));
    assert!(matches!(
        &link.poll()[..],
        [AppEvent::Refused { request_id: 4, .. }]
    ));
}

#[test]
fn a_session_settles_when_its_worker_dies() {
    let (go, gate) = std::sync::mpsc::channel();
    let link = AppLinkWorker::spawn_with(Dies(Mutex::new(gate)));
    let dir = tempfile::tempdir().unwrap();
    let bench = midi_runtime::testing::Bench::new();
    let session = ringdown_session::Session::open(bench.handle.clone(), dir.path().join("s.json"));
    session.set_app_link(Box::new(link));
    session.send(ringdown_model::Command::Connect(ringdown_model::Route::App));
    go.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while session.needs_service() {
        assert!(Instant::now() < deadline, "{:?}", session.snapshot().routes);
        session.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    let app = session.snapshot().route(ringdown_model::Route::App);
    assert_eq!(app.phase, Phase::Lost);
}
