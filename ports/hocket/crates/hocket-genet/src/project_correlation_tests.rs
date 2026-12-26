use super::*;
use crate::project_io::ProjectCommand;
use crate::project_io::{ProjectReply, ProjectRequest, ProjectUpdate};
use hocket_model::{History, ProjectBundle, Session};
use hocket_project::{
    handoff::{HandoffEnvelope, ReceivedHandoff},
    media::{InMemoryStore, MediaStore},
};
use personae::{Ed25519PublicKey, IdentityProvider};
use std::collections::BTreeSet;
use std::sync::{Arc, mpsc::Receiver};
use std::time::Duration;

fn make_state(project: ActorHandle<ProjectRequest>) -> AppState {
    let (updater, _) = armillary::spawn::<crate::update::worker::UpdateCommand, (), _>(
        Arc::new(|| {}),
        |commands, _| while commands.recv().is_ok() {},
    );
    AppState::new(
        project,
        crate::stems_io::spawn_stems_worker(Arc::new(|| {})).0,
        updater,
        Default::default(),
        Ok(LocalIdentity::isolated()),
        true,
    )
}
pub(super) fn fixture() -> (AppState, Receiver<ProjectRequest>) {
    let (worker, requests) = armillary::spawn::<ProjectRequest, ProjectRequest, _>(
        Arc::new(|| {}),
        |commands, updates| {
            while let Ok(request) = commands.recv() {
                updates.emit(request);
            }
        },
    );
    (make_state(worker), requests)
}
pub(super) fn next(requests: &Receiver<ProjectRequest>) -> ProjectRequest {
    requests.recv_timeout(Duration::from_secs(5)).unwrap()
}
pub(super) fn save_at(state: &mut AppState, path: Option<PathBuf>) -> bool {
    state.choose = Box::new(move |_| path.clone());
    state.app.save_as();
    state.dispatch_requests();
    state.app.is_project_io_active()
}

pub(super) fn open(state: &mut AppState, path: PathBuf) -> bool {
    state.choose = Box::new(move |_| Some(path.clone()));
    let busy = state.app.is_project_io_active();
    state.app.choose_project_to_open();
    state.dispatch_requests();
    !busy && state.app.is_project_io_active()
}

pub(super) fn stage(state: &mut AppState, received: ReceivedHandoff) {
    state.app.choose_handoff_to_open();
    let ticket = state.app.drain_requests().next().unwrap().ticket;
    state.apply_project_update(ProjectReply {
        ticket,
        update: ProjectUpdate::HandoffReceived { received },
    });
}

fn send_handoff(state: &mut AppState, path: PathBuf) {
    state.choose = Box::new(move |_| Some(path.clone()));
    state.clipboard = Some(Box::new(genet_clipboard::MemoryClipboard::new()));
    state.app.copy_contact_token();
    state.dispatch_requests();
    state.app.paste_recipient();
    state.dispatch_requests();
    state.app.hand_off();
    state.dispatch_requests();
    assert!(state.app.is_project_io_active());
}

fn receive_handoff(state: &mut AppState, path: PathBuf) {
    state.choose = Box::new(move |_| Some(path.clone()));
    state.app.choose_handoff_to_open();
    state.dispatch_requests();
    assert!(state.app.is_project_io_active());
}

