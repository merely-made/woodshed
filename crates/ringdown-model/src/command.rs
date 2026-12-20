use crate::{
    ActionId, Binding, ControllerBinding, Evidence, GuitarExport, LinkPolicy, MappingTarget,
    Pairing, Press, Risk, Route, Setup, SetupId, Shortcut, ToneChange,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LearnKind {
    Key,
    Controller,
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
    Trigger {
        action: ActionId,
        source: Source,
    },
    Release {
        action: ActionId,
    },
    Arm(bool),

    AddAction {
        label: String,
    },
    RemoveAction(ActionId),
    RenameAction {
        action: ActionId,
        label: String,
    },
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
    MidiPort(PortRequest),

    RecordDiagnostics(bool),
    ExportDiagnostics,

    SendPattern {
        name: String,
    },
    ConfirmReplace,
    CancelReplace,
    ExportPattern {
        path: PathBuf,
    },
    SetGuitarExport(GuitarExport),
    SetPatternTempo(f32),
    SetUsbVolume(Option<PathBuf>),

    SwitchToneSlot(u8),
    EditTone {
        slot: u8,
        change: ToneChange,
    },
    ApplyTone(u8),
    SnapshotTones {
        path: Option<PathBuf>,
    },
    RestoreTones {
        path: Option<PathBuf>,
    },
    ImportTonesFromUsb,
    SetLiveApply(bool),
    ScreenShown(Screen),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Screen {
    Play,
    Tones,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RouteRequest {
    Connect(Route),
    Release(Route),
    Reopen(Route),
    Port(PortRequest),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PortRequest {
    Output(Option<String>),
    Input(Option<String>),
    Refresh,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiPorts {
    pub outputs: Vec<String>,
    pub inputs: Vec<String>,
    pub output: Option<String>,
    pub input: Option<String>,
}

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
