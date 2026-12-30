use super::*;

fn fixture() -> UiState {
    let mut ui = UiState::new();
    let value: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../support/scene-editing/progression-set.json"
    ))
    .unwrap();
    ui.set = serde_json::from_value(value["set"].clone()).unwrap();
    ui.music_editor.legacy = true;
    ui.activate_workspace_panel(WorkspacePanel::Arrangement);
    ui.sync_arrangement_scene();
    ui
}

fn offer(ui: &mut UiState) -> Offer {
    ui.offer_timing(
        "digest:tool".into(),
        vec!["card-2".into(), "rest-breath".into()],
        16..48,
    )
    .unwrap()
}

fn reply(offer: Offer) -> Proposal {
    let mut after = offer.operations;
    after.swap(0, 1);
    Proposal {
        author: offer.author,
        owner: offer.owner,
        request_id: offer.request_id,
        schema: offer.schema,
        expected: offer.expected,
        target: offer.target,
        operations: after
            .into_iter()
            .enumerate()
            .map(|(i, interval)| PlacementEdit {
                slot: i as u32,
                interval,
            })
            .collect(),
    }
}

fn starts(ui: &UiState) -> (u32, u32) {
    let d = &ui.arrangement_editor.drafts[&ui.working_sets.active_id];
    (
        d.occurrence_span("card-2").unwrap().start,
        d.occurrence_span("rest-breath").unwrap().start,
    )
}

#[test]
fn timing_window_is_relative_and_multiple_changes_are_one_undoable_draft_edit() {
    let mut ui = fixture();
    let owner = ui.working_sets.active_id;
    let base = ui.set.progression_arrangement.clone();
    let input = offer(&mut ui);
    assert_eq!(
        input.operations,
        [
            Interval { start: 0, end: 8 },
            Interval { start: 8, end: 16 }
        ]
    );
    assert_eq!(input.target.ticks(), 32);
    let proposal = reply(input);
    assert_eq!(ui.check(&proposal), Err(Rejection::Stale));
    ui.review_timing(proposal.clone()).unwrap();
    assert!(ui.check(&proposal).is_ok());
    assert!(ui.review_timing(proposal.clone()).is_err());
    assert_eq!(starts(&ui), (16, 24));
    assert!(!ui.arrangement_editor.can_undo(owner));
    assert!(matches!(
        ui.apply_reviewed_timing(),
        Outcome::Applied(Applied { changed: 2, .. })
    ));
    assert_eq!(starts(&ui), (24, 16));
    assert_eq!(ui.set.progression_arrangement, base);
    assert_eq!(ui.submit(&proposal), Outcome::Stale);
    ui.undo_arrangement_edit();
    assert_eq!(starts(&ui), (16, 24));
    assert!(!ui.arrangement_editor.can_undo(owner));
    ui.redo_arrangement_edit();
    assert_eq!(starts(&ui), (24, 16));
    ui.save_arrangement();
    ui.reload_arrangement();
    assert_eq!(starts(&ui), (24, 16));
    assert!(!ui.arrangement_editor.dirty());
}

#[test]
fn timing_rejects_unknown_occurrences_and_incomplete_windows_before_disclosure() {
    let mut ui = fixture();
    for (keys, window) in [
        (vec!["role-1"], 0..64),
        (vec!["card-5"], 0..64),
        (vec!["card-2", "card-2"], 0..64),
        (vec!["card-2"], 17..24),
        (vec!["card-2"], 0..23),
        (vec!["card-2"], 0..65),
    ] {
        assert!(
            ui.offer_timing(
                "tool".into(),
                keys.into_iter().map(String::from).collect(),
                window
            )
            .is_err()
        );
    }
    let owner = ui.working_sets.active_id;
    ui.arrangement_editor
        .drafts
        .get_mut(&owner)
        .unwrap()
        .placed
        .remove(&CardId(2));
    assert!(
        ui.offer_timing("tool".into(), vec!["card-2".into()], 0..64)
            .is_err()
    );
}

#[test]
fn selected_bars_rebase_one_occurrence_and_limit_its_destination() {
    let mut ui = fixture();
    ui.arrangement_select(BackdropSceneEvent::Select("card-2".into()));
    ui.select_arrangement_bar(1);
    let grant = ui.offer_selected_timing("version".to_owned()).unwrap();
    assert_eq!(grant.operations, [Interval { start: 0, end: 8 }]);
    assert_eq!(grant.target.ticks(), 16);
    ui.select_arrangement_bar(3);
    assert!(ui.offer_selected_timing("version".to_owned()).is_err());
    assert!(!ui.arrangement_editor.timing.awaiting(&grant.target));
    ui.select_arrangement_bar(1);
    assert!(ui.offer_selected_timing("version".to_owned()).is_err());
}

