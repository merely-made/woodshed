//! GUI plan R7 done-conditions, through the desktop host's own seams: a Card
//! with a setup link loads it over a scripted app link; a guitar loop on a
//! fake USB volume lands in Hocket at its own bar length; a host-targeted
//! controller press reaches a Looper transport action through Hocket's host
//! policy. The writer is midi-runtime's recording bench.
use super::*;
use midi_runtime::testing::{Bench, MidiEvent};
use ringdown_model::{
    ActionId, Binding, Command, ControllerBinding, ControllerKind, MappingTarget, Route, Setup,
    SetupId, Shortcut,
};
use ringdown_session::testing::ScriptedAppLink;
use ringdown_session::{AppRequest, Session};

fn id(text: &str) -> ActionId {
    ActionId::new(text).unwrap()
}
fn session(bench: &Bench) -> Session {
    Session::open(bench.handle.clone(), crate::guitar::settings_path(None))
}

fn desktop(ui: UiState) -> cambium_genet_winit_host::Harness<UiState, Logic, UiChild> {
    let mut host = cambium_genet_winit_host::Harness::with_command_init(
        move |commands| {
            let commands = commands.clone();
            Init {
                sheet: appearance::stylesheet(&ui),
                state: ui,
                logic: Box::new(move |ui: &UiState| desktop_root(ui, &commands, WindowFrame::Host))
                    as Logic,
                fonts: vec![],
                images: vec![],
            }
        },
        cambium_genet_winit_host::inert_hooks(),
        HostOptions::default(),
    );
    host.layout_at(1180.0, 1400.0);
    host
}

#[test]
fn a_card_with_a_setup_link_loads_it_through_a_scripted_app_link() {
    let bench = Bench::new();
    let session = session(&bench);
    let link = ScriptedAppLink::default();
    session.set_app_link(Box::new(link.clone()));
    session.send(Command::AddSetup {
        name: "Lead".into(),
    });
    let lead = SetupId::new("lead").unwrap();
    session.send(Command::EditSetup(Setup {
        id: lead.clone(),
        name: "Lead".into(),
        tone_slot: Some(2),
        bpm: None,
        meter: None,
        pattern: None,
        note: String::new(),
    }));
    session.send(Command::Connect(Route::App));
    session.poll();
    session.poll();

    let mut ui = UiState::new();
    let mut card = ui.stage.card_from_lens().unwrap();
    card.guitar_setup = Some("lead".into());
    ui.set.push(card);
    ui.select_app_section(woodshed_core::storage::AppSection::Rehearsal);
    ui.guitar.session = true;
    ui.guitar.snapshot = session.snapshot();
    let mut host = desktop(ui);
    let load = taproot::Selector::class("card-guitar-load");
    assert!(host.click_on(&load.with_attr("aria-label", "Load Lead on guitar")));
    assert_eq!(host.state().guitar.commands, [Command::LoadSetup(lead)]);
    host.update(|ui| crate::guitar::forward(&session, ui));
    assert_eq!(link.requests().last(), Some(&AppRequest::SwitchSlot(2)));
    session.poll();
    let notice = session.snapshot().notice.unwrap();
    assert_eq!(notice, "Lead: tone slot 3 applied");
    // The Card shows the result beside its Load button.
    let snapshot = session.snapshot();
    host.update(|ui| ui.guitar.snapshot = snapshot);
    let result = taproot::Selector::class("card-guitar-result").containing("tone slot 3 applied");
    assert_eq!(
        host.with_dom(|dom| taproot::matching_classes(dom, &result).len()),
        1
    );
}