pub(super) fn reply(request: &ProjectRequest, update: ProjectUpdate) -> ProjectReply {
    ProjectReply {
        ticket: request.ticket,
        update,
    }
}
pub(super) fn handoff(state: &AppState) -> (HandoffEnvelope, Ed25519PublicKey) {
    let identity = personae::InMemoryProvider::from_seed([41; 32]);
    let key = identity.master_public_key();
    (
        HandoffEnvelope::create(
            &ProjectBundle::new(
                state.app.recorder.session.clone(),
                state.app.recorder.history.clone(),
            ),
            &state.app.recorder.store,
            key,
            &identity,
        )
        .unwrap(),
        key,
    )
}
#[test]
fn status_changes_do_not_release_pending_work_and_duplicates_do_nothing() {
    let (mut state, requests) = fixture();
    assert!(save_at(&mut state, Some("one.hock".into())));
    let request = next(&requests);
    state.app.report_host_error("identity unavailable".into());
    assert!(state.app.is_project_io_active());
    assert!(!open(&mut state, "two.hock".into()));
    assert!(requests.try_recv().is_err());
    state.apply_project_update(reply(
        &request,
        ProjectUpdate::Saved {
            incomplete: false,
            path: "one.hock".into(),
            saved_head: state.app.recorder.history.head,
        },
    ));
    assert!(!state.app.is_project_io_active());
    assert_eq!(state.app.project_label(), "one");
    state.apply_project_update(reply(
        &request,
        ProjectUpdate::Saved {
            incomplete: false,
            path: "wrong.hock".into(),
            saved_head: state.app.recorder.history.head,
        },
    ));
    state.apply_project_update(reply(
        &request,
        ProjectUpdate::Failed {
            action: "save",
            message: "late".into(),
        },
    ));
    assert_eq!(state.app.project_label(), "one");
    assert_eq!(state.app.project_status_label(), "saved");
}
#[test]
fn unsolicited_results_never_associate_a_file_or_change_status() {
    let (mut state, _) = fixture();
    let before = state.app.project_status_label();
    state.apply_project_update(ProjectReply {
        ticket: crate::test_ticket(state.app.project_scope(), armillary::RequestId(1)),
        update: ProjectUpdate::Saved {
            incomplete: false,
            path: "unsolicited.hock".into(),
            saved_head: state.app.recorder.history.head,
        },
    });
    assert!(state.app.project_path().is_none());
    assert_eq!(state.app.project_status_label(), before);
}
#[test]
fn same_session_acceptance_waits_for_save_and_old_failure_cannot_release_new_work() {
    let (mut state, requests) = fixture();
    let (envelope, key) = handoff(&state);
    stage(&mut state, envelope.receive(key).unwrap());
    assert!(save_at(&mut state, Some("old.hock".into())));
    let old = next(&requests);
    let session = state.app.recorder.session.id;
    state.app.accept_incoming();
    assert_eq!(state.app.recorder.session.id, session);
    assert_eq!(state.app.project_scope(), old.ticket.scope);
    assert!(state.app.has_incoming());
    assert!(state.app.is_project_io_active());
    state.apply_project_update(reply(
        &old,
        ProjectUpdate::Saved {
            incomplete: false,
            path: "old.hock".into(),
            saved_head: state.app.recorder.history.head,
        },
    ));
    state.app.retry_preservation();
    assert_ne!(state.app.project_scope(), old.ticket.scope);
    assert!(save_at(&mut state, Some("new.hock".into())));
    let current = next(&requests);
    assert_ne!(current.ticket.request, old.ticket.request);
    state.apply_project_update(reply(
        &old,
        ProjectUpdate::Failed {
            action: "save",
            message: "old failure".into(),
        },
    ));
    assert!(state.app.is_project_io_active());
    assert_eq!(state.app.project_status_label(), "saving");
    state.apply_project_update(reply(
        &old,
        ProjectUpdate::Saved {
            incomplete: false,
            path: "old.hock".into(),
            saved_head: state.app.recorder.history.head,
        },
    ));
    assert_eq!(state.app.project_label(), "old");
    state.apply_project_update(reply(
        &current,
        ProjectUpdate::Saved {
            incomplete: false,
            path: "new.hock".into(),
            saved_head: state.app.recorder.history.head,
        },
    ));
    assert!(!state.app.is_project_io_active());
    assert_eq!(state.app.project_label(), "new");
}
#[test]
fn wrong_scope_cannot_clear_the_admitted_request() {
    let (mut state, requests) = fixture();
    assert!(save_at(&mut state, Some("kept.hock".into())));
    let request = next(&requests);
    let mut wrong = reply(
        &request,
        ProjectUpdate::Failed {
            action: "save",
            message: "foreign".into(),
        },
    );
    wrong.ticket.scope.generation += 1;
    state.apply_project_update(wrong);
    assert!(state.app.is_project_io_active());
    state.apply_project_update(reply(
        &request,
        ProjectUpdate::Failed {
            action: "save",
            message: "real failure".into(),
        },
    ));
    assert!(!state.app.is_project_io_active());
    assert_eq!(
        state.app.project_status_label(),
        "project error: save: real failure"
    );
}
#[test]
fn handoff_read_and_write_reserve_busy_and_stale_incoming_is_not_staged() {
    let (mut state, requests) = fixture();
    send_handoff(&mut state, "pass.hocket".into());
    let prepare = next(&requests);
    let ticket = prepare.ticket;
    state.apply_project_update(reply(
        &prepare,
        ProjectUpdate::HandoffWritten {
            path: "early".into(),
        },
    ));
    assert!(state.app.awaiting(ticket));
    let ProjectCommand::PrepareHandoff {
        sender,
        bundle,
        media,
        recipient,
    } = prepare.command
    else {
        panic!()
    };
    state.apply_project_update(ProjectReply {
        ticket,
        update: ProjectUpdate::Prepared(sender.prepare(bundle, &media, recipient).unwrap()),
    });
    let written = next(&requests);
    assert_eq!(written.ticket, ticket);
    assert!(matches!(
        &written.command,
        ProjectCommand::WriteHandoff { .. }
    ));
    assert!(state.app.is_project_io_active());
    assert_eq!(state.app.project_status_label(), "writing hand-off");
    state.apply_project_update(reply(
        &written,
        ProjectUpdate::HandoffWritten {
            path: "pass.hocket".into(),
        },
    ));
    assert!(!state.app.is_project_io_active());
    receive_handoff(&mut state, "pass.hocket".into());
    let read = next(&requests);
    assert!(state.app.is_project_io_active());
    assert_eq!(state.app.project_status_label(), "opening hand-off");
    let (incoming, key) = handoff(&state);
    state.app.identity_changed();
    state.apply_project_update(reply(
        &read,
        ProjectUpdate::HandoffReceived {
            received: incoming.receive(key).unwrap(),
        },
    ));
    assert!(!state.app.has_incoming());
}
#[test]
fn a_retired_preparation_cannot_sign_or_consume_the_next_destination() {
    let (mut state, requests) = fixture();
    send_handoff(&mut state, "old.hocket".into());
    let old = next(&requests);
    state.app.identity_changed();
    send_handoff(&mut state, "current.hocket".into());
    let current = next(&requests);
    let ticket = current.ticket;
    for request in [old, current] {
        let ProjectCommand::PrepareHandoff {
            sender,
            bundle,
            media,
            recipient,
        } = request.command
        else {
            panic!("expected preparation");
        };
        state.apply_project_update(ProjectReply {
            ticket: request.ticket,
            update: ProjectUpdate::Prepared(sender.prepare(bundle, &media, recipient).unwrap()),
        });
    }
    let written = next(&requests);
    assert_eq!(written.ticket, ticket);
    assert!(
        matches!(written.command, ProjectCommand::WriteHandoff { path, .. } if path == PathBuf::from("current.hocket"))
    );
}

