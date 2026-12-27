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
fn a_practice_lives_in_the_music_mere_and_the_old_store_is_untouched() {
    let root = tempfile::tempdir().unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact", "--nocapture"])
        .arg("storage::attached::tests::embedded_child")
        .env(ROOT, root.path())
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
    let refusal = store
        .binding
        .as_ref()
        .unwrap()
        .project_library(Arc::new(|| {}))
        .err()
        .expect("the plain store has no audio bodies");
    assert!(refusal.contains("cannot store audio"), "{refusal}");
    let settings = AppSettings::default().into_local_checkpoint().unwrap();
    store.storage.try_save_settings(&settings).unwrap();
    drop(store);
    drop(first);

    turn_sync_on();
    let second = embed(&resident, persona).unwrap();
    let meres = files(&resident.shared_root);
    let synced = |path: &std::path::PathBuf| path.ends_with("causal.redb");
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

    guest::a_broken_practice_is_refused(&resident);
    let stranger = PersonaId::for_master(&[9; 32]);
    let refused = Attached::open(&music(), resident.endpoint.clone(), Some(stranger), None).err();
    assert!(refused.unwrap().contains("another persona"));
    drop(store);
    drop(second);
    assert!(Attached::open(&music(), resident.endpoint.clone(), Some(persona), None).is_err());
}
