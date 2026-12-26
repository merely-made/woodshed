use cambium::{AnyView, GenetCtx, GenetElement};
use hocket_recorder::{Recorder, RecorderAction};

pub mod leaves;
pub mod projection;
mod recorder_adapter;
mod surface;
pub mod theme;

pub use hocket_recorder::host_policy::HostAction as ProjectedAction;
pub use leaves::{RecorderLeaves, RecorderMount};
pub use projection::*;
pub use recorder_adapter::{HocketKey, recorder_projection};
pub use surface::{projected_surface, projected_table, projected_transport};

pub type Child<S> = Box<dyn AnyView<S, (), GenetCtx, GenetElement>>;
pub type Dispatch<S> = fn(&mut S, RecorderAction);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RecorderLayout {
    #[default]
    Full,
    Compact,
}

impl RecorderLayout {
    fn class(self) -> &'static str {
        match self {
            Self::Full => "hocket-recorder-full",
            Self::Compact => "hocket-recorder-compact",
        }
    }
}

pub fn surface<S: 'static>(
    state: &Recorder,
    mount: RecorderMount,
    layout: RecorderLayout,
    dispatch: Dispatch<S>,
) -> Child<S> {
    projected_surface(
        &recorder_projection(state),
        mount,
        layout,
        move |state, action| {
            if let Some(action) = recorder_adapter::recorder_action(action) {
                dispatch(state, action);
            }
        },
    )
}

pub fn table<S: 'static>(
    state: &Recorder,
    mount: RecorderMount,
    layout: RecorderLayout,
    dispatch: Dispatch<S>,
) -> Child<S> {
    projected_table(
        &recorder_projection(state),
        mount,
        layout,
        move |state, action| {
            if let Some(action) = recorder_adapter::recorder_action(action) {
                dispatch(state, action);
            }
        },
    )
}

pub fn transport<S: 'static>(
    state: &Recorder,
    mount: RecorderMount,
    layout: RecorderLayout,
    dispatch: impl Fn(&mut S, RecorderAction) + Clone + 'static,
    accessory: Option<Child<S>>,
) -> Child<S> {
    projected_transport(
        &recorder_projection(state),
        mount,
        layout,
        move |state, action| {
            if let Some(action) = recorder_adapter::recorder_action(action) {
                dispatch(state, action);
            }
        },
        accessory,
    )
}

#[cfg(test)]
mod projection_tests;