#[test]
fn edits_during_save_remain_dirty_after_matching_completion() {
    let (mut state, requests) = fixture();
    let saved_head = state.app.recorder.history.head;
    assert!(save_at(&mut state, Some("snapshot.hock".into())));
    let request = next(&requests);
    state.app.recorder.add_track();
    state.tick();
    assert_ne!(state.app.recorder.history.head, saved_head);
    state.apply_project_update(reply(
        &request,
        ProjectUpdate::Saved {
            incomplete: false,
            path: "snapshot.hock".into(),
            saved_head,
        },
    ));
    assert!(state.app.is_dirty());
    assert_eq!(state.app.project_status_label(), "unsaved changes");
}
#[test]
fn disconnection_releases_pending_without_claiming_success() {
    let (done, stopped) = std::sync::mpsc::channel();
    let (worker, _) =
        armillary::spawn::<ProjectRequest, ProjectReply, _>(Arc::new(|| {}), move |commands, _| {
            drop(commands);
            done.send(()).unwrap();
        });
    stopped.recv_timeout(Duration::from_secs(5)).unwrap();
    let mut state = make_state(worker);
    assert!(!save_at(&mut state, Some("never.hock".into())));
    assert!(!state.app.is_project_io_active());
    assert_eq!(
        state.app.project_status_label(),
        "project error: project worker stopped"
    );
    assert!(state.app.project_path().is_none());
}

