//! Keyboard policy every Woodshed host applies before dispatch: a held
//! Enter/Space does not retrigger a performance action, and Escape dismisses
//! the persona gate, cancels a musical gesture or closes a dropdown. Device
//! keys (the Guitar section's pedal bindings) stay with the desktop host.

use cambium_rootstock::{Key, KeyPress, NamedKey, Runner};
use layout_dom_api::{LayoutDom as _, LocalName, Namespace};

use crate::stage::{UiChild, UiState};

/// `true` consumes the press.
pub fn policy<Logic>(runner: &mut Runner<UiState, Logic, UiChild>, press: &KeyPress) -> bool
where
    Logic: FnMut(&UiState) -> UiChild,
{
    // A held Enter/Space must not repeatedly fire a performance action.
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
    // While the persona gate is up, Escape is how you practise without a
    // persona, and it has to work on the first press. The gate's picker does
    // ask for the caret now, and would report its own Escape, but the policy
    // answers first and consumes it: declining is not a thing to make
    // conditional on a focus request having landed.
    if runner.state().persona.is_some() {
        runner.update(|ui| {
            if let Some(pick) = ui.persona.as_mut() {
                pick.record(crate::persona::dismissed());
            }
        });
        return true;
    }
    // A captured musical gesture must cancel even when focus has moved.
    if runner.state().music_drag_active() || runner.state().music_preview_active() {
        runner.update(|ui| {
            ui.cancel_music_drag();
            if ui.music_preview_active() {
                ui.cancel_music_pattern();
            }
        });
        return true;
    }
    // Otherwise it closes any open dropdown.
    runner.update(|ui| {
        ui.tuning_dd.open = false;
        ui.root_dd.open = false;
    });
    true
}
