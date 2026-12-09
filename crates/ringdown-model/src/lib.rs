// SPDX-License-Identifier: MPL-2.0
//! Ringdown's portable model: actions as data (G3), their MIDI bindings and
//! input mappings, profiles, setups, capability evidence, per-machine settings
//! and the projections the screens read. No I/O, device, runtime or private
//! protocol; `midi-runtime` admits these actions and the session owns files.

mod action;
mod binding;
mod command;
pub mod input;
pub mod legacy;
mod merge;
mod settings;
mod tone;
mod view;

pub use action::{
    ActionDef, ActionId, ActionKind, GUITAR_LOOP_ACTIONS, MappingConflict, Outcome, Press, Profile,
    Report, Risk, Route, ValidationError, duplicate_mapping, keyboard_action, live_actions,
    validate_actions,
};
pub use binding::{Binding, DEFAULT_RELEASE_MS, MessageKind, RELEASE_MS};
pub use command::{
    Command, DiagnosticsView, LearnKind, Learning, MidiPorts, PortRequest, RouteRequest, Screen,
    Source,
};
pub use input::{
    ControllerBatch, ControllerBinding, ControllerEdges, ControllerEvent, ControllerKind, Edge,
    Mapping, MappingTarget, Shortcut, Target,
};
pub use settings::{
    Capabilities, Evidence, FirmwareKey, GuitarExport, Intro, LinkPolicy, Pairing, Settings, Setup,
    SetupId, WrittenFile,
};
pub use tone::{
    EffectCatalog, EffectKindInfo, EffectParamInfo, TONE_SLOTS, ToneChange, ToneEffect, ToneParam,
    ToneSlotView, ToneSpec, ToneState,
};
pub use view::{DrumFile, PadView, PatternsView, Phase, RouteState, Snapshot};