#[test]
fn stale_open_cannot_replace_current_session_or_associate_its_path() {
    let (mut state, requests) = fixture();
    assert!(open(&mut state, "old.hock".into()));
    let old = next(&requests);
    state.app.identity_changed();
    let current = state.app.recorder.session.id;
    let loaded = hocket_project::project_store::LoadedProject {
        bundle: ProjectBundle::new(Session::new_default(), History::new()),
        media: InMemoryStore::new(),
        missing_media: BTreeSet::new(),
        unreadable_media: BTreeSet::new(),
    };
    state.apply_project_update(reply(
        &old,
        ProjectUpdate::Opened {
            path: "old.hock".into(),
            loaded,
        },
    ));
    assert_eq!(state.app.recorder.session.id, current);
    assert!(state.app.project_path().is_none());
}

#[test]
fn matching_incoming_is_staged_and_matching_open_retires_it() {
    let (mut state, requests) = fixture();
    let (envelope, key) = handoff(&state);
    receive_handoff(&mut state, "pass.hocket".into());
    let read = next(&requests);
    state.apply_project_update(reply(
        &read,
        ProjectUpdate::HandoffReceived {
            received: envelope.receive(key).unwrap(),
        },
    ));
    assert!(state.app.has_incoming());
    assert!(!state.app.is_project_io_active());
    assert!(open(&mut state, "new.hock".into()));
    let open = next(&requests);
    let loaded = hocket_project::project_store::LoadedProject {
        bundle: ProjectBundle::new(Session::new_default(), History::new()),
        media: InMemoryStore::new(),
        missing_media: BTreeSet::new(),
        unreadable_media: BTreeSet::new(),
    };
    let expected = loaded.bundle.session.id;
    state.apply_project_update(reply(
        &open,
        ProjectUpdate::Opened {
            path: "new.hock".into(),
            loaded,
        },
    ));
    assert_eq!(state.app.recorder.session.id, expected);
    assert!(!state.app.has_incoming());
    assert!(!state.app.is_project_io_active());
    assert_eq!(state.app.project_label(), "new");
}

#[test]
fn real_worker_round_trip_connects_save_open_and_handoff_to_the_live_host() {
    let dir = tempfile::tempdir().unwrap();
    let (worker, updates) = crate::project_io::spawn_project_worker(Arc::new(|| {}));
    let mut state = make_state(worker);
    state.app.recorder.add_track();
    state.tick();
    let tracks = state.app.recorder.session.tracks.len();
    assert!(save_at(
        &mut state,
        Some(dir.path().join("saved.hock").to_str().unwrap().into())
    ));
    state.apply_project_update(updates.recv_timeout(Duration::from_secs(5)).unwrap());
    assert_eq!(state.app.project_label(), "saved");
    assert!(!state.app.is_dirty());
    state.app.recorder.add_track();
    state.tick();
    assert!(state.app.is_dirty());
    let before = state.app.project_scope();
    assert!(open(&mut state, dir.path().join("saved.hock")));
    state.apply_project_update(updates.recv_timeout(Duration::from_secs(5)).unwrap());
    assert_eq!(state.app.project_scope(), before);
    assert!(state.app.has_loaded_project());
    state.app.discard_for_preservation();
    assert_ne!(state.app.project_scope(), before);
    assert_eq!(state.app.recorder.session.tracks.len(), tracks);
    assert!(!state.app.is_dirty());
    let path = dir.path().join("pass.hocket");
    send_handoff(&mut state, path.clone());
    state.apply_project_update(updates.recv_timeout(Duration::from_secs(5)).unwrap());
    assert!(state.app.is_project_io_active());
    state.apply_project_update(updates.recv_timeout(Duration::from_secs(5)).unwrap());
    assert!(path.is_file());
    assert!(!state.app.is_project_io_active());
    receive_handoff(&mut state, path);
    state.apply_project_update(updates.recv_timeout(Duration::from_secs(5)).unwrap());
    assert!(state.app.has_incoming());
    assert!(!state.app.is_project_io_active());
    assert_eq!(state.app.project_label(), "saved");
}

