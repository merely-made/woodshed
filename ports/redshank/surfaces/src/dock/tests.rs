use super::*;
use crate::{NowPlaying, Recording, SourceKind};
use cambium::{DomHandle, GenetAppRunner, PointerClick, PointerEvent};
use genet_scripted_dom::{NodeId, ScriptedDom};
use layout_dom_api::{LayoutDom, LocalName, Namespace};
use redshank_model::ItemId;
use std::cell::RefCell;
use std::rc::Rc;

type Logic = fn(&CompactPlayerState) -> CompactView;
type Runner = GenetAppRunner<CompactPlayerState, Logic, CompactView, ()>;

fn playing_state() -> CompactPlayerState {
    CompactPlayerState {
        transport: TransportState::Playing,
        now_playing: Some(NowPlaying {
            item_id: ItemId("episode-42".into()),
            title: "Wetland".into(),
            feed_title: None,
            face: Face::Tag("m4a".into()),
            source: SourceKind::Local,
            position_ms: 62_000,
            duration_ms: Some(3_723_000),
            resumed_from_ms: None,
            buffered_percent: 100,
            markers: Vec::new(),
        }),
        ..CompactPlayerState::default()
    }
}

fn runner(logic: Logic) -> Runner {
    let dom: DomHandle = Rc::new(RefCell::new(ScriptedDom::new()));
    Runner::new(dom, logic, playing_state())
}

fn node_with_label(dom: &ScriptedDom, root: NodeId, label: &str) -> NodeId {
    let aria = LocalName::from("aria-label");
    let empty = Namespace::from("");
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        if dom
            .attribute(node, &empty, &aria)
            .is_some_and(|value| value == label)
        {
            return node;
        }
        pending.extend(dom.dom_children(node));
    }
    panic!("missing control {label}");
}

#[test]
fn every_compact_layout_requires_an_explicit_approximate_note_action() {
    for logic in [
        compact_surface as Logic,
        player_surface as Logic,
        crate::rail::rail_surface as Logic,
    ] {
        let mut runner = runner(logic);
        let id = redshank_model::AnnotationId("unverified-note".into());
        runner.update(|state| {
            state.note_warning = Some(crate::NoteOpenWarning {
                id: id.clone(),
                message: "Couldn't verify this copy.".into(),
            });
        });
        let markup = runner.dom().borrow().outer_html(runner.root());
        assert!(markup.contains("Couldn't verify this copy."));
        let mut commands = Vec::new();
        runner.update(|state| commands.extend(state.drain_commands()));
        assert!(commands.is_empty(), "rendering a warning must not seek");
        let action = node_with_label(
            &runner.dom().borrow(),
            runner.root(),
            "Open at approximate time",
        );
        runner.dispatch_click(action, PointerClick::at((1.0, 1.0)));
        runner.update(|state| commands.extend(state.drain_commands()));
        assert_eq!(commands, [CompactCommand::OpenNoteApproximately(id)]);
    }
}

#[test]
fn compact_surface_has_semantic_player_and_capture_controls() {
    let runner = runner(compact_surface);
    let markup = runner.dom().borrow().outer_html(runner.root());
    assert!(markup.contains("aria-label=\"Player\""));
    assert!(markup.contains("aria-label=\"Capture\""));
    assert!(markup.contains("aria-label=\"Pause\" aria-keyshortcuts=\"Space\""));
    assert!(markup.contains("aria-label=\"Add text note\" aria-keyshortcuts=\"N\""));
    assert!(markup.contains("aria-label=\"Hold to record voice note\""));
    assert!(markup.contains("aria-keyshortcuts=\"R\""));
    assert!(markup.contains("aria-disabled=\"true\""));
    assert!(markup.contains("aria-pressed=\"false\""));
    assert!(markup.contains("Wetland"));
    assert!(markup.contains("1:02"));
    assert!(markup.contains(" / 1:02:03"));
}

#[test]
fn player_and_capture_mount_independently_and_emit_commands() {
    let player = runner(player_surface);
    assert!(
        !player
            .dom()
            .borrow()
            .outer_html(player.root())
            .contains("Capture")
    );

    let mut capture = runner(capture_surface);
    assert!(
        !capture
            .dom()
            .borrow()
            .outer_html(capture.root())
            .contains("Player")
    );
    let note = node_with_label(&capture.dom().borrow(), capture.root(), "Add text note");
    capture.dispatch_click(note, PointerClick::at((1.0, 1.0)));
    let mut commands = Vec::new();
    capture.update(|state| commands.extend(state.drain_commands()));
    assert_eq!(commands, [CompactCommand::AddTextNote]);

    let voice = node_with_label(
        &capture.dom().borrow(),
        capture.root(),
        "Hold to record voice note",
    );
    capture.dispatch_click(voice, PointerClick::at((1.0, 1.0)));
    capture.update(|state| commands.extend(state.drain_commands()));
    assert_eq!(commands, [CompactCommand::AddTextNote]);
}

