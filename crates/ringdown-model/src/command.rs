// SPDX-License-Identifier: MPL-2.0
//! What a screen, key, controller or script asks the session to do. Plain
//! data, so the shared views can emit it without depending on the session.
use crate::{
    ActionId, Binding, ControllerBinding, Evidence, GuitarExport, LinkPolicy, MappingTarget,
    Pairing, Press, Risk, Route, Setup, SetupId, Shortcut, ToneChange,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Where a trigger came from. Arming gates keys, controllers and scripts;
/// on-screen pads always work (G8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    Pad,
    Key,
    Controller,
    Script,
}
impl Source {
    pub fn needs_arming(self) -> bool {
        self != Self::Pad
    }
}

/// What a learn prompt is waiting for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LearnKind {
    /// The next keyboard shortcut becomes the action's key mapping.
    Key,
    /// The next controller press becomes the action's controller mapping.
    Controller,
    /// The next message from a real pedal becomes the action's binding.
    Binding,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Learning {
    pub action: ActionId,
    pub kind: LearnKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "kebab-case")]
pub enum Command {
    /// Press (and for a tap, release) an action.
    Trigger {
        action: ActionId,
        source: Source,
    },
    /// Pad or key up for a momentary action.
    Release {
        action: ActionId,
    },
    Arm(bool),

    /// A new disabled pedal action; its id is derived from the label.
    AddAction {
        label: String,
    },
    RemoveAction(ActionId),
    RenameAction {
        action: ActionId,
        label: String,
    },
    /// Move to `to` in profile order (clamped).
    MoveAction {
        action: ActionId,
        to: usize,
    },
    SetHidden {
        action: ActionId,
        hidden: bool,
    },
    SetBinding {
        action: ActionId,
        binding: Binding,
    },
    SetPress {
        action: ActionId,
        press: Press,
    },
    SetRisk {
        action: ActionId,
        risk: Risk,
    },
    SetKeyboard {
        action: ActionId,
        key: Option<Shortcut>,
    },
    SetController {
        action: ActionId,
        controller: Option<ControllerBinding>,
    },
    SetMappingTarget {
        action: ActionId,
        target: MappingTarget,
    },
    Learn {
        action: ActionId,
        kind: LearnKind,
    },
    CancelLearn,

    AddProfile {
        name: String,
    },
    RenameProfile {
        index: usize,
        name: String,
    },
    SelectProfile(usize),
    DeleteProfile(usize),

    AddSetup {
        name: String,
    },
    EditSetup(Setup),
    DeleteSetup(SetupId),
    LoadSetup(SetupId),
    NextSetup,
    PreviousSetup,

    MarkEvidence {
        action: ActionId,
        evidence: Evidence,
    },
    SetLinkPolicy(LinkPolicy),
    SetPairing(Pairing),

    Connect(Route),
    ReleaseRoute(Route),
    Reopen(Route),
    /// Pick or list MIDI ports, where the host shows its pickers on
    /// Connection ([`crate::Snapshot::ports`]). The host carries it out.
    MidiPort(PortRequest),

    RecordDiagnostics(bool),
    ExportDiagnostics,

    /// Write the selected pattern into the guitar's `/Drums` as
    /// `NN-name.mid` (an empty name means the pattern's id). A locked target
    /// is refused; an unlocked one asks first.
    SendPattern {
        name: String,
    },
    /// Answer the replace question.
    ConfirmReplace,
    CancelReplace,
    /// Write the same bytes to a chosen path, with or without a guitar.
    ExportPattern {
        path: PathBuf,
    },
    SetGuitarExport(GuitarExport),
    /// The selected pattern's tempo, 20 to 400 BPM.
    SetPatternTempo(f32),
    /// Where the guitar's volume is mounted; `None` finds it by label.
    SetUsbVolume(Option<PathBuf>),

    /// Select a tone slot (0..=8) on the guitar over the app link.
    SwitchToneSlot(u8),
    /// Edit a slot's local tone. With live apply on and the slot last
    /// applied, knob, bypass, gain and sustain edits are also written,
    /// at most once per knob per 100 ms.
    EditTone {
        slot: u8,
        change: ToneChange,
    },
    /// Write a slot's local tone to the guitar.
    ApplyTone(u8),
    /// Save the nine local tones to a file; `None` is the file beside the
    /// settings.
    SnapshotTones {
        path: Option<PathBuf>,
    },
    /// Load a tones file into local and push it slot by slot.
    RestoreTones {
        path: Option<PathBuf>,
    },
    /// Read the banks stored on the guitar's USB volume into local only.
    ImportTonesFromUsb,
    SetLiveApply(bool),
    /// The host showed a screen; under One link at a time with switching by
    /// screen, Play asks for the pedal link and Tones for the app link.
    ScreenShown(Screen),
}

/// Screens the link policy can switch on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Screen {
    Play,
    Tones,
}

/// A route request only the host can carry out (it owns the port pickers).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RouteRequest {
    Connect(Route),
    Release(Route),
    Reopen(Route),
    Port(PortRequest),
}

/// A MIDI port choice. Selecting an output opens it, which sends nothing;
/// `None` closes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PortRequest {
    Output(Option<String>),
    Input(Option<String>),
    /// List the ports again.
    Refresh,
}

/// The MIDI ports a host offers on the Connection screen. Woodshed keeps its
/// pickers in its own settings and leaves [`crate::Snapshot::ports`] empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiPorts {
    pub outputs: Vec<String>,
    pub inputs: Vec<String>,
    pub output: Option<String>,
    pub input: Option<String>,
}

/// Transient MIDI diagnostics readout; history never enters settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticsView {
    pub available: bool,
    pub recording: bool,
    pub history_available: bool,
    pub retained_events: usize,
    pub capacity: usize,
    pub overwritten: u64,
    pub truncated_events: usize,
    pub recent_events: Vec<String>,
    pub export_busy: bool,
    pub notice: Option<String>,
}
