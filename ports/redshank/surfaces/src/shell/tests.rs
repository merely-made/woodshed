use super::*;
use crate::scene::test_fixture::{FEED, fixture};
use crate::{LibraryPlace, Mode, RecoveryState, Scene, Seed, theme};
use cambium::{DomHandle, GenetAppRunner, PointerClick};
use cambium_genet_winit_host::Harness;
use genet_scripted_dom::{NodeId, ScriptedDom};
use layout_dom_api::{LayoutDom, LocalName, Namespace};
use redshank_model::ItemId;
use std::cell::RefCell;
use std::rc::Rc;

use crate::{Face, NoteKind, NoteMarker, NowPlaying, Recording, SourceKind, TransportState};
use redshank_model::AnnotationId;

type FullLogic = fn(&RedshankSurfaceState) -> FullView;
type FullRunner = GenetAppRunner<RedshankSurfaceState, FullLogic, FullView, ()>;
type FullHarness = Harness<RedshankSurfaceState, FullLogic, FullView>;

fn now_playing() -> NowPlaying {
    NowPlaying {
        item_id: ItemId("episode-42".into()),
        title: "Wetland".into(),
        feed_title: Some("The Allusionist".into()),
        face: Face::Tag("m4a".into()),
        source: SourceKind::Local,
        position_ms: 84_000,
        duration_ms: Some(121_000),
        resumed_from_ms: Some(81_000),
        buffered_percent: 100,
        markers: vec![NoteMarker {
            id: AnnotationId("note-1".into()),
            offset_ms: 46_000,
            end_offset_ms: None,
            kind: NoteKind::Text,
        }],
    }
}

fn state_with(transport: TransportState) -> RedshankSurfaceState {
    RedshankSurfaceState {
        compact: CompactPlayerState {
            transport,
            now_playing: Some(now_playing()),
            ..CompactPlayerState::default()
        },
        ..Default::default()
    }
}

fn runner(state: RedshankSurfaceState) -> FullRunner {
    let dom: DomHandle = Rc::new(RefCell::new(ScriptedDom::new()));
    FullRunner::new(dom, crate::surface, state)
}

fn node_with_control(dom: &ScriptedDom, root: NodeId, control: &str) -> NodeId {
    let attribute = LocalName::from("aria-controls");
    let empty = Namespace::from("");
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if dom
            .attribute(node, &empty, &attribute)
            .is_some_and(|value| value == control)
        {
            return node;
        }
        pending.extend(dom.dom_children(node));
    }
    panic!("missing tab for {control}");
}

fn node_with_label(dom: &ScriptedDom, root: NodeId, label: &str) -> NodeId {
    let attribute = LocalName::from("aria-label");
    let empty = Namespace::from("");
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if dom
            .attribute(node, &empty, &attribute)
            .is_some_and(|value| value == label)
        {
            return node;
        }
        pending.extend(dom.dom_children(node));
    }
    panic!("missing action for {label}");
}

fn recovery_state(dirty: bool, close_requested: bool, copying: bool) -> RecoveryState {
    RecoveryState {
        error: "Listener recovery failed; original state is preserved.".into(),
        dirty,
        close_requested,
        copying,
        copy_notice: Some("Recovery copy failed: destination already exists.".into()),
    }
}

#[test]
fn shell_carries_the_scope_layout_and_one_panel() {
    let runner = runner(state_with(TransportState::Playing));
    let markup = runner.dom().borrow().outer_html(runner.root());
    assert!(markup.contains("class=\"rs-app t-redshank rs-dock-layout\""));
    assert!(markup.contains("role=\"tablist\""));
    assert!(markup.contains("id=\"redshank-listen-panel\""));
    assert!(!markup.contains("id=\"redshank-library-panel\""));
    assert!(markup.contains("class=\"rs-dock\""));
    assert!(markup.contains("class=\"rs-phone-bar\""));
}

#[test]
fn segment_law_marks_the_selected_destination() {
    let mut runner = runner(state_with(TransportState::Playing));
    let markup = runner.dom().borrow().outer_html(runner.root());
    assert!(markup.contains("class=\"rs-tab rs-segment-on\" role=\"tab\" aria-label=\"Listen\" aria-selected=\"true\""));
    let library = node_with_control(
        &runner.dom().borrow(),
        runner.root(),
        "redshank-library-panel",
    );
    runner.dispatch_click(library, PointerClick::at((1.0, 1.0)));
    let mut commands = Vec::new();
    runner.update(|state| {
        assert_eq!(state.active_tab, SurfaceTab::Library);
        commands.extend(state.drain_commands());
    });
    assert_eq!(commands, [CompactCommand::SelectTab(SurfaceTab::Library)]);
    let markup = runner.dom().borrow().outer_html(runner.root());
    assert!(markup.contains("aria-label=\"Library\" aria-selected=\"true\""));
    assert!(markup.contains("aria-label=\"Listen\" aria-selected=\"false\""));
}

