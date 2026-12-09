//! R6 render tests: the Tones tab and app-link pads exist only with an app
//! link; setups list, load and edit under Play.
use crate::tests::{H, Host, count, id, pedal_only, root};
use crate::*;
use cambium_genet_winit_host::Harness;
use ringdown_model::{
    EffectCatalog, EffectKindInfo, EffectParamInfo, Outcome, PadView, Phase, Profile, Route,
    RouteState, Setup, SetupId, ToneChange, ToneEffect, ToneParam, ToneSlotView, ToneSpec,
    ToneState,
};
use taproot::Selector;

fn app_pads() -> Vec<PadView> {
    Profile::app_link_actions()
        .iter()
        .map(|action| PadView {
            action: action.id.clone(),
            label: action.label.clone(),
            route: action.route(),
            risk: action.risk,
            mappings: Vec::new(),
            last_outcome: None,
            unavailable: None,
        })
        .collect()
}

/// A session with a ready app link, slot 1 holding an applied octave.
fn linked() -> Snapshot {
    let mut snapshot = pedal_only();
    snapshot.app_link_present = true;
    snapshot.routes[1] = RouteState {
        route: Route::App,
        phase: Phase::Ready,
        detail: "H2S".into(),
    };
    snapshot.pads.extend(app_pads());
    snapshot.effect_catalog = EffectCatalog {
        kinds: ["Pitch", "Reverb"]
            .into_iter()
            .map(|name| EffectKindInfo {
                name: name.into(),
                params: vec![EffectParamInfo {
                    key: if name == "Pitch" { "Shift" } else { "Decay" }.into(),
                    min: None,
                    max: None,
                    default: None,
                    unit: None,
                }],
            })
            .collect(),
        default_gain_db: Some(20.0),
    };
    snapshot.tone_slots = (0..9)
        .map(|slot| ToneSlotView {
            slot,
            state: if slot == 0 {
                ToneState::Sent
            } else {
                ToneState::Unknown
            },
            tone: (slot == 0).then(|| ToneSpec {
                chain: vec![ToneEffect {
                    params: vec![ToneParam {
                        key: "Shift".into(),
                        value: -12.0,
                    }],
                    ..ToneEffect::new("Pitch")
                }],
                ..ToneSpec::new("Octave", 20.0)
            }),
            result: None,
        })
        .collect();
    snapshot
}

fn mount(snapshot: Snapshot, tab: Tab) -> H {
    let host = Host {
        snapshot,
        view: ViewState {
            tab,
            ..Default::default()
        },
        commands: Vec::new(),
    };
    let mut harness = Harness::new(theme::sheet(), host, root as fn(&Host) -> Child<Host>);
    harness.layout_at(1200.0, 2000.0);
    harness
}

#[test]
fn without_an_app_link_there_is_no_tones_tab_and_no_app_pads() {
    // Even a snapshot that carries app pads shows none without the link.
    let mut snapshot = pedal_only();
    snapshot.pads.extend(app_pads());
    let host = mount(snapshot, Tab::Tones);
    assert_eq!(count(&host, &Selector::class("rd-pad")), 11);
    assert_eq!(
        count(&host, &Selector::class("rd-tab").containing("Tones")),
        0
    );
    assert_eq!(count(&host, &Selector::class("rd-tones")), 0);
    assert_eq!(count(&host, &Selector::class("rd-play")), 1);
}

