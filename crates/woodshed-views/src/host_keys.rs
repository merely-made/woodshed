use cambium_rootstock::{Key, KeyPress, NamedKey, Runner};
use layout_dom_api::{LayoutDom as _, LocalName, Namespace};

use crate::stage::{UiChild, UiState};

pub fn policy<Logic>(runner: &mut Runner<UiState, Logic, UiChild>, press: &KeyPress) -> bool
where
    Logic: FnMut(&UiState) -> UiChild,
{
    if press.repeat && matches!(press.key, Key::Named(NamedKey::Enter | NamedKey::Space)) {
        if runner.focus().is_some_and(|node| {
            runner
                .dom()
                .borrow()
                .attribute(
                    node,
                    &Namespace::from(""),
                    &LocalName::from("data-midi-pedal-trigger"),
                )
                .is_some()
        }) {
            return true;
        }
    }
    if !matches!(press.key, Key::Named(NamedKey::Escape)) {
        return false;
    }
    if runner.state().persona.is_some() {
        runner.update(|ui| {
            if let Some(pick) = ui.persona.as_mut() {
                pick.record(crate::persona::dismissed());
            }
        });
        return true;
    }
    if runner.state().music_drag_active() || runner.state().music_preview_active() {
        runner.update(|ui| {
            ui.cancel_music_drag();
            if ui.music_preview_active() {
                ui.cancel_music_pattern();
            }
        });
        return true;
    }
    runner.update(|ui| {
        ui.tuning_dd.open = false;
        ui.root_dd.open = false;
    });
    true
}