#[test]
fn text_capture_availability_is_independent_when_explicitly_supplied() {
    let mut capture = runner(capture_surface);
    capture.update(|state| {
        state.transport = TransportState::Unavailable("No output".into());
    });
    let note = node_with_label(&capture.dom().borrow(), capture.root(), "Add text note");
    capture.dispatch_click(note, PointerClick::at((1.0, 1.0)));
    capture.update(|state| assert_eq!(state.drain_commands().count(), 0));

    capture.update(|state| state.text_capture_available = Some(true));
    let note = node_with_label(&capture.dom().borrow(), capture.root(), "Add text note");
    capture.dispatch_click(note, PointerClick::at((1.0, 1.0)));
    capture.update(|state| {
        assert_eq!(
            state.drain_commands().collect::<Vec<_>>(),
            [CompactCommand::AddTextNote]
        )
    });

    capture.update(|state| {
        state.transport = TransportState::Playing;
        state.text_capture_available = Some(false);
    });
    let note = node_with_label(&capture.dom().borrow(), capture.root(), "Add text note");
    capture.dispatch_click(note, PointerClick::at((1.0, 1.0)));
    capture.update(|state| assert_eq!(state.drain_commands().count(), 0));

    capture.update(|state| {
        state.text_capture_available = Some(true);
        state.now_playing = None;
    });
    let note = node_with_label(&capture.dom().borrow(), capture.root(), "Add text note");
    capture.dispatch_click(note, PointerClick::at((1.0, 1.0)));
    capture.update(|state| assert_eq!(state.drain_commands().count(), 0));
}

#[test]
fn voice_capture_uses_pointer_press_and_release() {
    let mut capture = runner(capture_surface);
    capture.update(|state| state.voice_capture_available = true);
    let voice = node_with_label(
        &capture.dom().borrow(),
        capture.root(),
        "Hold to record voice note",
    );
    capture.dispatch_pointer_down(
        voice,
        PointerEvent::new(PointerPhase::Down, (1.0, 1.0), (10.0, 10.0)),
    );
    let mut commands = Vec::new();
    capture.update(|state| {
        commands.extend(state.drain_commands());
        state.voice_capture_active = true;
    });
    assert_eq!(commands, [CompactCommand::BeginVoiceNote]);

    capture.dispatch_pointer_up(PointerEvent::new(
        PointerPhase::Up,
        (1.0, 1.0),
        (10.0, 10.0),
    ));
    capture.update(|state| commands.extend(state.drain_commands()));
    assert_eq!(
        commands,
        [
            CompactCommand::BeginVoiceNote,
            CompactCommand::FinishVoiceNote
        ]
    );
}

#[test]
fn dock_voice_release_survives_the_host_recording_projection() {
    let mut dock = runner(compact_surface);
    dock.update(|state| state.voice_capture_available = true);
    let voice = node_with_label(
        &dock.dom().borrow(),
        dock.root(),
        "Hold to record voice note",
    );
    dock.dispatch_pointer_down(
        voice,
        PointerEvent::new(PointerPhase::Down, (1.0, 1.0), (10.0, 10.0)),
    );
    let mut commands = Vec::new();
    dock.update(|state| {
        commands.extend(state.drain_commands());
        state.voice_capture_active = true;
        state.recording = Some(Recording {
            elapsed_ms: 40,
            anchor_ms: 62_000,
            paused_for_capture: true,
        });
    });
    assert_eq!(commands, [CompactCommand::BeginVoiceNote]);
    dock.dispatch_pointer_up(PointerEvent::new(
        PointerPhase::Up,
        (1.0, 1.0),
        (10.0, 10.0),
    ));
    dock.update(|state| commands.extend(state.drain_commands()));
    assert_eq!(
        commands,
        [
            CompactCommand::BeginVoiceNote,
            CompactCommand::FinishVoiceNote
        ]
    );
}

