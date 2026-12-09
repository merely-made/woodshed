use super::*;
use crate::ClockCmd;
use ringdown_model::{ActionId, Press, Profile};
use std::sync::mpsc::Receiver;

fn id(text: &str) -> ActionId {
    ActionId::new(text).unwrap()
}
fn fixture() -> (
    Controller,
    Dispatcher,
    Receiver<ClockCmd>,
    Vec<ActionDef>,
    u64,
    Target,
) {
    let (dispatcher, rx) = crate::pedal::fixture();
    let mut profile = Profile::seed();
    let next = profile.action_mut(&id("effect-next")).unwrap();
    let binding = next.binding_mut().unwrap();
    binding.enabled = true;
    binding.number = 67;
    next.mapping.controller = Some(ControllerBinding {
        channel: 2,
        kind: ControllerKind::ControlChange,
        number: 20,
    });
    let actions = profile.actions;
    let mut controller = Controller::default();
    let epoch = controller.replace_source(true, &dispatcher);
    let target = Target {
        revision: 1,
        generation: Some(7),
    };
    controller.configure(&actions, false, Some(target));
    controller.configure(&actions, true, Some(target));
    (controller, dispatcher, rx, actions, epoch, target)
}
fn cc(value: u8) -> MidiEvent {
    MidiEvent::ControlChange {
        channel: 1,
        controller: 20,
        value,
    }
}
fn complete(rx: &Receiver<ClockCmd>) {
    let ClockCmd::Pedal(mut request) = rx.try_recv().unwrap() else {
        panic!("not pedal")
    };
    assert_eq!(request.messages[0], [176, 67, 127]);
    request.finish(Outcome::Accepted, "admission fixture; no native send");
}
fn next_mut(actions: &mut [ActionDef]) -> &mut ActionDef {
    actions
        .iter_mut()
        .find(|a| a.id.as_str() == "effect-next")
        .unwrap()
}
#[test]
fn callback_admits_without_frame_poll_and_holds_cannot_retrigger() {
    let (mut c, d, rx, _, epoch, _) = fixture();
    c.receive(epoch, cc(127), &d); // unknown initial hold
    assert!(rx.try_recv().is_err());
    c.receive(epoch, cc(0), &d);
    c.receive(epoch, cc(127), &d);
    complete(&rx);
    for _ in 0..64 {
        c.receive(epoch, cc(100), &d);
    }
    assert!(rx.try_recv().is_err());
    c.receive(epoch, cc(0), &d);
    c.receive(epoch, cc(127), &d);
    complete(&rx);
}
#[test]
fn unarmed_history_is_observed_without_replaying_on_arm() {
    let (mut c, d, rx, actions, epoch, target) = fixture();
    c.configure(&actions, false, Some(target));
    c.receive(epoch, cc(0), &d);
    c.receive(epoch, cc(127), &d);
    c.configure(&actions, true, Some(target));
    c.receive(epoch, cc(127), &d);
    assert!(rx.try_recv().is_err());
    c.receive(epoch, cc(0), &d);
    c.receive(epoch, cc(127), &d);
    complete(&rx);
}
#[test]
fn source_and_receiver_changes_need_disarm_ack_and_fresh_release() {
    let (mut c, d, rx, actions, epoch, target) = fixture();
    c.receive(epoch, cc(0), &d);
    let next = c.replace_source(true, &d);
    c.take_invalidation();
    c.configure(&actions, true, Some(target)); // stale armed view
    c.receive(epoch, cc(127), &d); // retired callback
    c.receive(next, cc(127), &d);
    assert!(rx.try_recv().is_err());
    c.configure(&actions, false, Some(target));
    c.configure(&actions, true, Some(target));
    c.receive(next, cc(0), &d);
    d.state.lock().unwrap().generation = Some(8);
    c.receive(next, cc(127), &d);
    assert!(c.take_invalidation());
    assert!(rx.try_recv().is_err());
    let fresh = Target {
        generation: Some(8),
        ..target
    };
    c.configure(&actions, false, Some(fresh));
    c.configure(&actions, true, Some(fresh));
    c.receive(next, cc(127), &d);
    assert!(rx.try_recv().is_err());
    c.receive(next, cc(0), &d);
    c.receive(next, cc(127), &d);
    complete(&rx);
}
#[test]
fn callback_busy_refuses_instead_of_retaining_a_later_action() {
    let (mut c, d, rx, _, epoch, _) = fixture();
    d.busy.store(true, std::sync::atomic::Ordering::Release);
    c.receive(epoch, cc(0), &d);
    c.receive(epoch, cc(127), &d);
    assert!(rx.try_recv().is_err());
    assert_eq!(
        d.last.lock().unwrap().as_ref().unwrap().outcome,
        Outcome::Refused
    );
    // Independent status/completion updates may advance the shared report.
    *d.last.lock().unwrap() = None;
    assert!(c.take_notice().unwrap().contains("still pending"));
    assert!(c.take_notice().is_none());
    d.busy.store(false, std::sync::atomic::Ordering::Release);
    c.receive(epoch, cc(127), &d);
    assert!(rx.try_recv().is_err());
    c.receive(epoch, cc(0), &d);
    c.receive(epoch, cc(127), &d);
    complete(&rx);
}

