//! Host key presses forwarded to the Ringdown session (GUI plan R3). The
//! session decides arming, learning and dispatch; this file only turns a
//! native key press into a shortcut, keeps text editing and app chords with
//! the app, and runs the session's frame poll.
use crate::{shared::Shared, sync::Ctx};
use cambium_genet_winit_host::{Key, KeyPress, NamedKey, Runner};
use layout_dom_api::{LayoutDom as _, LocalName, Namespace};
use ringdown_model::{Command, LearnKind, Shortcut};
use ringdown_session::{KeyEdge, Session};
use woodshed_views::stage::{UiChild, UiState};

use crate::sync::Logic;

fn shortcut(press: &KeyPress) -> Option<Shortcut> {
    // Preserve native editing, window and application command chords.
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
fn editing(runner: &Runner<UiState, Logic, UiChild>) -> bool {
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
/// True when the session consumed the press.
pub(crate) fn keyboard(
    guitar: &Session,
    runner: &mut Runner<UiState, Logic, UiChild>,
    press: &KeyPress,
) -> bool {
    if runner.state().persona.is_some() || runner.state().practice_close_pending {
        guitar.suspend_inputs(true);
        return false;
    }
    let learning_key = guitar
        .learning()
        .is_some_and(|learning| learning.kind == LearnKind::Key);
    if editing(runner) {
        if learning_key {
            guitar.send(Command::CancelLearn);
            guitar.set_input_notice("Keyboard learning cancelled while editing text".into());
        }
        return false;
    }
    if learning_key {
        if matches!(press.key, Key::Named(NamedKey::Escape)) {
            guitar.send(Command::CancelLearn);
            guitar.set_input_notice("Learning cancelled".into());
            return true;
        }
        if press.modifiers.ctrl || press.modifiers.meta {
            return false;
        }
        if press.repeat {
            return true;
        }
        let Some(key) = shortcut(press) else {
            guitar.set_input_notice(
                "Choose a letter/digit, arrow, Page Up/Down, Home or End; Shift/Alt optional"
                    .into(),
            );
            return true;
        };
        return guitar.key(&key, KeyEdge::Tap);
    }
    let Some(key) = shortcut(press) else {
        return false;
    };
    // The native host reports no key-up: a fresh press taps, OS autorepeat is
    // consumed and never sent, and releasing the key permits the next press.
    guitar.key(
        &key,
        if press.repeat {
            KeyEdge::Repeat
        } else {
            KeyEdge::Tap
        },
    )
}

/// Once per frame: the session observes the receiver, drains controller
/// history for learning and projects its outcomes. Live controller actions
/// were already admitted on the input callback; nothing is replayed here.
pub(crate) fn poll(shared: &mut Shared, ctx: &mut Ctx<'_>) -> bool {
    crate::guitar::poll(shared, ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cambium_genet_winit_host::{Harness, HostHooks, HostOptions, Init, WindowFrame};
    use midi_runtime::testing::Bench;
    use ringdown_model::{ActionId, Binding};

    fn id(text: &str) -> ActionId {
        ActionId::new(text).unwrap()
    }
    fn key(text: &str) -> Shortcut {
        Shortcut {
            key: text.into(),
            shift: false,
            alt: false,
        }
    }
    /// A session on a recording bench: `effect-next` sends CC 67 on `n`.
    fn bench_session() -> (Session, Bench) {
        let bench = Bench::new();
        let session = Session::open(bench.handle.clone(), crate::guitar::settings_path(None));
        session.send(Command::SetBinding {
            action: id("effect-next"),
            binding: Binding {
                enabled: true,
                number: 67,
                release: Some(0),
                ..Default::default()
            },
        });
        session.send(Command::SetKeyboard {
            action: id("effect-next"),
            key: Some(key("n")),
        });
        (session, bench)
    }
    fn host(session: &Session) -> Harness<UiState, Logic, UiChild> {
        let ui = UiState::new();
        let session = session.clone();
        let mut host = Harness::with_command_init(
            move |commands| {
                let commands = commands.clone();
                Init {
                    sheet: crate::appearance::stylesheet(&ui),
                    state: ui,
                    logic: Box::new(move |ui: &UiState| {
                        crate::desktop_root(ui, &commands, WindowFrame::Host)
                    }) as Logic,
                    fonts: vec![],
                    images: vec![],
                }
            },
            HostHooks {
                key_intercept: Box::new(move |runner, press| {
                    crate::escape_policy(Some(&session), runner, press)
                }),
                ..cambium_genet_winit_host::inert_hooks()
            },
            HostOptions::default(),
        );
        host.layout_at(1180.0, 1400.0);
        host
    }
    fn keyboard_of(session: &Session, action: &str) -> Option<Shortcut> {
        let snapshot = session.snapshot();
        let action = snapshot.actions.iter().find(|a| a.id == id(action))?;
        action.mapping.keyboard.clone()
    }

    #[test]
    fn held_shortcut_sends_once_and_ignores_repeat() {
        let (session, mut bench) = bench_session();
        let mut host = host(&session);
        host.key_char("n");
        assert!(bench.drain().is_empty(), "disarmed keys stay with the app");
        session.send(Command::Arm(true));
        host.key_char("n");
        assert_eq!(bench.drain(), [vec![0xb0, 67, 127], vec![0xb0, 67, 0]]);
        let mut held = KeyPress::character("n");
        held.repeat = true;
        for _ in 0..64 {
            host.press_key(&held);
        }
        assert!(bench.drain().is_empty());
        held.repeat = false;
        host.press_key(&held);
        assert_eq!(bench.drain().len(), 2);
        session.send(Command::Arm(false));
        host.press_key(&held);
        assert!(bench.drain().is_empty());
    }

    #[test]
    fn shortcut_learning_captures_without_sending() {
        let (session, mut bench) = bench_session();
        let mut host = host(&session);
        session.send(Command::Learn {
            action: id("effect-previous"),
            kind: LearnKind::Key,
        });
        host.key_char("n");
        assert!(
            session.learning().is_some(),
            "another action's key is refused"
        );
        host.key_char("p");
        assert!(session.learning().is_none());
        assert_eq!(keyboard_of(&session, "effect-previous"), Some(key("p")));
        assert!(!session.snapshot().armed);
        session.send(Command::Learn {
            action: id("effect-previous"),
            kind: LearnKind::Key,
        });
        host.press_key(&KeyPress::named(NamedKey::Escape));
        assert!(session.learning().is_none());
        assert_eq!(keyboard_of(&session, "effect-previous"), Some(key("p")));
        assert!(bench.drain().is_empty());
    }

    #[test]
    fn command_chords_do_not_become_pedal_shortcuts() {
        let mut press = KeyPress::character("n");
        press.modifiers.ctrl = true;
        assert!(shortcut(&press).is_none());
        press.modifiers.ctrl = false;
        press.modifiers.meta = true;
        assert!(shortcut(&press).is_none());
        assert!(shortcut(&KeyPress::named(NamedKey::Enter)).is_none());
        assert!(shortcut(&KeyPress::named(NamedKey::Tab)).is_none());
    }

    #[test]
    fn text_focus_keeps_keys_and_cancels_learning() {
        let (session, mut bench) = bench_session();
        session.send(Command::Arm(true));
        let mut host = host(&session);
        assert!(host.click_on(&taproot::Selector::role("textbox")));
        assert!(host.focus().is_some());
        host.key_char("n");
        assert!(bench.drain().is_empty());
        session.send(Command::Learn {
            action: id("effect-next"),
            kind: LearnKind::Key,
        });
        host.key_char("p");
        assert!(session.learning().is_none());
        assert_eq!(keyboard_of(&session, "effect-next"), Some(key("n")));
        assert!(bench.drain().is_empty());
    }
}