#[test]
fn rail_layout_puts_the_rail_beside_the_tab_strip() {
    let mut state = state_with(TransportState::Playing);
    state.layout = Layout::Rail;
    let runner = runner(state);
    let markup = runner.dom().borrow().outer_html(runner.root());
    assert!(markup.contains("rs-rail-layout"));
    assert!(markup.contains("class=\"rs-rail\""));
    assert!(markup.contains("class=\"rs-rail-tabs\""));
    assert!(!markup.contains("class=\"rs-dock\""));
}

#[test]
fn notice_is_a_status_line_under_the_header() {
    let mut state = state_with(TransportState::Playing);
    state.notice = Some("Feed refreshed".into());
    let runner = runner(state);
    let markup = runner.dom().borrow().outer_html(runner.root());
    assert!(markup.contains("class=\"rs-notice\" role=\"status\""));
    assert!(markup.contains("Feed refreshed"));
}

#[test]
fn recovery_and_copy_outcomes_stay_visible_in_both_layouts() {
    for layout in [Layout::Dock, Layout::Rail] {
        let state = RedshankSurfaceState {
            layout,
            recovery: Some(recovery_state(true, true, false)),
            notice: Some("Playback unavailable".into()),
            ..Default::default()
        };
        let runner = runner(state);
        let markup = runner.dom().borrow().outer_html(runner.root());
        assert_eq!(
            markup.matches("aria-label=\"Listener recovery\"").count(),
            1
        );
        assert!(markup.contains("original state is preserved"));
        assert!(markup.contains("Recovery copy failed: destination already exists"));
        assert!(markup.contains("Playback unavailable"));
        for label in ["Save Recovery Copy", "Keep Working", "Exit Without Saving"] {
            assert_eq!(
                markup.matches(&format!("aria-label=\"{label}\"")).count(),
                1
            );
        }
    }
}

#[test]
fn recovery_actions_emit_intents_without_changing_host_facts() {
    for layout in [Layout::Dock, Layout::Rail] {
        for (label, expected) in [
            ("Save Recovery Copy", CompactCommand::SaveRecoveryCopy),
            ("Keep Working", CompactCommand::KeepWorking),
            ("Exit Without Saving", CompactCommand::ExitWithoutSaving),
        ] {
            let recovery = recovery_state(true, true, false);
            let mut runner = runner(RedshankSurfaceState {
                layout,
                recovery: Some(recovery.clone()),
                ..Default::default()
            });
            let action = node_with_label(&runner.dom().borrow(), runner.root(), label);
            runner.dispatch_click(action, PointerClick::at((1.0, 1.0)));
            let mut commands = Vec::new();
            runner.update(|state| {
                assert_eq!(state.recovery, Some(recovery.clone()));
                commands.extend(state.drain_commands());
            });
            assert_eq!(commands, [expected]);
        }
    }
}

#[test]
fn copying_disables_recovery_actions_and_rejects_clicks() {
    for layout in [Layout::Dock, Layout::Rail] {
        let mut runner = runner(RedshankSurfaceState {
            layout,
            recovery: Some(recovery_state(true, true, true)),
            ..Default::default()
        });
        let markup = runner.dom().borrow().outer_html(runner.root());
        assert!(markup.contains("aria-busy=\"true\""));
        assert!(markup.contains("Saving a separate recovery copy"));
        for label in ["Save Recovery Copy", "Keep Working", "Exit Without Saving"] {
            let action = node_with_label(&runner.dom().borrow(), runner.root(), label);
            assert_eq!(
                runner.dom().borrow().attribute(
                    action,
                    &Namespace::from(""),
                    &LocalName::from("aria-disabled"),
                ),
                Some("true".into()),
            );
            runner.dispatch_click(action, PointerClick::at((1.0, 1.0)));
        }
        runner.update(|state| assert_eq!(state.drain_commands().count(), 0));
    }
}

#[test]
fn recovery_actions_follow_host_dirty_and_close_facts() {
    for layout in [Layout::Dock, Layout::Rail] {
        let clean = runner(RedshankSurfaceState {
            layout,
            recovery: Some(recovery_state(false, false, false)),
            ..Default::default()
        });
        let markup = clean.dom().borrow().outer_html(clean.root());
        assert!(markup.contains("No changes have been made"));
        assert!(!markup.contains("aria-label=\"Save Recovery Copy\""));
        assert!(!markup.contains("aria-label=\"Keep Working\""));
        assert!(!markup.contains("aria-label=\"Exit Without Saving\""));

        let dirty = runner(RedshankSurfaceState {
            layout,
            recovery: Some(recovery_state(true, false, false)),
            ..Default::default()
        });
        let markup = dirty.dom().borrow().outer_html(dirty.root());
        assert!(markup.contains("aria-label=\"Save Recovery Copy\""));
        assert!(!markup.contains("aria-label=\"Keep Working\""));
        assert!(!markup.contains("aria-label=\"Exit Without Saving\""));

        let ordinary = runner(RedshankSurfaceState {
            layout,
            ..Default::default()
        });
        let markup = ordinary.dom().borrow().outer_html(ordinary.root());
        assert!(!markup.contains("aria-label=\"Listener recovery\""));
    }
}

