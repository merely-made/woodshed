// SPDX-License-Identifier: MPL-2.0
//! The app's root view over a real session on midi-runtime's recording bench.
//! No window opens: the shared harness lays out and dispatches the same root
//! the native host would.
use super::*;
use cambium_genet_winit_host::Harness;
use midi_runtime::testing::Bench;
use ringdown_model::{ActionId, Binding, Command};
use taproot::Selector;

type H = Harness<AppState, Logic, Child>;

fn id(text: &str) -> ActionId {
    ActionId::new(text).unwrap()
}

/// A session on the bench with `effect-next` sending CC 67, press and release.
fn app(dir: &tempfile::TempDir) -> (H, Bench) {
    let bench = Bench::new();
    let session = Session::open(bench.handle.clone(), dir.path().join("settings.json"));
    let mut state = AppState::new(session, None);
    state.send(Command::SetBinding {
        action: id("effect-next"),
        binding: Binding {
            enabled: true,
            number: 67,
            release: Some(0),
            ..Default::default()
        },
    });
    let mut harness = Harness::new(view::sheet(), state, view::root as Logic);
    harness.layout_at(1100.0, 1400.0);
    (harness, bench)
}

fn count(host: &H, selector: &Selector) -> usize {
    host.with_dom(|dom| taproot::matching_classes(dom, selector).len())
}

#[test]
fn root_renders_the_pedal_scope_screens() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, _bench) = app(&dir);
    for tab in ["Play", "Inputs", "Connection"] {
        assert_eq!(
            count(
                &host,
                &Selector::class("rd-tab").with_attr("aria-label", tab)
            ),
            1,
            "{tab}"
        );
    }
    assert_eq!(count(&host, &Selector::class("rd-lamp")), 3);
    assert_eq!(count(&host, &Selector::class("rd-pad")), 11);
    assert!(host.click_on(&Selector::class("rd-tab").with_attr("aria-label", "Inputs")));
    assert!(
        count(
            &host,
            &Selector::class("rd-btn").with_attr("aria-label", "Add action")
        ) == 1
    );
    assert!(host.click_on(&Selector::class("rd-tab").with_attr("aria-label", "Connection")));
    // The app shows its port pickers on Connection; the bench host lists none.
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-heading").containing("MIDI ports")
        ),
        1
    );
    assert!(
        host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Refresh MIDI ports"))
    );
    assert!(
        host.state().session.take_route_requests().is_empty(),
        "the app carried it out"
    );
}

#[test]
fn pad_click_reaches_the_session_and_the_one_writer() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, mut bench) = app(&dir);
    assert!(bench.drain().is_empty(), "configuration sends nothing");
    assert!(
        host.click_on(&Selector::class("rd-pad").with_attr("aria-label", "Trigger Effect Next"))
    );
    // The bytes the old Trigger button sent: CC 67 press, then release.
    assert_eq!(bench.drain(), [vec![0xb0, 67, 127], vec![0xb0, 67, 0]]);
    host.update(|state| {
        state.poll();
    });
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-line").containing("Effect Next #")
        ),
        1,
        "the outcome line shows the report"
    );
    // A pad on a disabled binding is unavailable and sends nothing.
    host.click_on(&Selector::class("rd-pad").with_attr("aria-label", "Trigger Effect Previous"));
    assert!(bench.drain().is_empty());
}