#[test]
fn timing_refuses_duplicate_unknown_empty_escaped_and_substituted_edits_atomically() {
    let mut ui = fixture();
    let owner = ui.working_sets.active_id;
    let mutations: [fn(&mut Proposal); 8] = [
        |p| p.operations[1].slot = 0,
        |p| p.operations[1].slot = 2,
        |p| p.operations[1].interval.end = 0,
        |p| p.operations[1].interval.end = u64::MAX,
        |p| p.operations[1].interval.end = 33,
        |p| p.author.push_str("-other"),
        |p| p.request_id.push_str("-other"),
        |p| p.schema.push_str("-other"),
    ];
    for mutate in mutations {
        let mut proposal = reply(offer(&mut ui));
        mutate(&mut proposal);
        assert!(matches!(
            ui.review_timing(proposal.clone()),
            Err(Rejection::Refused(_))
        ));
        assert_eq!(ui.review_timing(proposal), Err(Rejection::Stale));
    }
    let mut forged = reply(offer(&mut ui));
    ui.review_timing(forged.clone()).unwrap();
    forged.operations.pop();
    assert!(matches!(ui.check(&forged), Err(Rejection::Refused(_))));
    assert!(matches!(ui.submit(&forged), Outcome::Refused(_)));
    let mut changed = reply(offer(&mut ui));
    ui.review_timing(changed.clone()).unwrap();
    changed.author.push_str("-different-version");
    assert!(matches!(ui.check(&changed), Err(Rejection::Refused(_))));
    assert!(matches!(ui.submit(&changed), Outcome::Refused(_)));
    assert_eq!(starts(&ui), (16, 24));
    assert!(!ui.arrangement_editor.can_undo(owner));
}

#[test]
fn timing_rechecks_owner_editor_activity_and_publication_not_just_the_words_in_a_field() {
    let changes: [fn(&mut UiState); 11] = [
        |ui| ui.arrangement_editor.timing.revoke(),
        |ui| ui.reload_arrangement(),
        |ui| ui.activate_workspace_panel(WorkspacePanel::Practice),
        |ui| {
            ui.activate_workspace_panel(WorkspacePanel::Practice);
            ui.activate_workspace_panel(WorkspacePanel::Arrangement);
        },
        |ui| ui.section = woodshed_core::storage::AppSection::Tools,
        |ui| {
            let original = ui.working_sets.active_id;
            ui.working_sets.active_id = WorkingSetId(99);
            ui.sync_arrangement_scene();
            ui.working_sets.active_id = original;
            ui.sync_arrangement_scene();
        },
        |ui| {
            ui.set
                .progression_arrangement
                .as_mut()
                .unwrap()
                .alignment
                .name
                .push('!')
        },
        |ui| ui.select_arrangement_bar(1),
        |ui| ui.arrangement_select(BackdropSceneEvent::Select("card-3".into())),
        |ui| ui.music_editor.legacy = false,
        |ui| {
            let owner = ui.working_sets.active_id;
            *ui.arrangement_editor.field_mut(owner, "extent").unwrap() = TextInput::new("68");
            ui.sync_arrangement_scene();
            ui.undo_arrangement_edit();
        },
    ];
    for change in changes {
        let mut ui = fixture();
        let proposal = reply(offer(&mut ui));
        ui.review_timing(proposal).unwrap();
        change(&mut ui);
        assert_eq!(ui.apply_reviewed_timing(), Outcome::Stale);
        assert_eq!(starts(&ui), (16, 24));
    }
}

#[test]
fn drag_preview_is_never_a_grant_or_a_confirmation() {
    let mut ui = fixture();
    let proposal = reply(offer(&mut ui));
    ui.review_timing(proposal).unwrap();
    let rect = ui
        .arrangement_editor
        .surfaces
        .borrow()
        .primary
        .as_ref()
        .unwrap()
        .occurrence_rect("card-2", 580, 300)
        .unwrap();
    ui.arrangement_pointer(cambium::PointerEvent::new(
        cambium::PointerPhase::Down,
        (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0),
        (580.0, 300.0),
    ));
    assert!(ui.arrangement_editor.preview_active());
    assert_eq!(ui.apply_reviewed_timing(), Outcome::Stale);
    assert!(
        ui.offer_timing("tool".into(), vec!["card-2".into()], 0..64)
            .is_err()
    );
    assert_eq!(starts(&ui), (16, 24));
}

#[test]
fn timing_cannot_author_a_derived_grouping_and_preserves_accepted_groups() {
    let mut ui = fixture();
    let owner = ui.working_sets.active_id;
    for i in 0..4 {
        ui.select_arrangement_bar(i);
    }
    ui.preview_arrangement_grouping();
    assert!(ui.arrangement_editor.group_preview_active(owner));
    assert!(
        ui.offer_timing("tool".into(), vec!["card-2".into()], 0..64)
            .is_err()
    );
    ui.apply_arrangement_grouping();
    let grouped = ui.arrangement_editor.grouping_text(owner).unwrap();
    assert_eq!(grouped, "2 + 2");
    let pending = reply(offer(&mut ui));
    ui.review_timing(pending).unwrap();
    assert!(matches!(ui.apply_reviewed_timing(), Outcome::Applied(_)));
    assert_eq!(ui.arrangement_editor.grouping_text(owner).unwrap(), grouped);
    ui.undo_arrangement_edit();
    assert_eq!(ui.arrangement_editor.grouping_text(owner).unwrap(), grouped);
}

#[test]
fn timing_replaced_calls_and_expired_slots_are_not_reusable() {
    let mut ui = fixture();
    let stale = reply(offer(&mut ui));
    let live = reply(offer(&mut ui));
    assert_ne!(stale.target, live.target);
    assert_eq!(ui.review_timing(stale.clone()), Err(Rejection::Stale));
    assert_eq!(ui.submit(&stale), Outcome::Stale);
    ui.review_timing(live).unwrap();
    ui.arrangement_editor.timing.revoke();
    assert_eq!(ui.apply_reviewed_timing(), Outcome::Stale);
    assert_eq!(starts(&ui), (16, 24));
}
