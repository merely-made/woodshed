use super::*;
use castellan::authority::PersonaeHost;
use castellan::custody::wallet::ensure_wallet_state;
use castellan::custody::{IdentityVault, InMemoryStorage, Profile, os_kek};
use domain_store::{Attached, Embedded, Resident, SESSION};
use dramatis::view::VaultProtectionView;
use mere_resident::embedded_reservoir::{ReservoirAttachment, ReservoirAttachmentOptions};
use muniment::MemoryBackend;
use ostiary::app_admission::AppId;
use personae::carry::PersonaChainRoot;
use personae::{Ed25519Keypair, PersonaId, ProfileId};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use woodshed_core::settings::AppSettings;
use woodshed_core::storage::{PersistedSession, SessionStore, decode_session};

mod guest;

const ROOT: &str = "WOODSHED_ATTACHED_TEST_ROOT";
const SEED: [u8; 32] = [0x57; 32];

fn owner() -> PersonaChainRoot {
    PersonaChainRoot(Ed25519Keypair::from_seed(SEED).public_key().to_bytes())
}

fn resident(root: &Path) -> Resident {
    let name = root.file_name().unwrap().to_string_lossy();
    #[cfg(windows)]
    let endpoint = format!(r"\\.\pipe\woodshed-{name}");
    #[cfg(not(windows))]
    let endpoint = format!("/tmp/woodshed-{name}.sock");
    Resident {
        endpoint,
        shared_root: root.join("shared"),
        vault_dir: root.join("vault"),
    }
}

fn embed(resident: &Resident, persona: PersonaId) -> Result<Embedded, String> {
    let host = PersonaeHost::new(
        IdentityVault::with_profile(
            InMemoryStorage::new(),
            Profile::new(
                ProfileId("practice".into()),
                "Synthetic player",
                Ed25519Keypair::from_seed(SEED),
            ),
        ),
        None,
        VaultProtectionView::Ephemeral,
    );
    let options = ReservoirAttachmentOptions {
        endpoint: resident.endpoint.clone(),
        application: AppId::new(CUSTODY_APP),
        declaration: app_declaration(),
        grants: Vec::new(),
        shared_root: resident.shared_root.clone(),
        persona,
        domain: catchment::DomainId::new(DOMAIN).unwrap(),
        session_duration: SESSION,
    };
    Embedded::hold(CUSTODY_APP, async move || {
        ReservoirAttachment::open(options, || async { Ok(Arc::new(host) as _) })
            .await
            .map_err(|error| error.to_string())
    })
}

fn files(at: &Path) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(at).into_iter().flatten() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.append(&mut files(&path));
        } else {
            found.insert(path.clone(), std::fs::read(&path).unwrap());
        }
    }
    found
}

fn turn_sync_on() {
    use mere_resident::settings::{default_app_dir, settings_path};
    let settings = settings_path(&default_app_dir(), &ProfileId("practice".into()));
    std::fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let on = r#"{"device_label":"test","sync":{"graph":"music-test","encrypted":true}}"#;
    std::fs::write(settings, on).unwrap();
}

#[test]
fn music_scope_preserves_personal_device_files_and_separates_other_homes() {
    use domain_store::choices::Location;
    let persona = owner().persona_id();
    let personal = Location::personal(persona);
    let mut another = personal;
    another.home.0 = "c8010912-50c6-47ef-b95e-75e52fff55de".parse().unwrap();
    let root = Path::new("test");
    let legacy = super::workspace_directory(root, "owner", personal);
    let scoped = super::workspace_directory(root, "owner", another);
    assert_eq!(legacy, super::super::device_directory(root, "owner"));
    assert!(!scoped.starts_with(&legacy));
    assert_ne!(scoped, super::workspace_directory(root, "other", another));
    assert_ne!(
        another.route(DOMAIN).unwrap(),
        personal.route(DOMAIN).unwrap()
    );
}

#[test]
fn a_practice_lives_in_the_music_mere_and_the_old_store_is_untouched() {
    let root = tempfile::tempdir().unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "--nocapture"])
        .arg("storage::attached::tests::embedded_child")
        .env(ROOT, root.path())
        .env("MERE_ROOT", root.path().join("settings"))
        .env("LOCALAPPDATA", root.path().join("settings"))
        .env("XDG_DATA_HOME", root.path().join("settings"))
        .output()
        .unwrap();
    let said = [output.stdout, output.stderr].concat();
    let said = String::from_utf8_lossy(&said);
    assert!(output.status.success(), "{said}");
    assert!(said.contains("1 passed"), "{said}");
}