#[test]
fn stopped_capture_release_is_harmless_and_retained_surface_offers_explicit_retry() {
    let mut dock = runner(compact_surface);
    dock.update(|state| state.voice_capture_available = true);
    let voice = node_with_label(
        &dock.dom().borrow(),
        dock.root(),
        "Hold to record voice note",
    );
    dock.dispatch_pointer_down(
        voice,
        PointerEvent::new(PointerPhase::Down, (1.0, 1.0), (10.0, 10.0)),
    );
    let mut commands = Vec::new();
    dock.update(|state| {
        commands.extend(state.drain_commands());
        state.voice_capture_active = false;
        state.recording = Some(Recording {
            elapsed_ms: 600_000,
            anchor_ms: 62_000,
            paused_for_capture: false,
        });
    });
    dock.dispatch_pointer_up(PointerEvent::new(
        PointerPhase::Up,
        (1.0, 1.0),
        (10.0, 10.0),
    ));
    dock.update(|state| commands.extend(state.drain_commands()));
    assert_eq!(commands, [CompactCommand::BeginVoiceNote]);
    let markup = dock.dom().borrow().outer_html(dock.root());
    assert!(
        markup.contains("CAPTURE RETAINED")
            && markup.contains("Stopped voice capture retained")
    );
    assert!(!markup.contains(">RECORDING<"));
    let retry = node_with_label(&dock.dom().borrow(), dock.root(), "Finish voice note");
    dock.dispatch_click(retry, PointerClick::at((1.0, 1.0)));
    dock.update(|state| commands.extend(state.drain_commands()));
    assert_eq!(
        commands,
        [
            CompactCommand::BeginVoiceNote,
            CompactCommand::FinishVoiceNote
        ]
    );
}

#[test]
fn unavailable_transport_rejects_commands() {
    let mut runner = runner(compact_surface);
    runner.update(|state| {
        state.transport = TransportState::Unavailable("Output device unavailable".into());
    });
    let skip = node_with_label(&runner.dom().borrow(), runner.root(), "Skip backward");
    runner.dispatch_click(skip, PointerClick::at((1.0, 1.0)));
    let mut commands = Vec::new();
    runner.update(|state| commands.extend(state.drain_commands()));
    assert!(commands.is_empty());
    assert!(
        runner
            .dom()
            .borrow()
            .outer_html(runner.root())
            .contains("Output device unavailable")
    );
    let retry = node_with_label(&runner.dom().borrow(), runner.root(), "Retry");
    runner.dispatch_click(retry, PointerClick::at((1.0, 1.0)));
    runner.update(|state| commands.extend(state.drain_commands()));
    assert_eq!(
        commands,
        [CompactCommand::RetryItem(ItemId("episode-42".into()))]
    );
}

#[test]
fn completed_offers_replay() {
    let mut runner = runner(compact_surface);
    runner.update(|state| state.transport = TransportState::Completed);
    let replay = node_with_label(&runner.dom().borrow(), runner.root(), "Replay");
    runner.dispatch_click(replay, PointerClick::at((1.0, 1.0)));
    let mut commands = Vec::new();
    runner.update(|state| commands.extend(state.drain_commands()));
    assert_eq!(commands, [CompactCommand::Replay]);
}

#[test]
fn pressing_the_seek_track_seeks_to_the_pressed_fraction() {
    let mut runner = runner(compact_surface);
    let track = node_with_label(&runner.dom().borrow(), runner.root(), "Seek");
    runner.dispatch_pointer_down(
        track,
        PointerEvent::new(PointerPhase::Down, (25.0, 4.0), (100.0, 16.0)),
    );
    let mut commands = Vec::new();
    runner.update(|state| commands.extend(state.drain_commands()));
    assert_eq!(commands, [CompactCommand::Seek(930_750)]);
}

#[test]
fn recording_swaps_the_transport_row_and_keeps_the_rows() {
    let mut runner = runner(compact_surface);
    runner.update(|state| {
        state.voice_capture_active = true;
        state.recording = Some(Recording {
            elapsed_ms: 4_000,
            anchor_ms: 84_000,
            paused_for_capture: true,
        });
    });
    let markup = runner.dom().borrow().outer_html(runner.root());
    assert!(markup.contains("RECORDING"));
    assert!(markup.contains("anchor frozen at "));
    assert!(markup.contains("rs-rec-dot"));
    assert_eq!(markup.matches("class=\"rs-transport-row").count(), 1);
    let cancel = node_with_label(&runner.dom().borrow(), runner.root(), "Cancel voice note");
    runner.dispatch_click(cancel, PointerClick::at((1.0, 1.0)));
    let mut commands = Vec::new();
    runner.update(|state| commands.extend(state.drain_commands()));
    assert_eq!(commands, [CompactCommand::CancelVoiceNote]);
}

#[test]
fn rate_and_volume_cycle() {
    assert_eq!(next_rate(100), 120);
    assert_eq!(next_rate(150), 80);
    assert_eq!(next_volume(80), 60);
    assert_eq!(next_volume(20), 100);
    let mut runner = runner(compact_surface);
    let rate = node_with_label(
        &runner.dom().borrow(),
        runner.root(),
        "Playback rate 1.0 times",
    );
    runner.dispatch_click(rate, PointerClick::at((1.0, 1.0)));
    let mut commands = Vec::new();
    runner.update(|state| commands.extend(state.drain_commands()));
    assert_eq!(commands, [CompactCommand::SetRate(120)]);
}
