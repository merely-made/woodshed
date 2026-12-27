use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use armillary::{ActorHandle, Emitter, Wake, spawn};
use hocket_model::{MediaRef, NodeId, ProjectBundle, Session, TrackId};
use hocket_project::export::{ExportLength, render_mix, write_stereo_wav};
use hocket_project::handoff::{HandoffEnvelope, HandoffSender, PreparedHandoff, ReceivedHandoff};
use hocket_project::media::{InMemoryStore, MediaStore};
use hocket_project::project_store::{LoadedProject, ProjectStore};
use muniment::ZipBackend;
use personae::Ed25519PublicKey;
use std::collections::BTreeSet;

use crate::shared::worker::{SharedCommand, SharedUpdate, SharedWorker};

use hocket_app::Ticket;

pub struct ProjectRequest {
    pub ticket: Ticket,
    pub command: ProjectCommand,
}

pub struct ProjectReply {
    pub ticket: Ticket,
    pub update: ProjectUpdate,
}

pub enum ProjectCommand {
    Shared(SharedCommand),
    LoadPack {
        path: PathBuf,
    },
    ExportMidi {
        path: PathBuf,
        selection: audio_packs::PackSelection,
    },
    RenderPack {
        selection: audio_packs::PackSelection,
        bpm: f32,
        bars: u8,
    },
    Save {
        path: PathBuf,
        bundle: ProjectBundle,
        media: InMemoryStore,
        allowed_missing: BTreeSet<MediaRef>,
        saved_head: NodeId,
    },
    Open {
        path: PathBuf,
    },
    ExportMix {
        path: PathBuf,
        session: Session,
        media: InMemoryStore,
        solo: BTreeSet<TrackId>,
        length: ExportLength,
    },
    PrepareHandoff {
        sender: HandoffSender,
        bundle: ProjectBundle,
        media: InMemoryStore,
        recipient: Ed25519PublicKey,
    },
    WriteHandoff {
        path: PathBuf,
        envelope: HandoffEnvelope,
    },
    ReadHandoff {
        path: PathBuf,
        recipient: Ed25519PublicKey,
    },
}

pub enum ProjectUpdate {
    Shared(SharedUpdate),
    PackLoaded(audio_packs::PackSelection),
    PackRendered(Vec<f32>),
    Saved {
        path: PathBuf,
        incomplete: bool,
        saved_head: NodeId,
    },
    Opened {
        path: PathBuf,
        loaded: LoadedProject,
    },
    Exported {
        path: PathBuf,
    },
    Prepared(PreparedHandoff),
    HandoffWritten {
        path: PathBuf,
    },
    HandoffReceived {
        received: ReceivedHandoff,
    },
    Failed {
        action: &'static str,
        message: String,
    },
}

pub fn spawn_project_worker(
    wake: Wake,
    open: crate::shared::worker::OpenLibrary,
) -> (ActorHandle<ProjectRequest>, Receiver<ProjectReply>) {
    let mut shared = SharedWorker::new(wake.clone(), open);
    spawn(wake, move |commands, updates| {
        while let Ok(command) = commands.recv() {
            run_command(command, &mut shared, &updates);
        }
    })
}