#[test]
#[ignore = "launched in its own process with its own directories by the test above"]
fn embedded_child() {
    let root = std::path::PathBuf::from(std::env::var_os(ROOT).expect("the parent's directory"));
    let resident = resident(&root);
    let persona = owner().persona_id();
    os_kek::install_memory_os_kek(&resident.shared_root);
    ensure_wallet_state(&resident.shared_root, owner(), "Synthetic player").unwrap();
    guest::install(&resident.shared_root, persona);
    let data = root.join("data");
    let open = |resident| super::super::try_open_store(&data, None, resident).unwrap();

    let first = embed(&resident, persona).unwrap();
    let old = {
        let identity = super::super::connect(None, Some(&resident)).unwrap();
        let owner = super::super::owner_for_provider(&identity);
        let directory = super::super::persona_directory(&data, &owner);
        std::fs::create_dir_all(&directory).unwrap();
        for name in ["owner", "session", "settings"] {
            std::fs::write(directory.join(name), format!("an old {name}")).unwrap();
        }
        directory
    };
    let before = files(&old);

    let store = open(Some(&resident));
    assert!(store.storage.try_load().unwrap().is_none(), "a fresh start");
    let mut practice = PersistedSession {
        root_idx: 3,
        ..Default::default()
    };
    practice.retained_sets.save_snapshot(&practice.set, "Kept");
    let checkpoint = practice.clone().into_local_checkpoint().unwrap();
    store.storage.try_save(&checkpoint).unwrap();
    let synced = |path: &std::path::PathBuf| path.ends_with("causal.redb");
    let mut local = store
        .binding
        .as_ref()
        .unwrap()
        .project_library(Arc::new(|| {}))
        .expect("device-only music offers local media");
    assert!(local.list().unwrap().is_empty());
    drop(local);
    assert!(!files(&resident.shared_root).keys().any(synced));
    let settings = AppSettings::default().into_local_checkpoint().unwrap();
    store.storage.try_save_settings(&settings).unwrap();
    drop(store);
    drop(first);

    turn_sync_on();
    let second = embed(&resident, persona).unwrap();
    let meres = files(&resident.shared_root);
    assert!(meres.keys().any(synced), "the practice did not move over");
    let store = open(Some(&resident));
    let mut recordings = store
        .binding
        .as_ref()
        .unwrap()
        .project_library(Arc::new(|| {}))
        .unwrap();
    assert!(recordings.list().unwrap().is_empty());
    let mut recorder = hocket_recorder::Recorder::default();
    recorder
        .append_imported_audio(recorder.session.tracks[0].id, &[0.25; 64], 48_000, 1)
        .unwrap();
    let project = music_records::projects::Project {
        title: music_records::projects::Title {
            name: "First take".into(),
            named_at_ms: 1,
        },
        bundle: recorder.project_bundle(),
    };
    let id = recorder.session.id;
    recordings
        .open(id, "First take")
        .unwrap()
        .keep(&Default::default(), &project, &recorder.store)
        .unwrap();
    drop(recordings);
    let mut recordings = store
        .binding
        .as_ref()
        .unwrap()
        .project_library(Arc::new(|| {}))
        .unwrap();
    assert_eq!(recordings.list().unwrap()[0].id, id);
    let (_, title, loaded) = recordings.open(id, "First take").unwrap().fetch().unwrap();
    assert_eq!(title.name, "First take");
    assert_eq!(loaded.bundle, project.bundle);
    assert!(loaded.missing_media.is_empty());
    drop(recordings);
    let text = store.storage.try_load().unwrap().unwrap();
    let plain = SessionStore::new(MemoryBackend::new());
    plain.try_save(&checkpoint).unwrap();
    assert_eq!(Some(&text), plain.try_load().unwrap().as_ref());
    plain.try_save_settings(&settings).unwrap();
    assert_eq!(store.storage.load_settings(), plain.load_settings());
    let opened = decode_session(&text).unwrap().session;
    assert_eq!(opened.retained_sets.entries[0].name, "Kept");
    assert_eq!(files(&old), before);

    crate::arrangement_tool::live::tests::over_resident(&resident.endpoint);
    let active = store.binding.as_ref().unwrap();
    let personal = domain_store::choices::Location::personal(persona);
    assert_eq!(active.workspace().unwrap(), Some(personal));
    active.remember().unwrap();
    let mut missing = personal;
    missing.home.0 = "c8010912-50c6-47ef-b95e-75e52fff55de".parse().unwrap();
    assert!(active.reopen(missing).is_err());
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let home = rt.block_on(async {
        let mut client = domain_store::client::Client::connect(
            &resident.endpoint,
            AppId::new(CUSTODY_APP),
            app_declaration(),
        )
        .await
        .unwrap();
        let home = client
            .create_local("Another practice".into())
            .await
            .unwrap();
        client.close().await.unwrap();
        home
    });
    let location = domain_store::choices::Location { persona, home };
    mounted_library(
        &resident.endpoint,
        personal,
        practice.working_sets.active_id,
    );
    let next = active.reopen(location).unwrap();
    let incoming = next.binding.as_ref().unwrap();
    assert_ne!(incoming.directory(), active.directory());
    assert!(next.storage.try_load().unwrap().is_none());
    assert_eq!(
        open(Some(&resident))
            .binding
            .as_ref()
            .unwrap()
            .workspace()
            .unwrap(),
        Some(personal)
    );
    incoming.remember().unwrap();
    assert_eq!(
        open(Some(&resident))
            .binding
            .as_ref()
            .unwrap()
            .workspace()
            .unwrap(),
        Some(location)
    );
    active.remember().unwrap();
    assert_eq!(store.storage.try_load().unwrap().unwrap(), text);
    drop(next);

    // A second source is intentionally device-only. Its older recorder
    // stores the take and marked WAV outside its music journal. Unlike
    // the complete practice above, its history must stay on this device.
    let legacy = rt.block_on(async {
        let mut client = domain_store::client::Client::connect(
            &resident.endpoint,
            AppId::new(CUSTODY_APP),
            app_declaration(),
        )
        .await
        .unwrap();
        let home = client.create_local("On this device".into()).await.unwrap();
        client.close().await.unwrap();
        Location { persona, home }
    });
    let device = active.reopen(legacy).unwrap();
    let namespace = format!("{:032x}", 1);
    let (digest, frames) = device
        .storage
        .try_write_capture(&namespace, 8_000, &vec![0.125; 16_000])
        .unwrap();
    use woodshed_core::loop_capture::{
        CAPTURE_VERSION, LoopCaptureCodec, LoopCaptureRef, PER_BEAT_CLOCK,
    };
    let mut old_session = PersistedSession::default();
    let (arrangement, wav) = crate::storage::imports::tests::recording();
    let original_hash = device.storage.try_write_practice_wav(&wav).unwrap();
    assert_eq!(
        original_hash,
        arrangement.wav_phrase.as_ref().unwrap().wav_blake3
    );
    old_session
        .retained_sets
        .save_snapshot(&arrangement, "Kept");
    let original_saved = old_session.retained_sets.entries[0].id;
    old_session
        .set
        .copy_instructions_from(&crate::storage::imports::tests::score())
        .unwrap();
    old_session.loop_captures.version = CAPTURE_VERSION;
    old_session.loop_captures.namespace = Some(namespace);
    old_session.loop_captures.takes.push(LoopCaptureRef {
        id: woodshed_core::loop_plan::LoopSegmentId {
            set: old_session.working_sets.active_id,
            card: old_session.set.cards[0].id,
        },
        bpm: 120.0,
        beats: 4,
        bars: 1,
        sample_rate: 8_000,
        frames,
        digest,
        codec: LoopCaptureCodec::RawF32V1,
        clock: Some(PER_BEAT_CLOCK.into()),
        seconds: None,
    });
    let original = old_session.loop_captures.takes[0].id;
    device
        .storage
        .try_save(&old_session.into_local_checkpoint().unwrap())
        .unwrap();
    let original_bytes = device.storage.try_load().unwrap().unwrap();
    crate::storage::imports::tests::over_resident(&data, &resident, legacy, location);
    assert_eq!(device.storage.try_load().unwrap().unwrap(), original_bytes);
    drop(device);
    let pair = domain_store::imports::Pair {
        source: personal,
        destination: location,
        widening: false,
    };
    let mut owner = hocket_host::shared::imports::owner(
        resident.endpoint.clone(),
        CUSTODY_APP,
        app_declaration(),
    );
    use domain_store::imports::Owner as _;
    let catalog = owner.catalog(pair).unwrap();
    assert_eq!(catalog.len(), 1);
    assert_eq!(catalog[0].key, id.to_string());
    let preview = owner.plan(pair, &catalog[0].key, &[]).unwrap();
    let confirmed = owner.install(pair, &preview, Arc::new(|| Ok(()))).unwrap();
    assert_ne!(confirmed.node, preview.source_node);
    let reopened = active.reopen(location).unwrap();
    let mut projects = reopened
        .binding
        .as_ref()
        .unwrap()
        .project_library(Arc::new(|| {}))
        .unwrap();
    let catalog = projects.list().unwrap();
    assert_eq!(catalog.len(), 1);
    let imported = catalog[0].id;
    assert_eq!(confirmed.key, imported.to_string());
    let (_, title, loaded) = projects
        .open(imported, "First take")
        .unwrap()
        .fetch()
        .unwrap();
    assert_eq!(title.name, "First take");
    assert_ne!(loaded.bundle.session.id, id);
    assert_eq!(loaded.bundle.history.nodes.len(), 1);
    assert!(loaded.missing_media.is_empty());
    assert_eq!(loaded.bundle.session.phrases.len(), 1);
    drop(projects);
    let copied = decode_session(&reopened.storage.try_load().unwrap().unwrap())
        .unwrap()
        .session;
    assert_eq!(copied.retained_sets.entries.len(), 1);
    assert!(copied.loop_captures.takes.is_empty());
    assert_eq!(copied.working_sets.inactive.len(), 1);
    let inactive = &copied.working_sets.inactive[0];
    assert_ne!(inactive.id, original.set);
    assert_ne!(inactive.set.cards[0].id, original.card);
    assert!(copied.recorder_links.active.is_empty());
    assert_eq!(copied.recorder_links.links.len(), 1);
    let link = &copied.recorder_links.links[0];
    assert_eq!(link.id.set, inactive.id);
    assert_eq!(link.id.card, inactive.set.cards[0].id);
    let kept = &copied.retained_sets.entries[0];
    assert_ne!(kept.id, original_saved);
    let phrase = kept.set.wav_phrase.as_ref().unwrap();
    assert!(phrase.region_only);
    assert_ne!(phrase.wav_blake3, original_hash);
    let marked = reopened
        .storage
        .try_read_wav_region(&phrase.wav_blake3, phrase.wav_bytes)
        .unwrap();
    assert_eq!(hound::WavReader::new(&marked[..]).unwrap().duration(), 240);
    woodshed_core::saved_arrangements::saved_arrangement_stage(&kept.set).unwrap();
    assert_eq!(store.storage.try_load().unwrap().unwrap(), text);
    drop(reopened);

    guest::a_broken_practice_is_refused(&resident);
    let stranger = PersonaId::for_master(&[9; 32]);
    let refused = Attached::open(&music(), resident.endpoint.clone(), Some(stranger), None).err();
    assert!(refused.unwrap().contains("another persona"));
    drop(store);
    drop(second);
    assert!(Attached::open(&music(), resident.endpoint.clone(), Some(persona), None).is_err());
}