#[test]
fn with_an_app_link_tones_and_app_pads_render() {
    let mut host = mount(linked(), Tab::Play);
    assert_eq!(count(&host, &Selector::class("rd-pad")), 22);
    host.update(|h| {
        h.snapshot.pads[11].last_outcome = Some(Outcome::Accepted);
    });
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-pad-outcome").containing("Parsed by guitar")
        ),
        1
    );
    assert!(host.click_on(&Selector::class("rd-tab").containing("Tones")));
    assert_eq!(host.state().view.tab, Tab::Tones);
    assert_eq!(
        host.state().commands,
        [Command::ScreenShown(ringdown_model::Screen::Tones)]
    );
    assert_eq!(count(&host, &Selector::class("rd-slot")), 9);
    assert_eq!(count(&host, &Selector::class("rd-slot-sent")), 1);
    assert_eq!(
        count(&host, &Selector::class("rd-warn").containing("vendor app")),
        1
    );
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-row-label").containing("1. Pitch")
        ),
        1
    );

    host.update(|h| h.commands.clear());
    for label in [
        "Apply slot 1 to the guitar",
        "Switch the guitar to slot 1",
        "Add Reverb",
        "Effect 1 bypass",
    ] {
        assert!(
            host.click_on(&Selector::class("rd-btn").with_attr("aria-label", label)),
            "{label}"
        );
    }
    assert_eq!(
        host.state().commands,
        [
            Command::ApplyTone(0),
            Command::SwitchToneSlot(0),
            Command::EditTone {
                slot: 0,
                change: ToneChange::AddEffect {
                    kind: "Reverb".into()
                },
            },
            Command::EditTone {
                slot: 0,
                change: ToneChange::Bypass {
                    index: 0,
                    bypass: true
                },
            },
        ]
    );
    // A knob opens its value draft; Set carries the typed value.
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Effect 1 Shift")));
    assert_eq!(host.state().view.fields.tone_value.text(), "-12");
    host.update(|h| {
        h.commands.clear();
        h.view.fields.tone_value = cambium::TextInput::new("-7".to_string());
    });
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Set Shift")));
    assert_eq!(
        host.state().commands,
        [Command::EditTone {
            slot: 0,
            change: ToneChange::Param {
                index: 0,
                key: "Shift".into(),
                value: -7.0,
            },
        }]
    );
    // An empty slot offers to start a tone.
    assert!(host.click_on(&Selector::class("rd-slot").with_attr("data-ringdown-slot", "4")));
    assert_eq!(host.state().view.tone_slot, 4);
    host.update(|h| h.commands.clear());
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Start a tone")));
    assert_eq!(
        host.state().commands,
        [Command::EditTone {
            slot: 4,
            change: ToneChange::New,
        }]
    );
}

#[test]
fn connection_shows_the_guitar_and_the_policy_notice() {
    let mut snapshot = linked();
    snapshot.guitar_status = Some("H2S 0A1B · firmware V1.2.2/V1.3.0".into());
    snapshot.link_notice = Some("The pedal link dropped within 5 s".into());
    let host = mount(snapshot, Tab::Connection);
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-line").containing("Guitar: H2S 0A1B")
        ),
        1
    );
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-warn").with_attr("data-ringdown-link-notice", "true")
        ),
        1
    );
}

#[test]
fn setups_list_load_and_edit_under_play() {
    let song = Setup {
        id: SetupId::new("song-one").unwrap(),
        name: "Song One".into(),
        tone_slot: Some(2),
        bpm: Some(96.0),
        meter: Some((3, 4)),
        pattern: Some("06-Waltz".into()),
        note: String::new(),
    };
    let mut snapshot = pedal_only();
    snapshot.setups = vec![song.clone()];
    let mut host = mount(snapshot, Tab::Play);
    assert_eq!(count(&host, &Selector::class("rd-setup")), 0);
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Show setups")));
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-row-label")
                .containing("Song One · tone slot 3 · 96 BPM · 3/4 · pattern 06-Waltz")
        ),
        1
    );
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-line").containing("No app link in this build")
        ),
        1
    );
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Load Song One")));
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Edit Song One")));
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Save setup")));
    assert_eq!(
        host.state().commands,
        [
            Command::LoadSetup(song.id.clone()),
            Command::EditSetup(song.clone()),
        ]
    );
    // A bad draft disables Save and says why.
    host.update(|h| {
        h.commands.clear();
        h.view.fields.setup_bpm = cambium::TextInput::new("fast".to_string());
    });
    assert!(host.click_on(&Selector::class("rd-btn").with_attr("aria-label", "Save setup")));
    assert!(host.state().commands.is_empty());
    assert_eq!(
        count(
            &host,
            &Selector::class("rd-line").containing("Tempo must be a number")
        ),
        1
    );
    let _ = id("effect-next");
}
