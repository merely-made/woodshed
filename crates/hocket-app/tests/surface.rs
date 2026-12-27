use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use cambium::{
    DomHandle, FocusExit, Key, KeyEvent, Modifiers, NamedKey, PointerClick, ResolvedSurfaceEvent,
    RetainedSurfaceSession, SurfaceEffect, SurfaceViewport,
};
use genet_scripted_dom::{NodeId, ScriptedDom};
use hocket_app::{
    Command, HocketApp, RecorderMount, Services, Update,
    surface_api::{Handle, Host, descriptor, session, stylesheet},
};
use hocket_recorder::{
    AudioAvailability, AudioObservation, CaptureCompletion, CaptureMode, CaptureToken, LayerKey,
    RecorderAudio,
};
use layout_dom_api::{LayoutDom, LocalName, Namespace};
use surface_api::{SurfaceAvailability, SurfaceSourceShape, SurfaceUnavailableReason};

const MOUNT: RecorderMount = RecorderMount::new(73);
const SAMPLES: [f32; 4] = [0.125, -0.25, 0.5, -0.625];

#[derive(Default)]
struct Probe {
    capturing: Cell<Option<CaptureToken>>,
    finish: Cell<bool>,
    releases: Cell<usize>,
    playing: Cell<Option<LayerKey>>,
    lost: Cell<bool>,
    input: Cell<bool>,
    polls: Cell<u32>,
}

struct Audio(Rc<Probe>);

impl Drop for Audio {
    fn drop(&mut self) {
        if self.0.capturing.take().is_some() {
            self.0.releases.set(self.0.releases.get() + 1);
        }
    }
}

impl RecorderAudio for Audio {
    fn availability(&self) -> AudioAvailability {
        if self.0.lost.get() {
            AudioAvailability {
                error: Some("Output disconnected".into()),
                ..Default::default()
            }
        } else {
            AudioAvailability {
                sample_rate: 48_000,
                input: self.0.input.get(),
                error: None,
            }
        }
    }

    fn poll(&mut self) -> AudioObservation {
        self.0.polls.set(self.0.polls.get() + 1);
        let mut observation = AudioObservation::default();
        if self.0.finish.take() {
            observation.completed = Some(CaptureCompletion {
                token: self.0.capturing.take().unwrap(),
                sample_rate: 48_000,
                samples: SAMPLES.to_vec(),
            });
        }
        observation
    }

    fn set_clock(&mut self, _: f32, _: u8, _: u8, _: bool) -> Result<(), String> {
        Ok(())
    }
    fn set_click(&mut self, _: bool) -> Result<(), String> {
        Ok(())
    }

    fn begin_capture(&mut self, token: CaptureToken, _: CaptureMode) -> Result<(), String> {
        assert!(self.0.capturing.replace(Some(token)).is_none());
        Ok(())
    }

    fn stop_free_capture(&mut self, token: CaptureToken) -> Result<(), String> {
        assert_eq!(self.0.capturing.get(), Some(token));
        self.0.finish.set(true);
        Ok(())
    }

    fn play_layer(
        &mut self,
        key: LayerKey,
        samples: Vec<f32>,
        rate: u32,
        _: f32,
        _: bool,
    ) -> Result<(), String> {
        assert_eq!(samples, SAMPLES);
        assert_eq!(rate, 48_000);
        self.0.playing.set(Some(key));
        Ok(())
    }

    fn stop_layer(&mut self, key: LayerKey) -> Result<(), String> {
        assert_eq!(self.0.playing.take(), Some(key));
        Ok(())
    }
}

fn dom() -> DomHandle {
    Rc::new(RefCell::new(ScriptedDom::new()))
}

fn mount(probe: &Rc<Probe>) -> (Host<Audio>, Box<dyn RetainedSurfaceSession>) {
    let handle = Handle::new(
        HocketApp::new(MOUNT, Services::files()),
        Audio(probe.clone()),
    );
    let host = handle.host();
    let session = session(dom(), handle);
    (host, session)
}

fn target(s: &dyn RetainedSurfaceSession, name: &str) -> NodeId {
    let dom = s.dom();
    let dom = dom.borrow();
    let mut stack = vec![s.root()];
    while let Some(node) = stack.pop() {
        if dom.attribute(node, &Namespace::from(""), &LocalName::from("aria-label")) == Some(name) {
            return node;
        }
        stack.extend(dom.dom_children(node));
    }
    panic!("missing {name}")
}