fn mounted_library(endpoint: &str, active: Location, id: woodshedding::identity::WorkingSetId) {
    use std::time::{Duration, Instant};
    use taproot::Selector;
    let mut panel = domain_store::places::Panel::default();
    let focus = music_records::practice::working_node(id).expect("a durable working Set");
    panel.open(
        CUSTODY_APP,
        app_declaration(),
        endpoint.to_owned(),
        WORKSPACE,
        Some(active),
        Some(focus),
    );
    let until = Instant::now() + Duration::from_secs(20);
    while !panel.poll() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(15));
    }
    assert!(panel.model().choices.len() >= 2, "{:?}", panel.model());
    let memory = Box::new(MemoryBackend::default()) as crate::storage::HostBackend;
    let (_, mut h) = crate::tests::save_close_harness(SessionStore::new(memory));
    h.update(|ui| {
        ui.places.enabled = true;
        ui.places.panel = panel.model().clone();
    });
    h.layout_at(1300.0, 900.0);
    h.with_dom(|dom| {
        assert_eq!(
            taproot::matching_classes(dom, &Selector::class("mere-places")).len(),
            1
        )
    });
    if let Some(dir) = std::env::var_os("MUSIC_PLACES_CAPTURES") {
        let capture = h.capture_portable().unwrap();
        std::fs::write(
            Path::new(&dir).join("woodshed.postcard"),
            postcard::to_allocvec(&capture).unwrap(),
        )
        .unwrap();
    }
}
