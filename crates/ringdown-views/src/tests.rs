use crate::*;
use cambium_genet_winit_host::Harness;
use ringdown_model::{
    Binding, Command, Phase, Profile, Report, Route, RouteState, Snapshot, Source,
};
use taproot::Selector;

#[derive(Default)]
pub(crate) struct Host {
    pub snapshot: Snapshot,
    pub view: ViewState,
    pub commands: Vec<Command>,
}

pub(crate) fn pedal_only() -> Snapshot {
    let mut profile = Profile::seed();
    let next = profile
        .action_mut(&ActionId::new("effect-next").unwrap())
        .unwrap();
    *next.binding_mut().unwrap() = Binding {
        enabled: true,
        number: 67,
        ..Default::default()
    };
    let pads = profile
        .actions
        .iter()
        .map(|action| ringdown_model::PadView {
            action: action.id.clone(),
            label: action.label.clone(),
            route: action.route(),
            risk: action.risk,
            mappings: Vec::new(),
            last_outcome: None,
            unavailable: action.binding().unwrap().messages().err(),
        })
        .collect();
    Snapshot {
        routes: vec![
            RouteState {
                route: Route::Pedal,
                phase: Phase::Ready,
                detail: "IAC Bus 1".into(),
            },
            RouteState {
                detail: "No app link in this build".into(),
                ..RouteState::off(Route::App)
            },
            RouteState::off(Route::Usb),
        ],
        profile_names: vec!["Default".into()],
        evidence: profile
            .actions
            .iter()
            .map(|a| (a.id.clone(), Default::default()))
            .collect(),
        actions: profile.actions,
        pads,
        input_connected: true,
        ..Snapshot::default()
    }
}

pub(crate) fn root(host: &Host) -> Child<Host> {
    surface(
        &host.snapshot,
        &host.view,
        |host: &mut Host| &mut host.view,
        |host: &mut Host, command| host.commands.push(command),
    )
}

pub(crate) type H = Harness<Host, fn(&Host) -> Child<Host>, Child<Host>>;
fn mount(tab: Tab) -> H {
    let host = Host {
        snapshot: pedal_only(),
        view: ViewState {
            tab,
            ..Default::default()
        },
        commands: Vec::new(),
    };
    let mut harness = Harness::new(theme::sheet(), host, root as fn(&Host) -> Child<Host>);
    harness.layout_at(1200.0, 1600.0);
    harness
}
pub(crate) fn count(host: &H, selector: &Selector) -> usize {
    host.with_dom(|dom| taproot::matching_classes(dom, selector).len())
}
pub(crate) fn id(text: &str) -> ActionId {
    ActionId::new(text).unwrap()
}

#[test]
fn play_pads_carry_risk_reasons_and_send_pad_triggers() {
    let mut host = mount(Tab::Play);
    assert_eq!(count(&host, &Selector::class("rd-pad")), 11);
    assert_eq!(count(&host, &Selector::class("rd-pad-risk")), 2);
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-pad").with_attr("data-midi-pedal-trigger", "true")
        ),
        11
    );
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-pad-group").containing("Guitar loop")
        ),
        5
    );
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-pad").with_attr("aria-label", "Trigger Loop Record (Guitar loop)")
        ),
        1
    );
    for class in ["rd-line", "rd-pad-group", "rd-pad-label"] {
        for word in ["sync", "Sync"] {
            assert_eq!(count(&host, &Selector::class(class).containing(word)), 0);
        }
    }
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-pad-unavailable").containing("Binding is disabled")
        ),
        10
    );
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-line").containing("No pedal action sent")
        ),
        1
    );
    assert!(
        host.click_on(
            &Selector::class("rd-pad").with_attr("aria-label", "Trigger Effect Previous")
        )
    );
    assert!(
        host.state().commands.is_empty(),
        "an unavailable pad sends nothing"
    );
    assert!(
        host.click_on(&Selector::class("rd-pad").with_attr("aria-label", "Trigger Effect Next"))
    );
    assert_eq!(
        host.state().commands,
        [Command::Trigger {
            action: id("effect-next"),
            source: Source::Pad,
        }]
    );
    host.update(|h| {
        h.snapshot.last_report = Some(Report::refused(3, &h.snapshot.actions[4], "fixture"));
    });
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-line").containing("Effect Next #3: Refused")
        ),
        1
    );
}

