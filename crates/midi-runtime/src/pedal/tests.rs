use super::*;
use ringdown_model::Binding;

fn binding() -> Binding {
    Binding {
        enabled: true,
        release: Some(0),
        ..Default::default()
    }
}
fn next(binding: Binding) -> ActionDef {
    action("effect-next", binding)
}
fn previous(binding: Binding) -> ActionDef {
    action("effect-previous", binding)
}
fn momentary() -> ActionDef {
    let mut def = action(
        "effect-on-off",
        Binding {
            number: 70,
            ..binding()
        },
    );
    def.press = Press::Momentary;
    def
}
fn pedal(rx: &std::sync::mpsc::Receiver<ClockCmd>) -> Request {
    match rx.try_recv() {
        Ok(ClockCmd::Pedal(request)) => request,
        _ => panic!("expected one pedal admission"),
    }
}

#[test]
fn pedal_admission_refuses_disabled_unready_stale_selection_and_generation() {
    let (d, rx) = fixture();
    assert_eq!(
        d.submit(&next(Binding::default())).0.outcome,
        Outcome::Refused
    );
    for expected in [(0, Some(7)), (1, Some(8)), (1, None)] {
        assert_eq!(
            d.submit_expected(&next(binding()), Some(expected))
                .0
                .outcome,
            Outcome::Refused
        );
    }
    d.state.lock().unwrap().ready = false;
    assert_eq!(d.submit(&next(binding())).0.outcome, Outcome::Refused);
    d.state.lock().unwrap().ready = true;
    d.selection.store(2, Ordering::Release);
    assert_eq!(d.submit(&next(binding())).0.outcome, Outcome::Refused);
    assert!(rx.try_recv().is_err());
}
#[test]
fn pedal_one_slot_and_dropped_request_give_terminal_result_and_allow_fresh_action() {
    let (d, rx) = fixture();
    let (queued, reply) = d.submit(&next(binding()));
    assert_eq!(queued.outcome, Outcome::Queued);
    assert_eq!(queued.action.as_str(), "effect-next");
    assert_eq!(d.submit(&previous(binding())).0.outcome, Outcome::Refused);
    drop(rx.recv().unwrap());
    assert_eq!(reply.unwrap().recv().unwrap().outcome, Outcome::Refused);
    assert!(!d.busy.load(Ordering::Acquire));
    assert_eq!(d.submit(&previous(binding())).0.outcome, Outcome::Queued);
}
#[test]
fn pedal_closed_worker_refuses_instead_of_leaving_queued() {
    let (d, rx) = fixture();
    drop(rx);
    let (_, reply) = d.submit(&next(binding()));
    assert_eq!(reply.unwrap().recv().unwrap().outcome, Outcome::Refused);
    assert!(!d.busy.load(Ordering::Acquire));
}
#[test]
fn non_pedal_actions_are_refused_by_the_pedal_gate() {
    let (d, rx) = fixture();
    let slot = ringdown_model::Profile::app_link_actions().remove(0);
    let report = d.submit(&slot).0;
    assert_eq!(report.outcome, Outcome::Refused);
    assert!(report.detail.contains("Not a pedal action"));
    assert!(rx.try_recv().is_err());
}
#[test]
fn momentary_press_then_release_sends_exactly_two_admissions() {
    let (d, rx) = fixture();
    let def = momentary();
    let (pressed, reply) = d.press(&def, None);
    assert_eq!(pressed.outcome, Outcome::Queued);
    let mut press = pedal(&rx);
    assert_eq!(press.messages, [vec![0xb0, 70, 127]]);
    // Key up before the press completes would find the slot busy.
    press.report.accepted_messages = 1;
    press.finish(Outcome::Accepted, "fixture: OS accepted the press");
    assert_eq!(reply.unwrap().recv().unwrap().outcome, Outcome::Accepted);
    assert!(
        rx.try_recv().is_err(),
        "a momentary press schedules no release"
    );
    let (released, _) = d.release(&def, None).expect("held press");
    assert_eq!(released.outcome, Outcome::Queued);
    assert_ne!(released.id, pressed.id);
    let mut release = pedal(&rx);
    assert_eq!(release.messages, [vec![0xb0, 70, 0]]);
    release.finish(Outcome::Accepted, "fixture");
    assert!(rx.try_recv().is_err());
    // Nothing is held any more: a second key up sends nothing.
    assert!(d.release(&def, None).is_none());
    assert!(rx.try_recv().is_err());
    // A tap action has no release admission at all.
    assert!(d.release(&next(binding()), None).is_none());
}
#[test]
fn release_for_a_refused_press_is_dropped() {
    let (d, rx) = fixture();
    let def = momentary();
    d.state.lock().unwrap().ready = false;
    assert_eq!(d.press(&def, None).0.outcome, Outcome::Refused);
    d.state.lock().unwrap().ready = true;
    assert!(d.release(&def, None).is_none());
    assert!(rx.try_recv().is_err());
    // Admitted, then refused by the worker before any byte was sent.
    assert_eq!(d.press(&def, None).0.outcome, Outcome::Queued);
    drop(pedal(&rx));
    assert!(d.release(&def, None).is_none());
    assert!(rx.try_recv().is_err());
}
#[test]
fn held_momentary_ends_on_output_loss_and_is_never_re_pressed() {
    let (d, rx) = fixture();
    let def = momentary();
    d.press(&def, None);
    let mut press = pedal(&rx);
    press.report.accepted_messages = 1;
    press.finish(Outcome::Accepted, "fixture");
    // The subscriber disappears and a new one arrives.
    {
        let mut state = d.state.lock().unwrap();
        state.ready = false;
        state.generation = Some(8);
    }
    assert!(d.drop_stale_hold());
    let ended = d.last.lock().unwrap().clone().unwrap();
    assert_eq!(ended.outcome, Outcome::Refused);
    assert!(ended.detail.contains("press not repeated"));
    d.state.lock().unwrap().ready = true;
    // Key up after reconnect: no release to the replacement, no new press.
    assert!(d.release(&def, None).is_none());
    assert!(!d.drop_stale_hold());
    assert!(rx.try_recv().is_err());
    // A fresh explicit press is a new admission for the new receiver.
    let (fresh, _) = d.press(&def, None);
    assert_eq!(fresh.outcome, Outcome::Queued);
    assert_eq!(pedal(&rx).generation, Some(8));
}
#[test]
fn second_momentary_while_one_is_held_is_refused() {
    let (d, rx) = fixture();
    let first = momentary();
    d.press(&first, None);
    pedal(&rx).finish(Outcome::Accepted, "fixture");
    let mut other = next(binding());
    other.press = Press::Momentary;
    assert!(
        d.press(&other, None)
            .0
            .detail
            .contains("momentary action is held")
    );
    assert!(rx.try_recv().is_err());
}
#[test]
fn release_during_its_own_press_is_sent_once_the_press_completes() {
    let (d, rx) = fixture();
    let def = momentary();
    d.press(&def, None);
    let mut press = pedal(&rx);
    // Key up while the press still occupies the one slot.
    let (waiting, reply) = d.release(&def, None).expect("held press");
    assert_eq!(waiting.outcome, Outcome::Queued);
    assert!(reply.is_none());
    assert!(rx.try_recv().is_err(), "nothing sent before the press ends");
    assert!(d.held_by(&def), "a busy refusal keeps the hold");
    assert!(d.release(&def, None).is_none(), "one release per press");
    press.report.accepted_messages = 1;
    press.finish(Outcome::Accepted, "fixture: OS accepted the press");
    let mut release = pedal(&rx);
    assert_eq!(release.messages, [vec![0xb0, 70, 0]]);
    assert_eq!(release.report.id, waiting.id);
    release.finish(Outcome::Accepted, "fixture");
    assert!(rx.try_recv().is_err(), "exactly one release");
    assert!(!d.held_by(&def));
}
#[test]
fn release_behind_another_tap_waits_for_the_slot() {
    let (d, rx) = fixture();
    let def = momentary();
    d.press(&def, None);
    pedal(&rx).finish(Outcome::Accepted, "fixture");
    // A pad tap takes the slot; the key up arrives meanwhile.
    assert_eq!(d.submit(&next(binding())).0.outcome, Outcome::Queued);
    let mut tap = pedal(&rx);
    assert_eq!(d.release(&def, None).unwrap().0.outcome, Outcome::Queued);
    assert!(rx.try_recv().is_err());
    tap.finish(Outcome::Accepted, "fixture");
    assert_eq!(pedal(&rx).messages, [vec![0xb0, 70, 0]]);
    assert!(rx.try_recv().is_err());
}
#[test]
fn waiting_release_is_dropped_with_a_refused_press_or_a_changed_output() {
    let (d, rx) = fixture();
    let def = momentary();
    d.press(&def, None);
    let press = pedal(&rx);
    d.release(&def, None).unwrap();
    // The worker refuses the press before any byte: nothing to release.
    drop(press);
    assert!(rx.try_recv().is_err());
    assert!(!d.held_by(&def));
    // A press that went out, then the receiver changes before the slot frees.
    d.press(&def, None);
    let mut press = pedal(&rx);
    d.release(&def, None).unwrap();
    d.state.lock().unwrap().generation = Some(8);
    press.report.accepted_messages = 1;
    press.finish(Outcome::Accepted, "fixture");
    assert!(rx.try_recv().is_err(), "never released to a replacement");
    let ended = d.last.lock().unwrap().clone().unwrap();
    assert!(ended.detail.contains("press not repeated"));
}