#[test]
fn editing_a_mapping_cannot_keep_the_old_armed_authority() {
    let (mut c, d, rx, mut actions, epoch, target) = fixture();
    c.receive(epoch, cc(0), &d);
    let next = next_mut(&mut actions);
    next.binding_mut().unwrap().number = 68;
    next.mapping.controller.as_mut().unwrap().number = 21;
    c.configure(&actions, true, Some(target));
    assert!(c.take_invalidation());
    let event = |value| MidiEvent::ControlChange {
        channel: 1,
        controller: 21,
        value,
    };
    c.receive(epoch, cc(127), &d);
    c.receive(epoch, event(0), &d);
    c.receive(epoch, event(127), &d);
    assert!(rx.try_recv().is_err());
    c.configure(&actions, false, Some(target));
    c.configure(&actions, true, Some(target));
    c.receive(epoch, event(127), &d);
    assert!(rx.try_recv().is_err());
    c.receive(epoch, event(0), &d);
    c.receive(epoch, event(127), &d);
    let ClockCmd::Pedal(mut request) = rx.try_recv().unwrap() else {
        panic!("not pedal")
    };
    assert_eq!(request.messages[0], [176, 68, 127]);
    request.finish(Outcome::Accepted, "admission fixture; no native send");
}

#[test]
fn momentary_controller_releases_on_control_up_even_after_an_edit() {
    let (mut c, d, rx, mut actions, epoch, target) = fixture();
    let next = next_mut(&mut actions);
    next.press = Press::Momentary;
    next.binding_mut().unwrap().release = Some(0);
    c.configure(&actions, false, Some(target));
    c.configure(&actions, true, Some(target));
    c.receive(epoch, cc(0), &d);
    c.receive(epoch, cc(127), &d);
    let ClockCmd::Pedal(mut press) = rx.try_recv().unwrap() else {
        panic!("not pedal")
    };
    assert_eq!(press.messages, [vec![176, 67, 127]]);
    press.report.accepted_messages = 1;
    press.finish(Outcome::Accepted, "fixture");
    // Any edit disarms, but the held control's release still follows it.
    c.configure(&actions, false, Some(target));
    c.receive(epoch, cc(0), &d);
    let ClockCmd::Pedal(release) = rx.try_recv().unwrap() else {
        panic!("not pedal")
    };
    assert_eq!(release.messages, [vec![176, 67, 0]]);
    drop(release);
    c.receive(epoch, cc(0), &d);
    assert!(rx.try_recv().is_err());
}
#[test]
fn learn_history_drains_once_and_overflow_disarms() {
    let (mut controller, dispatcher, _rx, actions, epoch, target) = fixture();
    assert!(
        controller.drain().invalidated,
        "opening the source is a lifetime change"
    );
    controller.receive(epoch, cc(0), &dispatcher);
    controller.receive(epoch, MidiEvent::Clock, &dispatcher);
    let batch = controller.drain();
    assert_eq!(batch.events.len(), 1, "clock is not a controller event");
    assert!(!batch.invalidated);
    assert!(controller.drain().events.is_empty());
    // A stale source's events never enter history.
    controller.receive(epoch + 1, cc(0), &dispatcher);
    assert!(controller.drain().events.is_empty());
    for _ in 0..=HISTORY {
        controller.receive(epoch, cc(0), &dispatcher);
    }
    let batch = controller.drain();
    assert!(batch.invalidated && batch.events.is_empty());
    assert!(batch.notice.unwrap().contains("overflow"));
    assert!(!controller.armed());
    // Losing the input reports the old disconnect notice.
    controller.configure(&actions, false, Some(target));
    controller.lost(&dispatcher);
    let batch = controller.drain();
    assert!(batch.invalidated);
    assert!(batch.notice.unwrap().contains("disconnected"));
    assert!(!controller.active());
}
/// Make `effect-next` momentary, rearm, and show the control released once
/// (a press counts only after a release was seen).
fn momentary(
    c: &mut Controller,
    d: &Dispatcher,
    epoch: u64,
    actions: &mut [ActionDef],
    target: Target,
) {
    let next = next_mut(actions);
    next.press = Press::Momentary;
    next.binding_mut().unwrap().release = Some(0);
    c.configure(actions, false, Some(target));
    c.configure(actions, true, Some(target));
    c.receive(epoch, cc(0), d);
}
fn pedal(rx: &Receiver<ClockCmd>) -> crate::Request {
    let ClockCmd::Pedal(request) = rx.try_recv().expect("one admission") else {
        panic!("not pedal")
    };
    request
}
#[test]
fn fast_controller_press_and_release_both_reach_the_writer() {
    let (mut c, d, rx, mut actions, epoch, target) = fixture();
    momentary(&mut c, &d, epoch, &mut actions, target);
    // CC 127 then CC 0 before the worker drains the press.
    c.receive(epoch, cc(127), &d);
    c.receive(epoch, cc(0), &d);
    let mut press = pedal(&rx);
    assert_eq!(press.messages, [vec![176, 67, 127]]);
    assert!(rx.try_recv().is_err());
    press.report.accepted_messages = 1;
    press.finish(Outcome::Accepted, "fixture");
    assert_eq!(pedal(&rx).messages, [vec![176, 67, 0]]);
    assert!(rx.try_recv().is_err());
}
#[test]
fn input_loss_releases_the_hold_that_input_started() {
    let (mut c, d, rx, mut actions, epoch, target) = fixture();
    momentary(&mut c, &d, epoch, &mut actions, target);
    c.receive(epoch, cc(127), &d);
    let mut press = pedal(&rx);
    press.report.accepted_messages = 1;
    press.finish(Outcome::Accepted, "fixture");
    // The controller is unplugged mid-hold.
    c.lost(&d);
    assert_eq!(pedal(&rx).messages, [vec![176, 67, 0]]);
    assert!(c.holding.is_none());
    assert!(!d.held_by(next_mut(&mut actions)));
    // Another momentary press is no longer refused as held.
    let other = next_mut(&mut actions).clone();
    assert_eq!(d.press(&other, None).0.outcome, Outcome::Queued);
}
#[test]
fn replacing_the_input_mid_press_releases_once_the_press_completes() {
    let (mut c, d, rx, mut actions, epoch, target) = fixture();
    momentary(&mut c, &d, epoch, &mut actions, target);
    c.receive(epoch, cc(127), &d);
    let mut press = pedal(&rx);
    let fresh = c.replace_source(true, &d);
    assert!(c.holding.is_none());
    assert!(rx.try_recv().is_err());
    press.report.accepted_messages = 1;
    press.finish(Outcome::Accepted, "fixture");
    assert_eq!(pedal(&rx).messages, [vec![176, 67, 0]]);
    // The new input's release of the old control sends nothing more.
    c.receive(fresh, cc(0), &d);
    assert!(rx.try_recv().is_err());
}
