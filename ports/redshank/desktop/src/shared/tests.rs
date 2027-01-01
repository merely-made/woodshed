use domain_store::test_support::SyntheticMere;

#[test]
fn grants_only_listening_and_its_partition_routes() {
    let declaration = super::declaration();
    declaration.validate().unwrap();
    for (route, allowed) in [
        ("mere/listening", true),
        ("mere/listening/partition", true),
        ("mere/music", false),
        ("mere/music/partition", false),
        ("mere/listening-other/partition", false),
    ] {
        let id = ostiary::app_admission::AppRouteId::new(route).unwrap();
        assert_eq!(declaration.declares_route(&id), allowed, "{route}");
    }
}
use redshank_model::{
    Annotation, AnnotationId, CaptureAnchor, ItemId, LibraryItem, MediaSource, NoteBody,
    NotePrivacy, Progress, RepresentationReceipt,
};
use redshank_surfaces::RedshankSurfaceState;
use tempfile::TempDir;

use super::*;
use crate::{Persistence, arrivals};

struct OneDevice {
    root: TempDir,
    store: Arc<Shared<SyntheticMere>>,
}

fn device(mere: &SyntheticMere) -> OneDevice {
    let root = tempfile::tempdir().unwrap();
    let store = reopen(mere, root.path());
    OneDevice { root, store }
}

fn reopen(mere: &SyntheticMere, root: &Path) -> Arc<Shared<SyntheticMere>> {
    Arc::new(Shared::open(mere.clone(), root, &root.join("personas/a")).unwrap())
}

fn take(root: &Path) -> (ItemId, PathBuf) {
    let path = root.join("take.wav");
    std::fs::write(&path, b"one take").unwrap();
    (arrivals::local_identity(&path).unwrap(), path)
}

fn add(model: &mut RedshankModel, id: &ItemId, path: &Path) {
    let source = MediaSource::Local {
        path: path.to_str().unwrap().into(),
    };
    model
        .add_item(LibraryItem::LocalAudio {
            id: id.clone(),
            title: "Take".into(),
            source,
        })
        .unwrap();
}

fn at(position_ms: u64, updated_at_ms: u64) -> Progress {
    Progress {
        position_ms,
        completed: false,
        updated_at_ms,
    }
}

fn note(id: &str, item: &ItemId, body: NoteBody) -> Annotation {
    Annotation {
        id: AnnotationId(id.into()),
        target: CaptureAnchor {
            item_id: item.clone(),
            offset_ms: 1,
            end_offset_ms: None,
            pressed_offset_ms: None,
            representation: RepresentationReceipt::default(),
            fingerprint: None,
        },
        body,
        created_at_ms: 1,
        privacy: NotePrivacy::Private,
    }
}

fn text(plain_text: &str) -> NoteBody {
    NoteBody::Text {
        plain_text: plain_text.into(),
    }
}

#[test]
fn a_library_reopens_here_and_opens_elsewhere_without_this_devices_paths() {
    let mere = SyntheticMere::default();
    let here = device(&mere);
    let (id, path) = take(here.root.path());
    let mut model = here.store.model().unwrap();
    assert_eq!(model, RedshankModel::default());
    add(&mut model, &id, &path);
    model.settings.volume_percent = 20;
    here.store.save(&model).unwrap();
    let again = reopen(&mere, here.root.path());
    assert_eq!(again.load().unwrap(), Some(model.clone()));

    let there = device(&mere);
    let opened = there.store.model().unwrap();
    assert!(arrivals::here(&model, &id));
    assert!(!arrivals::here(&opened, &id));
    assert_ne!(opened.settings.volume_percent, 20);
    let (same, _) = take(there.root.path());
    assert_eq!(same, id);
}

#[test]
fn a_place_moving_alone_waits_on_the_device_and_is_shared_at_the_end() {
    let mere = SyntheticMere::default();
    let here = device(&mere);
    let (id, path) = take(here.root.path());
    let mut model = RedshankModel::default();
    add(&mut model, &id, &path);
    model.set_progress(&id, at(1, 1)).unwrap();
    here.store.save(&model).unwrap();
    let shared = mere.head();
    model.set_progress(&id, at(5_000, 2)).unwrap();
    here.store.save(&model).unwrap();
    assert_eq!(mere.head(), shared);
    let crashed = reopen(&mere, here.root.path());
    assert_eq!(crashed.model().unwrap().progress[&id], at(5_000, 2));
    drop(crashed);
    let root = here.root;
    drop(here.store);
    assert_ne!(mere.head(), shared);
    let after = device(&mere).store.model().unwrap();
    assert_eq!(after.progress[&id], at(5_000, 2));
    drop(root);
}

#[test]
fn a_voice_note_from_one_device_plays_on_the_other() {
    let mere = SyntheticMere::default();
    let (here, there) = (device(&mere), device(&mere));
    let (id, path) = take(here.root.path());
    let mut model = RedshankModel::default();
    add(&mut model, &id, &path);
    let voice = here.root.path().join("voice");
    let body = voice::write_blob(&voice, 8_000, &[0.1; 80]).unwrap();
    let NoteBody::Audio { blob_id, .. } = &body else {
        panic!("a voice note is audio");
    };
    let blob_id = blob_id.clone();
    model.add_annotation(note("v", &id, body)).unwrap();
    here.store.save(&model).unwrap();

    assert!(there.store.waiting().unwrap());
    there.store.admit(&mut || Ok(())).unwrap();
    assert!(!there.store.waiting().unwrap());
    let kept = |root: &Path| {
        std::fs::read(voice::LocalVoiceCapture::blob_path(root, &blob_id).unwrap()).unwrap()
    };
    assert_eq!(kept(there.root.path()), kept(here.root.path()));
    assert_eq!(there.store.model().unwrap().annotations.len(), 1);
}

#[test]
fn the_app_shows_other_devices_notes_and_offers_a_choice() {
    let mere = SyntheticMere::default();
    let first = device(&mere);
    let (id, path) = take(first.root.path());
    let mut model = RedshankModel::default();
    add(&mut model, &id, &path);
    model.add_annotation(note("n", &id, text("Base"))).unwrap();
    first.store.save(&model).unwrap();
    let base = mere.head();
    let (left, right) = mere.part();
    let here = device(&left);
    let mut ours = here.store.model().unwrap();
    ours.annotations
        .insert(AnnotationId("n".into()), note("n", &id, text("Mine")));
    here.store.save(&ours).unwrap();
    let there = device(&right);
    let mut theirs = there.store.model().unwrap();
    theirs
        .annotations
        .insert(AnnotationId("n".into()), note("n", &id, text("Yours")));
    there.store.save(&theirs).unwrap();
    left.meet(&right, vec![base]);

    let mut desktop = crate::tests::desktop(here.root.path());
    let (model, persistence) = Persistence::restore(here.store.clone());
    desktop.session = crate::session::Session::new(model);
    desktop.persistence = persistence;
    desktop.others = Others::of(here.store.clone());
    let mut state = RedshankSurfaceState::default();
    desktop.others.watch(Arc::new(|| {})).unwrap();
    let started = Instant::now();
    while state.difference.is_none() {
        assert!(started.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(50));
        desktop.follow_other_devices(&mut state);
    }
    let shown = |desktop: &crate::Desktop| {
        desktop.session.model.annotations[&AnnotationId("n".into())]
            .body
            .clone()
    };
    assert_eq!(shown(&desktop), text("Mine"));
    desktop.choose_version(&mut state, Side::Other).unwrap();
    assert_eq!(shown(&desktop), text("Yours"));
    assert_eq!(state.difference, None);
}