fn attr(s: &dyn RetainedSurfaceSession, label: &str, name: &str) -> String {
    let node = target(s, label);
    s.dom()
        .borrow()
        .attribute(node, &Namespace::from(""), &LocalName::from(name))
        .unwrap()
        .into()
}

fn click(s: &mut dyn RetainedSurfaceSession, name: &str) {
    let node = target(s, name);
    let effects = s.dispatch(ResolvedSurfaceEvent::Click {
        target: node,
        event: PointerClick::at((1., 1.)),
    });
    assert!(effects.contains(&SurfaceEffect::Redraw));
}

fn tick(host: &Host<Audio>, s: &mut dyn RetainedSurfaceSession, time: u64) {
    assert!(host.tick(time, 0.016));
    assert_eq!(s.poll(), [SurfaceEffect::Redraw]);
    assert!(s.poll().is_empty());
}

fn start(probe: &Probe, host: &Host<Audio>, s: &mut dyn RetainedSurfaceSession) {
    probe.input.set(true);
    tick(host, s, 100);
    click(s, "Arm track 1");
    tick(host, s, 116);
    assert_eq!(attr(s, "Arm track 1", "aria-checked"), "true");
    click(s, "Record");
    tick(host, s, 132);
    assert!(probe.capturing.get().is_some());
    assert_eq!(attr(s, "Record", "aria-checked"), "true");
}

#[test]
fn a_recorder_opens_without_an_external_source_and_styles_only_its_scope() {
    let d = descriptor();
    assert_eq!(d.provider_id.as_str(), "hocket");
    assert_eq!(d.surface_id.as_str(), "hocket.recorder");
    assert_eq!(d.accepted_source, SurfaceSourceShape::None);
    let css = stylesheet();
    assert!(css.contains(".hocket-recorder-lane"));
    assert!(css.contains(".hocket-project-command"));
    for rule in css.split('}') {
        if let Some((selectors, _)) = rule.split_once('{') {
            for selector in selectors.split(',') {
                assert!(
                    selector.trim() == ".hocket-surface"
                        || selector.trim().starts_with(".hocket-surface "),
                    "{selector}"
                );
            }
        }
    }
}

#[test]
fn arm_record_mute_and_save_through_the_retained_session() {
    let probe = Rc::new(Probe::default());
    let (host, mut session) = mount(&probe);
    let s = &mut *session;
    assert_eq!(s.descriptor(), &descriptor());
    assert!(
        s.dom()
            .borrow()
            .outer_html(s.root())
            .contains("hocket-surface")
    );
    let viewport = SurfaceViewport {
        width: 1080.,
        height: 730.,
        scale_factor: 1.,
    };
    assert_eq!(s.sync_viewport(viewport), [SurfaceEffect::Redraw]);
    assert!(s.sync_viewport(viewport).is_empty());
    assert!(s.poll().is_empty());
    assert_eq!(
        probe.polls.get(),
        0,
        "the UI must never drive the audio graph"
    );
    start(&probe, &host, s);
    let key = MOUNT.meter_key(0);
    let meter = s.leaves().unwrap().lifetime(&key).unwrap();
    probe.finish.set(true);
    tick(&host, s, 148);
    let voice = probe.playing.get().unwrap();
    let wave = MOUNT.wave_key(voice.track_id);
    assert!(s.leaves().unwrap().contains(&wave));
    assert_eq!(s.shown_leaves().unwrap().lifetime(&key), Some(meter));
    click(s, "Mute track 1");
    tick(&host, s, 164);
    assert_eq!(attr(s, "Mute track 1", "aria-checked"), "true");
    assert!(probe.playing.get().is_none());
    click(s, "Save project");
    let mut requests = host.drain_requests();
    assert_eq!(requests.len(), 1);
    assert!(host.drain_requests().is_empty());
    let request = requests.pop().unwrap();
    assert!(host.awaiting(request.ticket));
    let Command::Save {
        bundle,
        media,
        saved_head,
        path,
        ..
    } = request.command
    else {
        panic!("expected a file save")
    };
    assert!(path.is_none());
    let track = &bundle.session.tracks[0];
    assert!(track.muted && track.armed);
    assert_eq!(track.id, voice.track_id);
    assert_eq!(track.layers.len(), 1);
    let layer = MOUNT.layer_wave_key(track.id, 0, track.layers[0].phrase_id);
    assert!(s.leaves().unwrap().contains(&layer));
    assert_eq!(media.total_frames(), SAMPLES.len());
    assert_eq!(media.iter().next().unwrap().1.samples, SAMPLES);
    assert!(host.apply(request.ticket.reply(Update::Saved {
        path: "Session.hock".into(),
        saved_head,
        incomplete: false
    })));
    assert!(!host.awaiting(request.ticket));
    assert_eq!(s.poll(), [SurfaceEffect::Redraw]);
    let markup = s.dom().borrow().outer_html(s.root());
    assert!(markup.contains("Session") && markup.contains("saved"));
    assert!(host.request_close());
    assert!(host.may_close());
}