#[test]
fn a_guitar_loop_on_the_usb_volume_lands_in_hocket_at_its_bar_length() {
    use ringdown_session::loopfile::{LoopMeta, fixture};
    let bench = Bench::new();
    let session = session(&bench);
    let volume = tempfile::tempdir().unwrap();
    let loops = volume.path().join(ringdown_session::LOOPS);
    std::fs::create_dir_all(&loops).unwrap();
    // 90 BPM in quarter notes, 4/4, 4 bars: 10.67 s, block-rounded.
    let samples = (16u64 * 44_100 * 60 / 90).div_ceil(256) * 256;
    let pcm = vec![1200i16; usize::try_from(samples).unwrap()];
    let meta = LoopMeta {
        version: 1,
        tempo_bpm: 90,
        beats_per_bar: 4,
        beat_unit: 4,
        bars: 4,
        partial: 0,
    };
    std::fs::write(loops.join("loop0030.wav"), fixture(meta, 44_100, &pcm)).unwrap();
    session.send(Command::SetUsbVolume(Some(volume.path().to_path_buf())));

    let mut ui = UiState::new();
    ui.guitar.fetch_loop = true;
    let mut hocket = crate::guitar_loop::GuitarLoops::default();
    crate::guitar::fetch_loop(&session, &mut ui);
    assert!(!ui.guitar.fetch_loop);
    assert!(session.has_host_work());
    crate::guitar::land_loops(&session, &mut hocket, &mut ui);
    assert!(!session.has_host_work());
    let notice = ui.guitar.loop_notice.clone().unwrap();
    assert!(
        notice.starts_with("Guitar loop in Hocket: take 1"),
        "{notice}"
    );
    assert!(!notice.to_lowercase().contains("sync"));
    let recorded = &hocket.recorder().session;
    let track = &recorded.tracks[0];
    assert_eq!(track.name, crate::guitar_loop::TRACK);
    let phrase = &recorded.phrases[&track.layers[0].phrase_id];
    assert_eq!((phrase.length_bars, phrase.bpm), (4, 90.0));
    // The take holds four bars of 4/4 at 90, to within one block.
    let bar_samples = 4.0 * 60.0 / 90.0 * 44_100.0;
    let held = samples as f64 / bar_samples;
    assert!((held - 4.0).abs() < 256.0 / bar_samples, "{held}");
    // The copy sits beside Ringdown's settings; the volume is unchanged.
    let copied = crate::guitar::loops_dir(&session).join("loop0030.wav");
    assert!(copied.is_file());
    assert_eq!(std::fs::read_dir(&loops).unwrap().count(), 1);
}

#[test]
fn a_host_targeted_controller_press_reaches_a_looper_transport_action() {
    use woodshed_core::loop_plan::LooperSource;
    use woodshed_views::stage::{RecorderBuffer, RecorderObservation};
    let mut bench = Bench::new();
    let session = session(&bench);
    bench.open_input();
    session.poll();
    // Arming needs one live Ringdown mapping: effect-next on the `n` key.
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
        key: Some(Shortcut {
            key: "n".into(),
            shift: false,
            alt: false,
        }),
    });
    // The guitar's own Loop Play Stop on CC 20, pointed at Woodshed.
    session.send(Command::SetController {
        action: id("loop-play-stop"),
        controller: Some(ControllerBinding {
            channel: 1,
            kind: ControllerKind::ControlChange,
            number: 20,
        }),
    });
    session.send(Command::SetMappingTarget {
        action: id("loop-play-stop"),
        target: MappingTarget::Host,
    });
    session.send(Command::Arm(true));
    assert!(
        session.snapshot().armed,
        "{:?}",
        session.snapshot().input_notice
    );

    // The Looper with an admitted Set backing, as its own tests build it.
    let mut ui = UiState::new();
    ui.stage.set_lens(woodshed_core::Lens::Chords);
    let mut card = ui.stage.card_from_lens().unwrap();
    card.timing.bpm = Some(90.0);
    card.timing.hold = woodshedding::rehearsal::Hold::Bars(1);
    ui.set.push(card);
    ui.loop_working_set(ui.working_sets.active_id);
    let plan = ui.requested_loop_plan().unwrap();
    ui.loop_selected = Some(plan.segments[0].id);
    ui.loop_admitted = Some(plan.clone());
    ui.recorder_observation = RecorderObservation {
        source: Some(LooperSource::Set(plan.owner)),
        plan: Some(plan),
        buffers: vec![Some(RecorderBuffer {
            samples: std::sync::Arc::new(vec![0.25, -0.5]),
            sample_rate: 48_000,
        })],
        output_rate: Some(48_000),
        ..Default::default()
    };
    assert!(!ui.song_playing);

    bench.controller(MidiEvent::ControlChange {
        channel: 0,
        controller: 20,
        value: 127,
    });
    session.poll();
    crate::guitar::route_presses(&session, &mut ui);
    assert!(ui.song_playing, "{:?}", ui.loop_notice);
    assert!(
        bench.drain().is_empty(),
        "a host press sends nothing to the guitar"
    );
    // Held: no second press until the control is released.
    bench.controller(MidiEvent::ControlChange {
        channel: 0,
        controller: 20,
        value: 127,
    });
    session.poll();
    crate::guitar::route_presses(&session, &mut ui);
    assert!(ui.song_playing);
    bench.controller(MidiEvent::ControlChange {
        channel: 0,
        controller: 20,
        value: 0,
    });
    bench.controller(MidiEvent::ControlChange {
        channel: 0,
        controller: 20,
        value: 127,
    });
    session.poll();
    crate::guitar::route_presses(&session, &mut ui);
    assert!(!ui.song_playing, "the next press pauses");
}
