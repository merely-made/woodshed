//! A retained Hocket panel. The host supplies a per-session audio adapter.
//!
//! Make a [Handle], keep its [Host] and move the handle into [session]. Install
//! [stylesheet] once. Call [Host::tick] on the UI thread at the host's audio
//! cadence, then poll the retained session. Drain requests after dispatch and
//! return replies with the original tickets. Poll again after a reply.
//!
//! The adapter must release its voices and capture on drop. Pass a borrowed
//! mount, leaving the output stream and device policy with the host.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use ::surface_api::{
    ProviderId, SurfaceAvailability, SurfaceDescriptor, SurfaceId, SurfaceSourceShape,
    SurfaceUnavailableReason,
};
use cambium::{
    DomHandle, GenetAppRunner, GenetCtx, GenetElement, RetainedSurfaceSession,
    RunnerSurfaceSession, el,
};
use hocket_recorder::{Recorder, RecorderAudio};
use meristem::{MessageCtx, MessageResult, Mut, View, ViewMarker};
use sprigging::LeafRegistry;

use crate::{HocketApp, RecorderLeaves, Reply, Request, Ticket};

pub const PROVIDER_ID: &str = "hocket";
pub const SURFACE_ID: &str = "hocket.recorder";

/// Projects open through the app's file or library requests. A new recorder
/// needs no external source.
pub fn descriptor() -> SurfaceDescriptor {
    SurfaceDescriptor {
        provider_id: ProviderId::from(PROVIDER_ID),
        surface_id: SurfaceId::from(SURFACE_ID),
        label: "Hocket recorder".into(),
        accepted_source: SurfaceSourceShape::None,
    }
}

/// The app and recorder sheets contain flat class rules. Scope every selector
/// in a group so a host's existing Looper keeps its own appearance.
pub fn stylesheet() -> String {
    let mut css = String::from(
        ".hocket-surface { width:100%; height:100%; min-width:0; min-height:0; overflow:auto; }\n",
    );
    for rule in crate::theme::sheet().split_terminator('}') {
        let Some((selectors, body)) = rule.split_once('{') else {
            continue;
        };
        for (i, selector) in selectors.split(',').enumerate() {
            if i > 0 {
                css.push_str(", ");
            }
            css.push_str(".hocket-surface ");
            css.push_str(selector.trim());
        }
        css.push_str(" {");
        css.push_str(body);
        css.push_str("}\n");
    }
    css
}

struct Live<A> {
    app: HocketApp,
    audio: A,
    changed: bool,
}

/// Move this into one retained session. Only the session owns the live app,
/// the audio adapter and the meter and waveform cache.
pub struct Handle<A> {
    live: Rc<RefCell<Live<A>>>,
    leaves: RefCell<RecorderLeaves>,
}

impl<A: RecorderAudio> Handle<A> {
    pub fn new(app: HocketApp, audio: A) -> Self {
        Self {
            leaves: RefCell::new(RecorderLeaves::new(app.mount())),
            live: Rc::new(RefCell::new(Live {
                app,
                audio,
                changed: false,
            })),
        }
    }

    pub fn host(&self) -> Host<A> {
        Host(Rc::downgrade(&self.live))
    }

    fn availability(&self) -> SurfaceAvailability {
        let output = self.live.borrow().audio.availability();
        if output.sample_rate != 0 {
            SurfaceAvailability::Available
        } else {
            SurfaceAvailability::Unavailable(output.error.map_or(
                SurfaceUnavailableReason::Unconfigured,
                SurfaceUnavailableReason::Other,
            ))
        }
    }

    fn paint(&self, leaves: &mut LeafRegistry<u64>) {
        self.leaves
            .borrow_mut()
            .reconcile(leaves, &self.live.borrow().app.recorder);
    }
}

/// Host access expires when the session drops, even if a worker still has a
/// ticket. Audio ticks run immediately. Only the ensuing redraws coalesce.
pub struct Host<A>(Weak<RefCell<Live<A>>>);

impl<A: RecorderAudio> Host<A> {
    /// Supply Unix milliseconds and seconds since the last audio tick.
    pub fn tick(&self, now_ms: u64, delta: f32) -> bool {
        self.update(|app, audio| app.tick(audio, now_ms, delta))
    }

