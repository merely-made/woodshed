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

#[test]
fn tab_focus_is_not_an_authored_rest_or_an_instruction_to_retarget() {
    let (mut ui, pair) = pair();
    assert!(ui.desk.page == Page::Inspect);
    ui.desk.page = Page::Write;
    let d = ui.desk.draft.as_mut().unwrap();
    let old = d.updated();
    d.select_part(Part::String(1));
    assert_eq!(d.updated(), old);
    d.select_part(Part::String(2));
    d.step = 0;
    d.enter(Note::Fret(3));
    let v = d.updated();
    assert_eq!(v.lines.len(), 2);
    assert_eq!(v.lines[0], old.lines[0]);
    assert_eq!(v.lines[1].part, Part::String(2));
    assert_eq!(v.lines[1].events[0].note, Note::Fret(3));
    assert!(ui.set.transition(pair).is_none());
}

#[test]
fn practice_without_a_passage_uses_direct_and_does_not_fill_the_grid() {
    let (mut ui, p) = pair();
    ui.open_change(p);
    ui.desk.page = Page::Practise;
    ui.run_change(true, false).unwrap();
    assert!(ui.desk.marks.iter().all(|m| m.version.is_none()));
    assert!(ui.set.transitions.is_empty());
}

#[test]
fn committing_from_write_keeps_the_workbench_on_write() {
    let (mut ui, p) = pair();
    ui.desk.page = Page::Write;
    ui.commit_change(true, true).unwrap();
    assert!(ui.desk.page == Page::Write);
    ui.open_change(p);
    assert!(ui.desk.page == Page::Inspect);
    assert_eq!(
        ui.desk.draft.as_ref().unwrap().version.lines[0]
            .events
            .len(),
        1
    );
}

#[test]
fn passage_name_is_an_editable_text_field() {
    use cambium_genet_winit_host::Harness;
    use taproot::Selector;

    let (mut ui, _) = pair();
    ui.desk.page = Page::Write;
    ui.desk.draft.as_mut().unwrap().name = TextInput::new("Walk down");
    let mut host = Harness::new("", ui, panel as fn(&UiState) -> UiChild);
    host.layout_at(1180.0, 4000.0);
    assert!(host.click_on(&Selector::role("textbox")));
    let slot = crate::text_fields::focused_text(host.runner()).expect("a text slot");
    assert_eq!((slot.get)(host.state()).text(), "Walk down");
}