#[test]
fn dropping_mid_take_releases_audio_even_if_the_host_and_dom_survive() {
    let probe = Rc::new(Probe::default());
    let (host, mut s) = mount(&probe);
    let dom = s.dom();
    start(&probe, &host, &mut *s);
    assert!(!host.request_close());
    assert_eq!(s.poll(), [SurfaceEffect::Redraw]);
    assert!(dom.borrow().outer_html(s.root()).contains("Stop capture"));
    drop(s);
    assert_eq!(probe.releases.get(), 1);
    assert!(probe.capturing.get().is_none());
    assert!(!host.tick(160, 0.016));
    assert!(host.drain_requests().is_empty());
    drop(host);
    drop(dom);
    assert_eq!(probe.releases.get(), 1);
}

#[test]
fn replies_cannot_cross_live_or_reopened_instances_of_the_same_mount() {
    let probe = Rc::new(Probe::default());
    let (host, mut s) = mount(&probe);
    click(&mut *s, "Save project");
    let ticket = host.drain_requests().pop().unwrap().ticket;
    let (other, mut other_session) = mount(&probe);
    click(&mut *other_session, "Save project");
    let second = other.drain_requests().pop().unwrap().ticket;
    assert!(!other.apply(ticket.reply(Update::Cancelled)));
    assert!(other_session.poll().is_empty());
    assert!(other.awaiting(second));
    drop(s);
    assert!(!host.apply(ticket.reply(Update::Cancelled)));
    assert!(other.apply(second.reply(Update::Cancelled)));
    assert_eq!(other_session.poll(), [SurfaceEffect::Redraw]);
    drop(other_session);

    let (reopened, mut fresh) = mount(&probe);
    click(&mut *fresh, "Save project");
    let current = reopened.drain_requests().pop().unwrap().ticket;
    assert!(!reopened.apply(ticket.reply(Update::Cancelled)));
    assert!(reopened.awaiting(current));
    assert!(reopened.apply(current.reply(Update::Cancelled)));
    assert!(!reopened.apply(current.reply(Update::Cancelled)));
}

#[test]
fn loss_and_recovery_follow_output_even_without_a_microphone() {
    let probe = Rc::new(Probe::default());
    let (host, mut s) = mount(&probe);
    tick(&host, &mut *s, 100);
    assert!(s.availability().is_available());
    assert_eq!(attr(&*s, "Record", "aria-disabled"), "true");
    probe.lost.set(true);
    tick(&host, &mut *s, 116);
    assert_eq!(
        s.availability(),
        SurfaceAvailability::Unavailable(SurfaceUnavailableReason::Other(
            "Output disconnected".into()
        ))
    );
    probe.lost.set(false);
    assert!(host.tick(132, 0.016));
    assert!(host.tick(148, 0.016));
    assert_eq!(s.poll(), [SurfaceEffect::Redraw]);
    assert!(s.poll().is_empty());
    assert_eq!(probe.polls.get(), 4);
    assert!(s.availability().is_available());
}

#[test]
fn tab_and_shift_tab_return_focus_to_the_host_at_the_edges() {
    let (_host, mut s) = mount(&Rc::new(Probe::default()));
    let nodes = s.focusables();
    assert!(nodes.len() > 1);
    for (node, shift, direction) in [
        (*nodes.first().unwrap(), true, FocusExit::Backward),
        (*nodes.last().unwrap(), false, FocusExit::Forward),
    ] {
        s.set_focus(Some(node));
        let effects = s.dispatch(ResolvedSurfaceEvent::Key(KeyEvent::with_mods(
            Key::Named(NamedKey::Tab),
            Modifiers {
                shift,
                ..Default::default()
            },
        )));
        assert!(effects.contains(&SurfaceEffect::FocusExit(direction)));
        assert_eq!(s.focus(), None);
    }
}
