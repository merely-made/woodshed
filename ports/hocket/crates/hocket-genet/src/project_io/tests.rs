use std::sync::Arc;
use std::time::Duration;

use super::*;
use hocket_model::ProjectBundle;
use hocket_model::{Edit, History, Layer, Phrase, Session};
use hocket_project::{
    export::{ExportLength, render_mix, write_stereo_wav},
    handoff::{HandoffEnvelope, HandoffSender},
    media::{InMemoryStore, MediaStore},
    project_store::ProjectStore,
};
use muniment::ZipBackend;
use personae::{IdentityProvider, InMemoryProvider};
use std::collections::BTreeSet;

use hocket_app::ProjectScope;
use hocket_model::SessionId;
fn test_scope() -> ProjectScope {
    ProjectScope {
        generation: 7,
        session: serde_json::from_str("\"00000000-0000-4000-8000-000000000023\"").unwrap(),
    }
}

fn receive(updates: &Receiver<ProjectReply>) -> ProjectUpdate {
    let reply = updates.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(reply.ticket.scope, test_scope());
    assert_eq!(reply.ticket.request, armillary::RequestId(23));
    reply.update
}

fn send(worker: &ActorHandle<ProjectRequest>, value: ProjectCommand) -> bool {
    worker.command(ProjectRequest {
        ticket: crate::test_ticket(test_scope(), armillary::RequestId(23)),
        command: value,
    })
}

#[test]
fn worker_saves_then_opens_a_project() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("practice.hock");
    let wake: Wake = Arc::new(|| {});
    let (worker, updates) = spawn_project_worker(wake);
    let bundle = ProjectBundle::new(Session::new_default(), History::new());
    let saved_head = bundle.history.head;

    assert!(send(
        &worker,
        ProjectCommand::Save {
            allowed_missing: BTreeSet::new(),
            path: path.clone(),
            bundle: bundle.clone(),
            media: InMemoryStore::new(),
            saved_head,
        }
    ));
    match receive(&updates) {
        ProjectUpdate::Saved {
            incomplete: false,
            path: saved,
            saved_head: head,
        } => {
            assert_eq!(saved, path);
            assert_eq!(head, saved_head);
        },
        _ => panic!("expected save result"),
    }

    assert!(send(&worker, ProjectCommand::Open { path }));
    match receive(&updates) {
        ProjectUpdate::Opened { loaded, .. } => assert_eq!(loaded.bundle, bundle),
        _ => panic!("expected open result"),
    }
    drop(worker);
}

#[test]
fn worker_exports_audible_mix_to_wav() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("practice-mix.wav");
    let wake: Wake = Arc::new(|| {});
    let (worker, updates) = spawn_project_worker(wake);
    let mut session = Session::new_default();
    let mut media = InMemoryStore::new();
    let reference = media.put(&[0.25, -0.25], 48_000);
    let phrase = Phrase::new(reference, session.bars_per_phrase, session.bpm, 1);
    session.phrases.insert(phrase.id, phrase.clone());
    session.tracks[0].layers.push(Layer::new(phrase.id));

    assert!(send(
        &worker,
        ProjectCommand::ExportMix {
            path: path.clone(),
            session,
            media,
            solo: BTreeSet::new(),
            length: ExportLength::OneCycle,
        }
    ));
    match receive(&updates) {
        ProjectUpdate::Exported { path: exported } => assert_eq!(exported, path),
        _ => panic!("expected export result"),
    }
    assert!(path.is_file());
    drop(worker);
}

fn bundle_with_media(store: &mut InMemoryStore) -> ProjectBundle {
    let mut session = Session::new_default();
    let mut history = History::new();
    let reference = store.put(&[0.25, -0.5, 0.75], 48_000);
    let phrase = Phrase::new(reference, session.bars_per_phrase, session.bpm, 1);
    let layer = Layer::new(phrase.id);
    history.commit(
        Edit::AppendLayer {
            track_id: session.tracks[0].id,
            phrase,
            layer,
        },
        &mut session,
        1,
    );
    ProjectBundle::new(session, history)
}

#[test]
fn worker_writes_then_reads_a_self_addressed_handoff() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pass.hocket");
    let wake: Wake = Arc::new(|| {});
    let (worker, updates) = spawn_project_worker(wake);

    let me = InMemoryProvider::from_seed([1; 32]);
    let mut store = InMemoryStore::new();
    let bundle = bundle_with_media(&mut store);
    let expected = HandoffEnvelope::create(&bundle, &store, me.master_public_key(), &me).unwrap();
    assert!(send(
        &worker,
        ProjectCommand::PrepareHandoff {
            sender: HandoffSender::attest(bundle.session.id, &me).unwrap(),
            bundle: bundle.clone(),
            media: store,
            recipient: me.master_public_key(),
        }
    ));
    let ProjectUpdate::Prepared(prepared) = receive(&updates) else {
        panic!("missing signing input")
    };
    assert!(!path.exists());
    let envelope = prepared.sign(&me).unwrap();
    assert_eq!(expected.to_bytes().unwrap(), envelope.to_bytes().unwrap());

    assert!(send(
        &worker,
        ProjectCommand::WriteHandoff {
            path: path.clone(),
            envelope,
        }
    ));
    match receive(&updates) {
        ProjectUpdate::HandoffWritten { path: written } => assert_eq!(written, path),
        _ => panic!("expected hand-off written"),
    }
    assert!(path.is_file());

    assert!(send(
        &worker,
        ProjectCommand::ReadHandoff {
            path,
            recipient: me.master_public_key(),
        }
    ));
    match receive(&updates) {
        ProjectUpdate::HandoffReceived { received } => {
            assert_eq!(received.bundle, bundle);
            assert_eq!(received.media.len(), 1);
            assert_eq!(received.sender, me.master_public_key());
        },
        _ => panic!("expected hand-off received"),
    }
    drop(worker);
}

