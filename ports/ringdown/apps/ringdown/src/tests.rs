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
fn root_renders_the_strip_and_the_four_screens() {
    let dir = tempfile::tempdir().unwrap();
    let (mut host, _bench) = app(&dir);
    for tab in ["Play", "Patterns", "Inputs", "Connection"] {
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
    // No app link in this host: no Tones tab and no app-link pads (R6).
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-tab").with_attr("aria-label", "Tones")
        ),
        0
    );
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

#[test]
fn patterns_send_writes_a_five_bar_file_into_the_guitar_folder() {
    let dir = tempfile::tempdir().unwrap();
    let volume = dir.path().join("HYVIBE");
    let drums = volume.join("Drums");
    std::fs::create_dir_all(&drums).unwrap();
    std::fs::write(drums.join("01-Factory.mid"), b"factory").unwrap();
    let settings = dir.path().join("settings.json");
    let stored = ringdown_model::Settings {
        usb_volume_override: Some(volume),
        ..Default::default()
    };
    std::fs::write(&settings, serde_json::to_vec(&stored).unwrap()).unwrap();
    let mut bench = Bench::new();
    let state = AppState::new(Session::open(bench.handle.clone(), settings), None);
    let mut host: H = Harness::new(view::sheet(), state, view::root as Logic);
    host.layout_at(1400.0, 2000.0);
    assert!(host.click_on(&Selector::class("rd-tab").with_attr("aria-label", "Patterns")));
    // The inert test hooks run no after-dispatch tail; do what the host does.
    host.update(AppState::after_commands);
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-file").containing("01-Factory.mid")
        ),
        1,
        "the screen lists the folder once shown"
    );
    assert!(host.click_on(&Selector::class("t-btn").with_attr("data-action", "pack-bundled")));
    host.update(AppState::after_commands);
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Send to guitar")));
    host.update(AppState::after_commands);
    let bytes = std::fs::read(drums.join("02-backbeat.mid")).expect("Send wrote the file");
    assert_eq!(
        std::fs::read(drums.join("01-Factory.mid")).unwrap(),
        b"factory"
    );
    // Read back independently: one track, 4/4, five bars long.
    let smf = midly::Smf::parse(&bytes).unwrap();
    assert_eq!(smf.header.format, midly::Format::SingleTrack);
    let midly::Timing::Metrical(ppq) = smf.header.timing else {
        panic!("metrical timing");
    };
    let mut tick = 0u32;
    let mut meter = None;
    for event in &smf.tracks[0] {
        tick += u32::from(event.delta);
        if let midly::TrackEventKind::Meta(midly::MetaMessage::TimeSignature(n, d, ..)) = event.kind
        {
            meter = Some((n, 1u8 << d));
        }
    }
    assert_eq!(meter, Some((4, 4)));
    let bar = 4 * u32::from(ppq.as_int());
    assert_eq!(tick, 5 * bar, "five bars");
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-file").containing("02-backbeat.mid")
        ),
        1
    );
    assert!(bench.drain().is_empty(), "patterns send no MIDI");
}
