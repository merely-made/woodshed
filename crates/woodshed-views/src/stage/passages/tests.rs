use super::*;
fn pair() -> (UiState, Pair) {
    let mut ui = UiState::new();
    ui.enable_practice_clock();
    ui.stage_current(None);
    ui.stage_current(None);
    for c in &mut ui.set.cards {
        c.timing.hold = Hold::Bars(1)
    }
    let p = Pair {
        from: ui.set.cards[0].id,
        to: ui.set.cards[1].id,
    };
    ui.open_change(p);
    let draft = ui.desk.draft.as_mut().unwrap();
    draft.version.span = Span::Insert {
        length: 2,
        bpm: 120,
        beats_per_bar: 4,
    };
    draft.enter(Note::Open);
    (ui, p)
}
#[test]
fn draft_run_is_isolated_from_cursor_and_selection() {
    let (mut ui, p) = pair();
    ui.commit_change(true, true).unwrap();
    let before = serde_json::to_string(&ui.set).unwrap();
    let selected = ui.set.transition(p).unwrap().selected;
    let d = ui.desk.draft.as_mut().unwrap();
    d.compare = vec![None, selected];
    d.rest = 2;
    ui.run_change(true, false).unwrap();
    assert!(ui.pair_running());
    assert_eq!(ui.live_practice_program_for_host().unwrap().cards.len(), 4);
    ui.track_landing(0, 0.);
    ui.track_landing(1, 0.);
    ui.track_landing(1, 1.);
    assert_eq!(ui.practice_history.passages.len(), 2);
    let wire = serde_json::to_string(&ui.practice_history).unwrap();
    assert_eq!(
        serde_json::from_str::<PracticeHistory>(&wire)
            .unwrap()
            .passages,
        ui.practice_history.passages
    );
    ui.stop_rehearsal();
    assert_eq!(serde_json::to_string(&ui.set).unwrap(), before);
}
#[test]
fn changed_endpoint_and_foreign_owner_refuse_commit() {
    let (mut ui, _) = pair();
    ui.set.cards[1].label.push('x');
    assert!(ui.commit_change(true, true).is_err());
    ui.set.cards[1].label.pop();
    ui.working_sets.active_id = WorkingSetId::fresh();
    assert!(ui.commit_change(true, true).is_err());
    assert!(ui.set.transitions.is_empty());
}