#[test]
fn file_save_preserves_unavailable_layers_but_refuses_new_audio_loss() {
    use hocket_project::project_store::ProjectStore;
    use muniment::{Backend, ZipBackend};
    use pollster::block_on;

    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("original.hock");
    let copy = dir.path().join("copy.hock");
    let (worker, updates) = crate::project_io::spawn_project_worker(Arc::new(|| {}));
    let mut state = make_state(worker);
    let services = Services {
        library: true,
        ..state.app.services()
    };
    state.app = HocketApp::new(state.app.mount(), services);
    let ticket = state.app.drain_requests().next().unwrap().ticket;
    state
        .app
        .apply(ticket.reply(hocket_app::Update::Failed("offline".into())));
    let finish = |state: &mut AppState| {
        state.apply_project_update(updates.recv_timeout(Duration::from_secs(5)).unwrap());
    };
    let track = state.app.recorder.session.tracks[0].id;
    for (time, sample) in [(1, 0.25), (2, -0.5)] {
        state
            .app
            .recorder
            .append_imported_audio(track, &[sample; 64], 48_000, time)
            .unwrap();
    }
    save_at(&mut state, Some(original.clone()));
    finish(&mut state);
    assert!(!state.app.is_dirty());
    let backend = ZipBackend::open(&original).unwrap();
    let keys = block_on(backend.list("media/")).unwrap();
    assert_eq!(keys.len(), 2);
    block_on(backend.delete(&keys[0])).unwrap();
    block_on(backend.put(&keys[1], b"damaged")).unwrap();
    let reopen = |path: &std::path::Path| {
        block_on(ProjectStore::new(ZipBackend::open(path).unwrap()).load()).unwrap()
    };
    let damaged = reopen(&original);
    assert_eq!(damaged.missing_media.len(), 1);
    assert_eq!(damaged.unreadable_media.len(), 1);

    assert!(open(&mut state, original.clone()));
    finish(&mut state);
    assert_eq!(
        state.app.recorder.missing_media,
        damaged.unavailable_media()
    );
    let added = state
        .app
        .recorder
        .append_imported_audio(track, &[0.75; 64], 48_000, 3)
        .unwrap();
    let good = state.app.recorder.session.phrases[&added].media;
    save_at(&mut state, Some(original.clone()));
    finish(&mut state);
    assert!(
        !state.app.is_dirty(),
        "{}",
        state.app.project_status_label()
    );
    let saved = reopen(&original);
    assert_eq!(saved.bundle, state.app.recorder.project_bundle());
    assert_eq!(saved.missing_media, damaged.missing_media);
    assert_eq!(saved.unreadable_media, damaged.unreadable_media);
    assert!(saved.media.get(&good).is_some());

    let standalone = dir.path().join("standalone.hock");
    save_at(&mut state, Some(standalone.clone()));
    finish(&mut state);
    assert_eq!(state.app.project_path(), Some(standalone.as_path()));
    assert_eq!(
        state.app.project_status_label(),
        "copy saved without some audio"
    );
    assert_eq!(
        reopen(&standalone).unavailable_media(),
        damaged.unavailable_media()
    );

    state.app.open_library();
    let ticket = state.app.drain_requests().next().unwrap().ticket;
    assert!(state.app.apply(ticket.reply(hocket_app::Update::Library(
        hocket_app::LibraryUpdate::Listed(vec![])
    ))));
    save_at(&mut state, Some(copy.clone()));
    finish(&mut state);
    let copied = reopen(&copy);
    assert_eq!(copied.bundle, saved.bundle);
    assert_eq!(copied.unavailable_media(), damaged.unavailable_media());
    assert!(copied.media.get(&good).is_some());
    assert!(
        state.app.project_status_label().contains("audio"),
        "{}",
        state.app.project_status_label()
    );
    assert_eq!(state.app.project_path(), Some(standalone.as_path()));

    let before = std::fs::read(&copy).unwrap();
    let lost = state
        .app
        .recorder
        .append_imported_audio(track, &[0.125; 64], 48_000, 4)
        .unwrap();
    assert!(state.app.project_status_label().contains("unsaved changes"));
    let lost = state.app.recorder.session.phrases[&lost].media;
    state.app.recorder.store.retain(|key| *key != lost);
    save_at(&mut state, Some(copy.clone()));
    finish(&mut state);
    assert!(
        state
            .app
            .project_status_label()
            .starts_with("project error")
    );
    assert!(state.app.is_dirty());
    assert_eq!(std::fs::read(copy).unwrap(), before);
}