    /// Feed the adapter the host's graph health or resolve a microphone
    /// request. Finish this call before dispatching or polling the session.
    pub fn service_audio(&self, service: impl FnOnce(&mut A, &mut Recorder)) -> bool {
        self.update(|app, audio| service(audio, &mut app.recorder))
    }

    fn update(&self, run: impl FnOnce(&mut HocketApp, &mut A)) -> bool {
        let Some(live) = self.0.upgrade() else {
            return false;
        };
        let mut live = live.borrow_mut();
        let Live {
            app,
            audio,
            changed,
        } = &mut *live;
        run(app, audio);
        *changed = true;
        true
    }

    pub fn drain_requests(&self) -> Vec<Request> {
        self.0
            .upgrade()
            .map(|live| live.borrow_mut().app.drain_requests().collect())
            .unwrap_or_default()
    }

    pub fn awaiting(&self, ticket: Ticket) -> bool {
        self.0
            .upgrade()
            .is_some_and(|live| live.borrow().app.awaiting(ticket))
    }

    pub fn apply(&self, reply: Reply) -> bool {
        let Some(live) = self.0.upgrade() else {
            return false;
        };
        let mut live = live.borrow_mut();
        let accepted = live.app.apply(reply);
        live.changed |= accepted;
        accepted
    }

    /// If refused, poll to show the preservation choices and keep servicing
    /// the mount until the user decides.
    pub fn request_close(&self) -> bool {
        let Some(live) = self.0.upgrade() else {
            return true;
        };
        let mut live = live.borrow_mut();
        let accepted = live.app.request_close();
        live.changed |= !accepted;
        accepted
    }

    pub fn may_close(&self) -> bool {
        self.0
            .upgrade()
            .is_none_or(|live| live.borrow().app.may_close())
    }
}

pub fn session<A: RecorderAudio + 'static>(
    dom: DomHandle,
    handle: Handle<A>,
) -> Box<dyn RetainedSurfaceSession> {
    let runner = GenetAppRunner::new(
        dom,
        |state: &Handle<A>| {
            let live = state.live.borrow();
            let panel = crate::surface(&live.app, |app: &mut HocketApp| app);
            Panel(Box::new(el("div", panel).attr("class", "hocket-surface")))
        },
        handle,
    );
    let mut session = RunnerSurfaceSession::new(
        descriptor(),
        runner,
        Handle::availability,
        |_, _| {},
        |()| Vec::new(),
    )
    .with_leaf_painter(LeafRegistry::new(), Handle::paint)
    .with_poll(
        |state| state.live.borrow().changed,
        |state| state.live.borrow_mut().changed = false,
    );
    session.set_focus_exits(true);
    Box::new(session)
}

// A map_state lens cannot return a reference past a RefCell guard. Borrow the
// one app for each view call, leaving the host free to tick it between calls.
struct Panel(crate::view::Child);

impl ViewMarker for Panel {}

impl<A: 'static> View<Handle<A>, (), GenetCtx> for Panel {
    type Element = GenetElement;
    type ViewState = <crate::view::Child as View<HocketApp, (), GenetCtx>>::ViewState;

    fn build(&self, ctx: &mut GenetCtx, state: &mut Handle<A>) -> (Self::Element, Self::ViewState) {
        self.0.build(ctx, &mut state.live.borrow_mut().app)
    }

    fn rebuild(
        &self,
        prev: &Self,
        tree: &mut Self::ViewState,
        ctx: &mut GenetCtx,
        element: Mut<'_, Self::Element>,
        state: &mut Handle<A>,
    ) {
        self.0.rebuild(
            &prev.0,
            tree,
            ctx,
            element,
            &mut state.live.borrow_mut().app,
        );
    }

    fn teardown(
        &self,
        tree: &mut Self::ViewState,
        ctx: &mut GenetCtx,
        element: Mut<'_, Self::Element>,
    ) {
        self.0.teardown(tree, ctx, element);
    }

    fn message(
        &self,
        tree: &mut Self::ViewState,
        message: &mut MessageCtx,
        element: Mut<'_, Self::Element>,
        state: &mut Handle<A>,
    ) -> MessageResult<()> {
        self.0
            .message(tree, message, element, &mut state.live.borrow_mut().app)
    }
}
