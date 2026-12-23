use super::*;
use crate::workspace::WorkspacePanel;
use woodshed_core::storage::AppSection;

#[test]
fn a_hidden_overview_is_left_alone_and_is_current_again_on_return() {
    let mut ui = UiState::new();
    ui.activate_workspace_panel(WorkspacePanel::Overview);
    let mut cache = LeafSync::default();
    let mut leaves = LeafRegistry::new();
    sync_overview(&mut cache, &ui, &mut leaves);
    let (painted, camera) = (cache.overview_sig, cache.painted_cameras[0]);
    assert_ne!(painted, LeafSync::default().overview_sig);

    ui.select_app_section(AppSection::Tools);
    ui.overview_viewport.pan.0 += 40.0;
    sync_overview(&mut cache, &ui, &mut leaves);
    assert_eq!(cache.overview_sig, painted);

    ui.activate_workspace_panel(WorkspacePanel::Overview);
    sync_overview(&mut cache, &ui, &mut leaves);
    assert_ne!(cache.overview_sig, painted);
    assert_ne!(cache.painted_cameras[0], camera);
}
