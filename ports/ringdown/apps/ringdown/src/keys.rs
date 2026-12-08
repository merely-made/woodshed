// SPDX-License-Identifier: MPL-2.0
//! Host key presses forwarded to the session, as Woodshed's Guitar section
//! does: the session decides arming, learning and dispatch; this file turns a
//! native key press into a shortcut and keeps text editing and app chords
//! with the app. The native host reports no key-up, so a fresh press taps
//! and OS autorepeat is consumed and never sent.
use cambium_genet_winit_host::{Key, KeyPress, NamedKey, Runner};
use layout_dom_api::{LayoutDom as _, LocalName, Namespace};
use ringdown_model::{Command, LearnKind, Shortcut};
use ringdown_session::KeyEdge;

use crate::app::AppState;
use crate::view::{Child, Logic};

fn shortcut(press: &KeyPress) -> Option<Shortcut> {
    if press.modifiers.ctrl || press.modifiers.meta {
        return None;
    }
    let key = match &press.key {
        Key::Character(text)
            if text.len() == 1 && text.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            text.to_ascii_lowercase()
        },
        Key::Named(key) => match key {
            NamedKey::ArrowLeft => "ArrowLeft",
            NamedKey::ArrowRight => "ArrowRight",
            NamedKey::ArrowUp => "ArrowUp",
            NamedKey::ArrowDown => "ArrowDown",
            NamedKey::PageUp => "PageUp",
            NamedKey::PageDown => "PageDown",
            NamedKey::Home => "Home",
            NamedKey::End => "End",
            _ => return None,
        }
        .into(),
        _ => return None,
    };
    Some(Shortcut {
        key,
        shift: press.modifiers.shift,
        alt: press.modifiers.alt,
    })
}

/// True while the caret is in a text field or an open menu.
fn editing(runner: &Runner<AppState, Logic, Child>) -> bool {
    let handle = runner.dom();
    let dom = handle.borrow();
    let mut node = runner.focus();
    while let Some(current) = node {
        let attr =
            |name: &str| dom.attribute(current, &Namespace::from(""), &LocalName::from(name));
        if matches!(
            attr("role"),
            Some("textbox" | "combobox" | "menu" | "menuitem")
        ) || attr("contenteditable").is_some_and(|v| v != "false")
            || dom
                .element_name(current)
                .is_some_and(|name| matches!(name.local.as_ref(), "input" | "textarea" | "select"))
        {
            return true;
        }
        node = dom.parent(current);
    }
    false
}

/// The host's key intercept. True when the session consumed the press.
pub fn keyboard(runner: &mut Runner<AppState, Logic, Child>, press: &KeyPress) -> bool {
    let session = runner.state().session.clone();
    let learning_key = session
        .learning()
        .is_some_and(|learning| learning.kind == LearnKind::Key);
    if editing(runner) {
        if learning_key {
            session.send(Command::CancelLearn);
            session.set_input_notice("Keyboard learning cancelled while editing text".into());
        }
        return false;
    }
    if learning_key {
        if matches!(press.key, Key::Named(NamedKey::Escape)) {
            session.send(Command::CancelLearn);
            session.set_input_notice("Learning cancelled".into());
            return true;
        }
        if press.modifiers.ctrl || press.modifiers.meta {
            return false;
        }
        if press.repeat {
            return true;
        }
        let Some(key) = shortcut(press) else {
            session.set_input_notice(
                "Choose a letter/digit, arrow, Page Up/Down, Home or End; Shift/Alt optional"
                    .into(),
            );
            return true;
        };
        return session.key(&key, KeyEdge::Tap);
    }
    // A held Enter/Space on a focused pad must not fire it repeatedly.
    if press.repeat && matches!(press.key, Key::Named(NamedKey::Enter | NamedKey::Space)) {
        return true;
    }
    let Some(key) = shortcut(press) else {
        return false;
    };
    session.key(
        &key,
        if press.repeat {
            KeyEdge::Repeat
        } else {
            KeyEdge::Tap
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_chords_do_not_become_pedal_shortcuts() {
        let mut press = KeyPress::character("n");
        assert_eq!(shortcut(&press).map(|s| s.key), Some("n".into()));
        press.modifiers.ctrl = true;
        assert!(shortcut(&press).is_none());
        press.modifiers.ctrl = false;
        press.modifiers.meta = true;
        assert!(shortcut(&press).is_none());
        assert!(shortcut(&KeyPress::named(NamedKey::Enter)).is_none());
    }
}