#[test]
fn strip_lamps_arm_and_open_connection() {
    let mut host = mount(Tab::Play);
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-lamp-ready").containing("Pedal Ready")
        ),
        1
    );
    assert_eq!(count(&host, &Selector::class("rd-lamp-off")), 2);
    assert!(host.click_on(&Selector::class("rd-arm").with_attr("role", "switch")));
    assert_eq!(host.state().commands, [Command::Arm(true)]);
    assert!(host.click_on(&Selector::class("rd-lamp").containing("App Off")));
    assert_eq!(host.state().view.tab, Tab::Connection);
}

#[test]
fn inputs_show_the_control_set_and_validate_drafts_on_commit() {
    let mut host = mount(Tab::Inputs);
    for label in [
        "Effect Next learn keyboard",
        "Effect Next clear keyboard",
        "Effect Next learn MIDI",
        "Effect Next clear MIDI",
        "Effect Next mapping target",
        "Effect Next edit",
        "Effect Next hide",
        "Effect Next remove",
        "Arm pedal inputs",
        "Add action",
        "Add profile",
    ] {
        assert_eq!(
            count(
                &host,
                &Selector::class("rd-btn").with_attr("aria-label", label)
            ),
            1,
            "{label}"
        );
    }
    assert!(host.click_on(
        &Selector::class("rd-btn").with_attr("aria-label", "Effect Next learn keyboard")
    ));
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Effect Next edit")));
    assert_eq!(host.state().view.editing, Some(id("effect-next")));
    assert_eq!(host.state().view.fields.number.text(), "67");
    for key in [
        "label",
        "channel",
        "number",
        "press-value",
        "release-value",
        "release-ms",
    ] {
        assert_eq!(
            count(
                &host,
                &Selector::class("rd-field").with_attr("data-ringdown-field", key)
            ),
            1,
            "{key}"
        );
    }
    host.update(|h| h.view.fields.channel = cambium::TextInput::new("17"));
    assert!(
        host.click_on(
            &Selector::class("rd-btn").with_attr("aria-label", "Effect Next apply binding")
        )
    );
    assert_eq!(
        host.state().view.error.as_deref(),
        Some("Channel must be 1–16")
    );
    assert_eq!(
        host.state().commands.len(),
        1,
        "a refused draft sends no command"
    );
    host.update(|h| {
        h.view.fields.channel = cambium::TextInput::new("3");
        h.view.fields.release_ms = cambium::TextInput::new("120");
        h.view.fields.release = cambium::TextInput::new("0");
    });
    assert!(
        host.click_on(
            &Selector::class("rd-btn").with_attr("aria-label", "Effect Next apply binding")
        )
    );
    let Some(Command::SetBinding { action, binding }) = host.state().commands.last() else {
        panic!("expected a binding commit");
    };
    assert_eq!(action, &id("effect-next"));
    assert_eq!(
        (binding.channel, binding.release, binding.release_ms),
        (3, Some(0), 120)
    );
    assert!(host.state().view.error.is_none());
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-row-label").containing("Saved: Control Change · ch 1 · 67")
        ),
        1
    );
    assert!(host.click_on(
        &Selector::class("rd-btn").with_attr("aria-label", "Effect Next reload saved binding")
    ));
    assert_eq!(host.state().view.fields.channel.text(), "1");
    assert_eq!(
        host.state().commands[0],
        Command::Learn {
            action: id("effect-next"),
            kind: ringdown_model::LearnKind::Key,
        }
    );
}