#[test]
fn reading_a_handoff_for_another_recipient_fails_without_panicking() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pass.hocket");
    let wake: Wake = Arc::new(|| {});
    let (worker, updates) = spawn_project_worker(wake);

    let sender = InMemoryProvider::from_seed([1; 32]);
    let recipient = InMemoryProvider::from_seed([2; 32]);
    let other = InMemoryProvider::from_seed([3; 32]);
    let mut store = InMemoryStore::new();
    let bundle = bundle_with_media(&mut store);
    let envelope =
        HandoffEnvelope::create(&bundle, &store, recipient.master_public_key(), &sender).unwrap();

    assert!(send(
        &worker,
        ProjectCommand::WriteHandoff {
            path: path.clone(),
            envelope,
        }
    ));
    match receive(&updates) {
        ProjectUpdate::HandoffWritten { .. } => {},
        _ => panic!("expected hand-off written"),
    }

    assert!(send(
        &worker,
        ProjectCommand::ReadHandoff {
            path,
            recipient: other.master_public_key(),
        }
    ));
    match receive(&updates) {
        ProjectUpdate::Failed { action, .. } => assert_eq!(action, "open hand-off"),
        _ => panic!("expected a surfaced failure"),
    }
    drop(worker);
}
#[test]
fn every_worker_failure_preserves_the_exact_request_and_scope() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing-parent").join("out");
    let identity = InMemoryProvider::from_seed([33; 32]);
    let bundle = ProjectBundle::new(Session::new_default(), History::new());
    let envelope = HandoffEnvelope::create(
        &bundle,
        &InMemoryStore::new(),
        identity.master_public_key(),
        &identity,
    )
    .unwrap();
    let commands = [
        ProjectCommand::Save {
            allowed_missing: BTreeSet::new(),
            path: dir.path().to_owned(),
            saved_head: bundle.history.head,
            bundle: bundle.clone(),
            media: InMemoryStore::new(),
        },
        ProjectCommand::Open {
            path: missing.clone(),
        },
        ProjectCommand::ExportMix {
            path: missing.clone(),
            session: bundle.session.clone(),
            media: InMemoryStore::new(),
            solo: BTreeSet::new(),
            length: ExportLength::OneCycle,
        },
        ProjectCommand::WriteHandoff {
            path: missing.clone(),
            envelope,
        },
        ProjectCommand::ReadHandoff {
            path: missing,
            recipient: identity.master_public_key(),
        },
    ];
    let (worker, updates) = spawn_project_worker(Arc::new(|| {}));
    for (index, command) in commands.into_iter().enumerate() {
        let id = armillary::RequestId(100 + index as u64);
        let scope = ProjectScope {
            generation: index as u64,
            session: SessionId::new(),
        };
        assert!(worker.command(ProjectRequest {
            ticket: crate::test_ticket(scope, id),
            command
        }));
        let reply = updates.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(reply.ticket.scope, scope);
        assert_eq!(reply.ticket.request, id);
        assert!(matches!(reply.update, ProjectUpdate::Failed { .. }));
    }
}
#[test]
#[ignore = "requires an owned HOCKET_PROJECT_NATIVE_FIXTURE_DIR"]
fn prepare_native_project_fixture() {
    let directory = std::path::PathBuf::from(
        std::env::var_os("HOCKET_PROJECT_NATIVE_FIXTURE_DIR").expect("owned fixture directory"),
    );
    assert!(directory.is_absolute() && directory.is_dir());
    let path = directory.join("fixture.hock");
    let wav = directory.join("reference.wav");
    assert!(
        !path.exists() && !wav.exists(),
        "never overwrite fixture artifacts"
    );
    let mut session = Session::new_default();
    let mut history = History::new();
    let mut media = InMemoryStore::new();
    let samples: Vec<f32> = (0..48_000).map(|i| [0.25, -0.5, 0.75][i % 3]).collect();
    let reference = media.put(&samples, 48_000);
    let phrase = Phrase::new(reference, session.bars_per_phrase, session.bpm, 1);
    let layer = Layer::new(phrase.id);
    history.commit(
        Edit::AppendLayer {
            track_id: session.tracks[0].id,
            phrase,
            layer,
        },
        &mut session,
        1,
    );
    let mix = render_mix(&session, &media, &BTreeSet::new(), ExportLength::OneCycle).unwrap();
    write_stereo_wav(&wav, &mix).unwrap();
    let bundle = ProjectBundle::new(session, history);
    pollster::block_on(ProjectStore::new(ZipBackend::open(&path).unwrap()).save(&bundle, &media))
        .unwrap();
    let stored =
        pollster::block_on(ProjectStore::new(ZipBackend::open(&path).unwrap()).load()).unwrap();
    assert_eq!(stored.bundle, bundle);
    assert_eq!(
        stored
            .media
            .get(&reference)
            .unwrap()
            .samples
            .iter()
            .map(|s| s.to_bits())
            .collect::<Vec<_>>(),
        samples.iter().map(|s| s.to_bits()).collect::<Vec<_>>()
    );
    std::fs::write(
        directory.join("fixture.json"),
        serde_json::to_vec_pretty(&bundle).unwrap(),
    )
    .unwrap();
}