#[test]
fn svg_elements_mount() {
    let dom: DomHandle = Rc::new(RefCell::new(ScriptedDom::new()));
    type Logic =
        fn(&()) -> Box<dyn cambium::AnyView<(), (), cambium::GenetCtx, cambium::GenetElement>>;
    let logic: Logic = |_| {
        Box::new(el(
            "svg",
            Box::new(el("path", ()).attr("d", "M0 0 L16 0 L8 16 Z")),
        ))
    };
    let runner = GenetAppRunner::<(), Logic, _, ()>::new(dom, logic, ());
    let markup = runner.dom().borrow().outer_html(runner.root());
    println!("svg probe: {markup}");
    assert!(markup.contains("<svg"));
}

fn fixtures() -> Vec<(&'static str, RedshankSurfaceState)> {
    let mut empty = RedshankSurfaceState::default();
    empty.compact.transport = TransportState::Empty;
    let mut recording = state_with(TransportState::Playing);
    recording.compact.voice_capture_active = true;
    recording.compact.recording = Some(Recording {
        elapsed_ms: 4_000,
        anchor_ms: 84_000,
        paused_for_capture: true,
    });
    vec![
        ("empty", empty),
        ("playing", state_with(TransportState::Playing)),
        ("paused", state_with(TransportState::Paused)),
        ("buffering", state_with(TransportState::Buffering)),
        ("recording", recording),
        ("completed", state_with(TransportState::Completed)),
        (
            "unavailable",
            state_with(TransportState::Unavailable(
                "Output device unavailable".into(),
            )),
        ),
    ]
}

fn dock_node(dom: &ScriptedDom, root: NodeId) -> NodeId {
    let class = LocalName::from("class");
    let empty = Namespace::from("");
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if dom
            .attribute(node, &empty, &class)
            .is_some_and(|value| value.split_whitespace().any(|name| name == "rs-dock"))
        {
            return node;
        }
        pending.extend(dom.dom_children(node));
    }
    panic!("missing dock");
}

#[test]
fn dock_height_is_identical_in_every_transport_state() {
    let mut heights = Vec::new();
    for (name, state) in fixtures() {
        let logic: FullLogic = crate::surface;
        let mut harness = Harness::new(theme::sheet(), state, logic);
        harness.layout_at(960.0, 640.0);
        let dock = harness.with_dom(|dom| dock_node(dom, dom.document()));
        let rect = harness.painted_rect(dock).expect("dock paints");
        println!("{name}: dock rect {rect:?}");
        heights.push((name, rect.3));
    }
    let first = heights[0].1;
    for (name, height) in &heights {
        assert!(
            (height - first).abs() < 0.5,
            "{name} dock height {height} != {first}"
        );
    }
    assert!(first > 100.0, "dock collapsed to {first}");
}

#[test]
fn dock_height_is_identical_at_phone_width() {
    let mut heights = Vec::new();
    for (name, state) in fixtures() {
        let logic: FullLogic = crate::surface;
        let mut harness = Harness::new(theme::sheet(), state, logic);
        harness.layout_at(412.0, 892.0);
        let dock = harness.with_dom(|dom| dock_node(dom, dom.document()));
        let rect = harness.painted_rect(dock).expect("dock paints");
        println!("phone {name}: dock rect {rect:?}");
        heights.push((name, rect.3));
    }
    let first = heights[0].1;
    for (name, height) in &heights {
        assert!(
            (height - first).abs() < 0.5,
            "{name} phone dock height {height} != {first}"
        );
    }
}

fn border_sides(harness: &FullHarness, node: NodeId, part: &str) -> [Option<String>; 4] {
    ["top", "right", "bottom", "left"]
        .map(|side| harness.computed_value(node, &format!("border-{side}-{part}")))
}

fn window_refuses_border(harness: &FullHarness, node: NodeId) -> bool {
    let styles = border_sides(harness, node, "style");
    let any = |names: &[&str]| {
        styles
            .iter()
            .flatten()
            .any(|style| names.contains(&style.as_str()))
    };
    any(&["double", "ridge", "inset", "outset"])
        || any(&["dashed", "dotted"])
            && ["style", "width", "color"].iter().any(|part| {
                let sides = border_sides(harness, node, part);
                sides.iter().any(|side| *side != sides[0])
            })
}

