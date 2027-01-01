use super::*;
use authoring_host::Outcome;
use cambium::{BackdropSceneEvent, TextInput};
use std::time::{Duration, Instant};

pub(super) fn fixture() -> UiState {
    let mut ui = UiState::new();
    crate::arrangement::seed_bar_example(&mut ui);
    ui.music_editor.legacy = true;
    let owner = ui.working_sets.active_id;
    *ui.arrangement_editor
        .field_mut(owner, "card-1-length")
        .unwrap() = TextInput::new("12");
    ui.sync_arrangement_scene();
    ui.save_arrangement();
    ui.reload_arrangement();
    ui.arrangement_select(BackdropSceneEvent::Select("card-2".into()));
    ui
}

pub(super) fn second_start(ui: &UiState) -> &str {
    ui.arrangement_editor
        .field(ui.working_sets.active_id, "card-2-start")
        .unwrap()
        .text()
}

#[test]
fn owner_refuses_another_artifact_before_running() {
    let mut ui = fixture();
    let offer = ui.offer_selected_timing(identity(b"original")).unwrap();
    assert!(propose(b"other", offer).unwrap_err().contains("changed"));
    assert_eq!(second_start(&ui), "16");
}

#[test]
fn player_can_cancel_or_apply_a_single_review_from_the_alignment_controls() {
    use taproot::Selector;
    let memory = Box::new(muniment::MemoryBackend::default()) as crate::storage::HostBackend;
    let store = woodshed_core::storage::SessionStore::new(memory);
    let (_, mut h) = crate::tests::save_close_harness(store);
    h.update(crate::arrangement::seed_bar_example);
    h.after_dispatch();
    h.layout_at(1180.0, 1100.0);
    assert!(h.click_on(&Selector::class("music-legacy")));
    assert!(h.click_on(&Selector::class("arrangement-inspect").containing("Inspect Card 2")));
    for button in ["arrangement-tool-cancel", "arrangement-tool-apply"] {
        h.with_dom(|dom| {
            assert_eq!(
                taproot::matching_classes(dom, &Selector::class("arrangement-tool-open")).len(),
                1
            );
        });
        h.update(|ui| {
            let offer = ui.offer_selected_timing(identity(b"timing-tool")).unwrap();
            ui.review_timing(Proposal {
                request_id: offer.request_id,
                author: offer.author,
                owner: offer.owner,
                target: offer.target,
                expected: offer.expected,
                schema: offer.schema,
                operations: vec![PlacementEdit {
                    slot: 0,
                    interval: Interval { start: 17, end: 23 },
                }],
            })
            .unwrap();
        });
        h.prepare_frame();
        h.relayout();
        assert_eq!(second_start(h.state()), "16");
        assert!(h.click_on(&Selector::class(button)));
    }
    assert_eq!(second_start(h.state()), "17");
    assert!(h.click_on(&Selector::class("arrangement-undo")));
    assert_eq!(second_start(h.state()), "16");
    assert!(!h.state().arrangement_editor.dirty());
}

#[test]
#[ignore = "set WOODSHED_ARRANGEMENT_GUEST to the Graphshell authoring-shift component"]
fn compiled_arrangement_tool_review_is_revocable_and_one_draft_change() {
    let path = PathBuf::from(std::env::var_os("WOODSHED_ARRANGEMENT_GUEST").unwrap());
    let mut ui = fixture();
    let mut host = ToolHost::default();
    let wait = |host: &mut ToolHost, ui: &mut UiState| {
        let start = Instant::now();
        while host.job.is_some() {
            host.poll(ui);
            assert!(start.elapsed() < Duration::from_secs(120));
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    host.start(&mut ui, &path).unwrap();
    ui.arrangement_editor.timing.revoke();
    wait(&mut host, &mut ui);
    assert!(!ui.arrangement_editor.timing.reviewing());
    assert_eq!(ui.apply_reviewed_timing(), Outcome::Stale);
    // Its absolute start is 16, but this same component must see zero
    // when we only disclose the second bar. Nothing can move earlier.
    ui.select_arrangement_bar(1);
    host.start(&mut ui, &path).unwrap();
    wait(&mut host, &mut ui);
    assert_eq!(
        ui.arrangement_editor.notice.as_deref(),
        Some("Tool proposed no timing changes.")
    );
    assert_eq!(ui.apply_reviewed_timing(), Outcome::Stale);
    assert_eq!(second_start(&ui), "16");
    ui.select_arrangement_bar(1);
    // A reply from a superseded selection cannot leave Apply armed.
    host.start(&mut ui, &path).unwrap();
    ui.arrangement_select(BackdropSceneEvent::Select("card-3".into()));
    wait(&mut host, &mut ui);
    assert!(!ui.arrangement_editor.timing.reviewing());
    assert_eq!(ui.apply_reviewed_timing(), Outcome::Stale);
    assert_eq!(second_start(&ui), "16");
    ui.arrangement_select(BackdropSceneEvent::Select("card-2".into()));
    host.start(&mut ui, &path).unwrap();
    wait(&mut host, &mut ui);
    assert!(
        ui.arrangement_editor.timing.reviewing(),
        "{:?}",
        ui.arrangement_editor.notice
    );
    assert_eq!(second_start(&ui), "16");
    assert!(!ui.arrangement_editor.dirty());
    let base = ui.set.progression_arrangement.clone();
    assert!(matches!(ui.apply_reviewed_timing(), Outcome::Applied(_)));
    assert_eq!(second_start(&ui), "15");
    assert_eq!(ui.set.progression_arrangement, base);
    assert!(ui.arrangement_editor.dirty());
    ui.undo_arrangement_edit();
    assert_eq!(second_start(&ui), "16");
    ui.redo_arrangement_edit();
    assert_eq!(second_start(&ui), "15");
    ui.save_arrangement();
    ui.reload_arrangement();
    assert_eq!(second_start(&ui), "15");
    assert!(!ui.arrangement_editor.dirty());
    // Exercise the actual Set payload independently of the editor cache.
    let bytes = serde_json::to_vec(&ui.set).unwrap();
    let mut reopened = UiState::new();
    reopened.set = serde_json::from_slice(&bytes).unwrap();
    reopened.music_editor.legacy = true;
    reopened.activate_workspace_panel(woodshed_views::workspace::WorkspacePanel::Arrangement);
    reopened.sync_arrangement_scene();
    assert_eq!(second_start(&reopened), "15");
    assert!(!reopened.arrangement_editor.dirty());
}