#[test]
fn connection_lists_routes_evidence_and_diagnostics() {
    let mut host = mount(Tab::Connection);
    for route in ["Pedal", "App", "USB"] {
        for verb in ["connect", "release", "reopen"] {
            let label = format!("{route} {verb}");
            assert_eq!(
                count(
                    &host,
                    &Selector::class("rd-btn").with_attr("aria-label", &label)
                ),
                1,
                "{label}"
            );
        }
    }
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-row-label").containing("App: Off · No app link in this build")
        ),
        1
    );
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-btn").containing("Mark confirmed")
        ),
        11
    );
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-heading").containing("MIDI diagnostic history")
        ),
        1
    );
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-line").containing("Script channel: off")
        ),
        1
    );
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Pedal reopen")));
    host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Record MIDI diagnostics"));
    assert_eq!(host.state().commands.len(), 1);
    host.update(|h| h.snapshot.diagnostics.available = true);
    assert!(
        host.click_on(
            &Selector::class("rd-btn").with_attr("aria-label", "Record MIDI diagnostics")
        )
    );
    assert_eq!(
        host.state().commands,
        [
            Command::Reopen(Route::Pedal),
            Command::RecordDiagnostics(true)
        ]
    );
    assert!(
        host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Show latest events"))
    );
    assert!(host.state().view.show_history);
}

#[test]
fn connection_shows_port_pickers_only_when_the_host_offers_them() {
    let mut host = mount(Tab::Connection);
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-heading").containing("MIDI ports")
        ),
        0,
        "Woodshed keeps its pickers in settings"
    );
    host.update(|h| {
        h.snapshot.ports = Some(ringdown_model::MidiPorts {
            outputs: vec!["IAC Bus 1".into(), "Ringdown BLE".into()],
            inputs: Vec::new(),
            output: None,
            input: None,
        })
    });
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-on").with_attr("aria-label", "No midi output")
        ),
        1
    );
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "IAC Bus 1")));
    assert!(
        host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Refresh MIDI ports"))
    );
    use ringdown_model::PortRequest;
    assert_eq!(
        host.state().commands,
        [
            Command::MidiPort(PortRequest::Output(Some("IAC Bus 1".into()))),
            Command::MidiPort(PortRequest::Refresh),
        ]
    );
}

fn patterns_host() -> H {
    let kit = audio_packs::bundled_drum_kit().unwrap();
    let selection = audio_packs::PackSelection::new(kit, "backbeat").unwrap();
    let mut snapshot = pedal_only();
    snapshot.routes[2] = RouteState {
        route: Route::Usb,
        phase: Phase::Ready,
        detail: "/media/player/HYVIBE".into(),
    };
    snapshot.drum_files = vec![
        ringdown_model::DrumFile {
            name: "01-Factory.mid".into(),
            bytes: 120,
            locked: true,
        },
        ringdown_model::DrumFile {
            name: "02-Mine.mid".into(),
            bytes: 300,
            locked: false,
        },
    ];
    snapshot.patterns = ringdown_model::PatternsView {
        kit: Some("Basic drums · backbeat".into()),
        pattern_id: Some("backbeat".into()),
        meter: Some((4, 4)),
        bpm: Some(100.0),
        bars: Some(5),
        volume: Some("/media/player/HYVIBE".into()),
        ..Default::default()
    };
    let mut view = ViewState {
        tab: Tab::Patterns,
        ..Default::default()
    };
    view.patterns.enabled = true;
    view.patterns.kit = Some(selection);
    let host = Host {
        snapshot,
        view,
        commands: Vec::new(),
    };
    let mut harness = Harness::new(theme::sheet(), host, root as fn(&Host) -> Child<Host>);
    harness.layout_at(1400.0, 2000.0);
    harness
}