fn run_command(
    request: ProjectRequest,
    shared: &mut SharedWorker,
    updates: &Emitter<ProjectReply>,
) {
    let ticket = request.ticket;
    let emit = |update| updates.emit(ProjectReply { ticket, update });
    match request.command {
        ProjectCommand::Shared(command) => {
            let action = command.name();
            match shared.run(command) {
                Ok(update) => emit(ProjectUpdate::Shared(update)),
                Err(message) => emit(ProjectUpdate::Failed { action, message }),
            }
        },
        ProjectCommand::LoadPack { path } => match audio_packs::files::load(&path, None) {
            Ok(selection) => emit(ProjectUpdate::PackLoaded(selection)),
            Err(e) => emit(ProjectUpdate::Failed {
                action: "load kit",
                message: e.to_string(),
            }),
        },
        ProjectCommand::ExportMidi { path, selection } => {
            match audio_packs::files::export_midi(&selection, &path) {
                Ok(()) => emit(ProjectUpdate::Exported { path }),
                Err(e) => emit(ProjectUpdate::Failed {
                    action: "export MIDI",
                    message: e.to_string(),
                }),
            }
        },
        ProjectCommand::RenderPack {
            selection,
            bpm,
            bars,
        } => {
            let result = selection
                .at_tempo(bpm)
                .and_then(|p| p.render_bars(48_000, bars));
            match result {
                Ok(samples) => emit(ProjectUpdate::PackRendered(samples)),
                Err(e) => emit(ProjectUpdate::Failed {
                    action: "render drum layer",
                    message: e.to_string(),
                }),
            }
        },

        ProjectCommand::Save {
            path,
            bundle,
            media,
            allowed_missing,
            saved_head,
        } => {
            let result = ZipBackend::open(&path)
                .map_err(|error| error.to_string())
                .and_then(|backend| {
                    pollster::block_on(ProjectStore::new(backend).save_with_unavailable(
                        &bundle,
                        &media,
                        &allowed_missing,
                    ))
                    .map_err(|error| error.to_string())
                });
            match result {
                Ok(()) => {
                    let incomplete = bundle
                        .session
                        .phrases
                        .values()
                        .any(|p| media.get(&p.media).is_none());
                    emit(ProjectUpdate::Saved {
                        path,
                        saved_head,
                        incomplete,
                    })
                },
                Err(message) => emit(ProjectUpdate::Failed {
                    action: "save",
                    message,
                }),
            }
        },
        ProjectCommand::Open { path } => {
            let result = ZipBackend::open(&path)
                .map_err(|error| error.to_string())
                .and_then(|backend| {
                    pollster::block_on(ProjectStore::new(backend).load())
                        .map_err(|error| error.to_string())
                });
            match result {
                Ok(loaded) => emit(ProjectUpdate::Opened { path, loaded }),
                Err(message) => emit(ProjectUpdate::Failed {
                    action: "open",
                    message,
                }),
            }
        },
        ProjectCommand::ExportMix {
            path,
            session,
            media,
            solo,
            length,
        } => match render_mix(&session, &media, &solo, length)
            .and_then(|mix| write_stereo_wav(&path, &mix))
        {
            Ok(()) => emit(ProjectUpdate::Exported { path }),
            Err(error) => emit(ProjectUpdate::Failed {
                action: "export",
                message: error.to_string(),
            }),
        },
        ProjectCommand::PrepareHandoff {
            sender,
            bundle,
            media,
            recipient,
        } => match sender.prepare(bundle, &media, recipient) {
            Ok(prepared) => emit(ProjectUpdate::Prepared(prepared)),
            Err(error) => emit(ProjectUpdate::Failed {
                action: "hand off",
                message: error.to_string(),
            }),
        },
        ProjectCommand::WriteHandoff { path, envelope } => {
            let result = envelope
                .to_bytes()
                .map_err(|error| error.to_string())
                .and_then(|bytes| std::fs::write(&path, bytes).map_err(|error| error.to_string()));
            match result {
                Ok(()) => emit(ProjectUpdate::HandoffWritten { path }),
                Err(message) => emit(ProjectUpdate::Failed {
                    action: "hand off",
                    message,
                }),
            }
        },
        ProjectCommand::ReadHandoff { path, recipient } => {
            let result = std::fs::read(&path)
                .map_err(|error| error.to_string())
                .and_then(|bytes| {
                    HandoffEnvelope::from_bytes(&bytes).map_err(|error| error.to_string())
                })
                .and_then(|envelope| {
                    envelope
                        .receive(recipient)
                        .map_err(|error| error.to_string())
                });
            match result {
                Ok(received) => emit(ProjectUpdate::HandoffReceived { received }),
                Err(message) => emit(ProjectUpdate::Failed {
                    action: "open hand-off",
                    message,
                }),
            }
        },
    }
}