#[test]
fn every_view_has_only_borders_a_window_can_draw() {
    let logic: FullLogic = crate::surface;
    let class = LocalName::from("class");
    let mut dashes = 0;
    for (width, height) in [(960.0, 640.0), (412.0, 892.0)] {
        let mut harness = Harness::new(theme::sheet(), fixture(), logic);
        harness.layout_at(width, height);
        for tab in SurfaceTab::ALL {
            for scene in Scene::ALL {
                for place in [
                    LibraryPlace::Overview,
                    LibraryPlace::LocalAudio,
                    LibraryPlace::Feed(FEED.to_owned()),
                ] {
                    let view = format!("{tab:?}, {scene:?}, {place:?} at {width}");
                    harness.update(|state| {
                        state.active_tab = tab;
                        state.scene = scene;
                        state.place = place;
                    });
                    let mut pending = vec![harness.with_dom(|dom| dom.document())];
                    while let Some(node) = pending.pop() {
                        let name = harness.with_dom(|dom| {
                            pending.extend(dom.dom_children(node));
                            dom.attribute(node, &Namespace::from(""), &class)
                                .map(str::to_owned)
                        });
                        assert!(
                            !window_refuses_border(&harness, node),
                            "{view}: the border of {name:?}"
                        );
                        dashes += usize::from(
                            name.as_deref() == Some("rs-chain-dashes")
                                && border_sides(&harness, node, "style")[0].as_deref()
                                    == Some("dashed"),
                        );
                    }
                }
            }
        }
    }
    assert!(dashes > 0, "the line to the next refresh has no dashes");
}

#[test]
fn every_scope_class_is_reachable_from_the_state() {
    for (seed, mode) in theme::SCOPES {
        let state = RedshankSurfaceState {
            seed,
            mode,
            ..Default::default()
        };
        assert_eq!(state.scope_class(), theme::scope_class(seed, mode));
    }
    let _ = (Seed::Wetland, Mode::Dark);
}

#[test]
fn artwork_background_image_changes_no_geometry_and_paints_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("artwork.png");
    const PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
        8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 96, 96, 96,
        248, 15, 0, 1, 4, 1, 0, 95, 229, 195, 75, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    std::fs::write(&file, PNG).unwrap();
    let artwork_url = url::Url::from_file_path(&file).unwrap();
    let artwork_path = artwork_url.as_str();
    let face = |artwork: bool| -> (f32, f32, f32, f32) {
        let mut state = state_with(TransportState::Playing);
        if artwork {
            state.compact.now_playing.as_mut().unwrap().face =
                Face::Artwork(artwork_path.to_owned());
        }
        let sheet = if artwork {
            format!(
                "{}
.rs-dock-identity .rs-face {{ background-image: url(\"{artwork_path}\"); }}
",
                theme::sheet()
            )
        } else {
            theme::sheet()
        };
        let logic: FullLogic = crate::surface;
        let mut harness = Harness::new(sheet, state, logic);
        harness.layout_at(960.0, 640.0);
        let node = harness.with_dom(|dom| face_node(dom, dom.document()));
        harness.painted_rect(node).expect("the face paints")
    };
    let plain = face(false);
    let with_artwork = face(true);
    println!("face without artwork: {plain:?}");
    println!("face with background-image: {with_artwork:?}");
    assert_eq!(
        plain, with_artwork,
        "a background image must not move anything"
    );
}

fn face_node(dom: &ScriptedDom, root: NodeId) -> NodeId {
    let class = LocalName::from("class");
    let empty = Namespace::from("");
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if dom
            .attribute(node, &empty, &class)
            .is_some_and(|value| value.split_whitespace().any(|name| name == "rs-face"))
        {
            return node;
        }
        pending.extend(dom.dom_children(node));
    }
    panic!("missing face");
}

#[test]
fn two_versions_offer_both_choices_in_both_layouts() {
    for layout in [Layout::Dock, Layout::Rail] {
        let mut runner = runner(RedshankSurfaceState {
            layout,
            difference: Some("another device changed the same thing (note/a)".into()),
            ..state_with(TransportState::Paused)
        });
        let markup = runner.dom().borrow().outer_html(runner.root());
        assert_eq!(markup.matches("Versions from two devices").count(), 1);
        for (label, expected) in [
            ("Keep this device's version", CompactCommand::KeepThisDevice),
            ("Use the other version", CompactCommand::UseOtherDevice),
        ] {
            let node = node_with_label(&runner.dom().borrow(), runner.root(), label);
            runner.dispatch_click(node, PointerClick::at((1.0, 1.0)));
            let mut commands = Vec::new();
            runner.update(|state| commands.extend(state.drain_commands()));
            assert_eq!(commands, [expected]);
        }
    }
}