#[test]
fn patterns_show_the_kit_the_guitar_files_and_send() {
    let mut host = patterns_host();
    assert_eq!(count(&host, &Selector::class("rd-tab")), 4);
    assert_eq!(count(&host, &Selector::class("audio-pack-panel")), 1);
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-file").containing("locked (not written by Ringdown)")
        ),
        1
    );
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-file").containing("02-Mine.mid · 300 bytes · written by Ringdown")
        ),
        1
    );
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-line").containing("Starting a pattern happens on the guitar")
        ),
        1
    );
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-line").containing("(5 bars in the file)")
        ),
        1
    );
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Send to guitar")));
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Lead-in Count-in")));
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Repeat 12 bars")));
    assert_eq!(
        host.state().commands,
        [
            Command::SendPattern {
                name: String::new()
            },
            Command::SetGuitarExport(ringdown_model::GuitarExport {
                intro: ringdown_model::Intro::CountIn,
                body_bars: 4,
            }),
            Command::SetGuitarExport(ringdown_model::GuitarExport {
                intro: ringdown_model::Intro::CountIn,
                body_bars: 12,
            }),
        ]
    );
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Audition")));
    assert!(host.click_on(&Selector::class("t-btn").with_attr("data-action", "pack-step-0-1")));
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Export to file…")));
    let requests = &host.state().view.pattern_requests;
    assert!(matches!(requests[0], PatternRequest::Audition));
    assert!(matches!(
        &requests[1],
        PatternRequest::Pack(audio_pack_views::PackAction::Edit { .. })
    ));
    assert!(matches!(requests[2], PatternRequest::ChooseExportPath));
    host.update(|h| h.snapshot.patterns.replace = Some("02-Mine.mid".into()));
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-row-label").containing("Replace 02-Mine.mid?")
        ),
        1
    );
    let sent = host.state().commands.len();
    host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Send to guitar"));
    assert_eq!(
        host.state().commands.len(),
        sent,
        "Send waits for the answer"
    );
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Replace the file")));
    assert_eq!(host.state().commands.last(), Some(&Command::ConfirmReplace));
    let eject = Selector::class("rd-line").containing("Eject the guitar's volume");
    assert_eq!(count(&host, &eject), 0);
    host.update(|h| h.snapshot.patterns.eject = true);
    assert_eq!(count(&host, &eject), 1);
    host.update(|h| {
        h.snapshot.patterns.replace = None;
        h.snapshot.patterns.silent = vec!["Tom".into()];
        h.snapshot.patterns.refusal = Some("The guitar cannot play this".into());
    });
    for warning in ["no sound for: Tom", "cannot play this"] {
        let line = Selector::class("rd-warn").containing(warning);
        assert_eq!(count(&host, &line), 1, "{warning}");
    }
    let sent = host.state().commands.len();
    host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Send to guitar"));
    assert_eq!(
        host.state().commands.len(),
        sent,
        "a refused file cannot be sent"
    );
}

#[test]
fn patterns_stay_hidden_where_the_host_does_not_carry_them() {
    let host = mount(Tab::Play);
    assert_eq!(count(&host, &Selector::class("rd-tab")), 3);
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-tab").with_attr("aria-label", "Patterns")
        ),
        0
    );
}

#[test]
fn keyboard_highlight_distinguishes_the_pending_message_type() {
    use cambium_genet_winit_host::{KeyPress, NamedKey};

    let mut host = mount(Tab::Inputs);
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Effect Next edit")));
    assert!(host.click_on(&Selector::class("select-box")));
    host.press_key(&KeyPress::named(NamedKey::ArrowDown));
    let rows =
        host.with_dom(|dom| taproot::matching_classes(dom, &Selector::class("select-option")));
    let background = |i: usize| host.computed_value(rows[i], "background-color").unwrap();
    assert_eq!(host.state().view.kind.highlighted(), Some(1));
    assert_ne!(background(0), background(1));
    assert_ne!(background(1), background(2));
    assert!(host.state().commands.is_empty());
}

#[path = "pattern_bars_tests.rs"]
mod pattern_bars;
