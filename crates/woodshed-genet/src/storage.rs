use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use async_trait::async_trait;
use castellan_client::custody::CustodyRefusal;
use castellan_client::custody_client::CustodyClientError;
use castellan_client::custody_identity::CustodyIdentity;
use directories::ProjectDirs;
use muniment::backend::WriteOp;
use muniment::{Backend, MemoryBackend, StoreError};
use ostiary::app_admission::configured_app_endpoint;
use personae::{IdentityProvider, PersonaId, ProfileId};
use serde::{Deserialize, Serialize};
use woodshed_core::loop_capture::{MAX_PCM_BYTES, pcm_key, validate_namespace};
use woodshed_core::sealed_backend::SealedBackend;
use woodshed_core::storage::SessionStore;
use woodshed_views::persona::PracticeSeal;

pub const CUSTODY_APP: &str = "woodshed";

#[path = "storage/declaration.rs"]
mod declaration;
pub use declaration::app_declaration;
mod attached;
mod practice;
use attached::open_requested;
pub(crate) use attached::{WORKSPACE, recover};
use domain_store::{Attached, OtherDevices, Resident};
use practice::PracticeBackend;

pub struct OpenedStore {
    pub storage: SessionStore<HostBackend>,
    pub seal: PracticeSeal,
    pub binding: Option<StoreBinding>,
}

pub type HostBackend = Box<dyn Backend + Send + Sync>;

#[derive(Clone)]
pub struct StoreBinding {
    root: PathBuf,
    directory: PathBuf,
    owner: String,
    authority: BindingAuthority,
    resident: Option<(String, Attached)>,
    others: Option<Arc<dyn OtherDevices>>,
}

#[derive(Clone)]
enum BindingAuthority {
    Custody(Arc<CustodyIdentity>),
    #[cfg(test)]
    Test {
        profile: ProfileId,
    },
}

impl StoreBinding {
    pub(crate) fn is_unlocked(&self) -> bool {
        match &self.authority {
            BindingAuthority::Custody(identity) => !identity.is_locked(),
            #[cfg(test)]
            BindingAuthority::Test { .. } => true,
        }
    }

    pub fn project_library(
        &self,
        wake: armillary::Wake,
    ) -> Result<Box<dyn hocket_host::shared::Library>, String> {
        let (endpoint, attachment) = self
            .resident
            .as_ref()
            .ok_or("This practice store uses file copies only.")?;
        let persona = match &self.authority {
            BindingAuthority::Custody(identity) if !identity.is_locked() => {
                PersonaId::for_master(&identity.master_public_key().to_bytes())
            },
            _ => return Err("Unlock this persona to use Hocket projects.".into()),
        };
        if attachment.location()?.persona != persona {
            return Err("The active music store belongs to another persona.".into());
        }
        hocket_host::shared::library(
            wake,
            CUSTODY_APP,
            app_declaration(),
            hocket_host::shared::Connection::Workspace {
                endpoint: endpoint.clone(),
                attachment: attachment.clone(),
            },
        )
    }

    pub fn others(&self) -> Option<Arc<dyn OtherDevices>> {
        self.others.clone()
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn owner(&self) -> &str {
        &self.owner
    }

    pub fn directory(&self) -> PathBuf {
        self.directory.clone()
    }

    pub fn choose_profile(&self, profile: &ProfileId) -> Result<(), String> {
        match &self.authority {
            BindingAuthority::Custody(identity) => {
                if identity.profile() != Some(profile) {
                    return Err(
                        "The admitted persona differs from the requested family choice.".into(),
                    );
                }
                self.validate_choice_identity(identity, profile)?;
                identity.choose_profile(profile.clone()).map_err(|error| {
                    format!("The family persona choice could not be confirmed ({}). The family choice may already have changed; reopen or retry the selected persona.", pending(error))
                })?;
                self.validate_choice_identity(identity, profile).map_err(|error| {
                    format!("The family persona choice was acknowledged, but its identity could not be confirmed ({error}). The family choice may already have changed; reopen or retry the selected persona.")
                })
            },
            #[cfg(test)]
            BindingAuthority::Test { profile: connected } => {
                if connected == profile {
                    Ok(())
                } else {
                    Err("The admitted persona differs from the requested family choice.".into())
                }
            },
        }
    }

    fn validate_choice_identity(
        &self,
        identity: &CustodyIdentity,
        profile: &ProfileId,
    ) -> Result<(), String> {
        let status = identity.status().map_err(pending)?;
        admit_choice_identity(
            ChoiceIdentity {
                profile: status.profile,
                unlocked: status.lock == dramatis::view::VaultLockView::Unlocked
                    && !identity.is_locked(),
                public_key: status.persona_public_key,
            },
            profile,
            identity.master_public_key().to_bytes(),
            &self.owner,
        )
    }

    pub fn matches_current(&self, profile: &ProfileId) -> Result<bool, String> {
        match &self.authority {
            BindingAuthority::Custody(_) => {
                let identity = connect(Some(profile), None).map_err(pending)?;
                validate_profile(&identity, Some(profile))?;
                Ok(owner_for_provider(&identity) == self.owner)
            },
            #[cfg(test)]
            BindingAuthority::Test { profile: connected } => Ok(connected == profile),
        }
    }

    #[cfg(test)]
    pub fn for_test(root: PathBuf, owner: String, profile: ProfileId) -> Self {
        Self {
            directory: persona_directory(&root, &owner),
            root,
            owner,
            authority: BindingAuthority::Test { profile },
            resident: None,
            others: None,
        }
    }
}

pub fn configured_root() -> Result<PathBuf, String> {
    let obsolete: Vec<_> = ["WOODSHED_STATE", "WOODSHED_SETTINGS"]
        .into_iter()
        .filter(|name| std::env::var_os(name).is_some())
        .collect();
    if !obsolete.is_empty() {
        return Err(format!(
            "{} is no longer supported. Unset the exact-file overrides and set WOODSHED_DATA_DIR to an isolated application directory.",
            obsolete.join(" and ")
        ));
    }
    let root = match std::env::var_os("WOODSHED_DATA_DIR") {
        Some(path) if path.is_empty() => {
            return Err("WOODSHED_DATA_DIR is empty. Set it to an application directory or unset it to use the normal directory.".into());
        },
        Some(path) => PathBuf::from(path),
        None => default_root().ok_or(
            "No application directory is available. Set WOODSHED_DATA_DIR to a writable directory.",
        )?,
    };
    absolute_root(&root)
}

fn default_root() -> Option<PathBuf> {
    ProjectDirs::from("dev", "Woodshed", "Woodshed").map(|dirs| dirs.config_dir().to_path_buf())
}

pub(crate) fn follows_the_persona(root: &Path) -> bool {
    default_root()
        .and_then(|standard| absolute_root(&standard).ok())
        .is_some_and(|standard| standard == root)
}

fn absolute_root(root: &Path) -> Result<PathBuf, String> {
    if root.as_os_str().is_empty() {
        return Err("The Woodshed application directory is empty.".into());
    }
    crate::paths::absolute(root)
        .map_err(|error| format!("Cannot resolve the Woodshed application directory: {error}"))
}

pub fn open_store_as(profile: Option<&ProfileId>) -> OpenedStore {
    match configured_root() {
        Ok(root) => open_store_at(&root, profile),
        Err(reason) => pending_store(reason),
    }
}

pub fn open_store_at(root: &Path, profile: Option<&ProfileId>) -> OpenedStore {
    let resident = absolute_root(root)
        .is_ok_and(|root| follows_the_persona(&root))
        .then(Resident::configured);
    match try_open_store(root, profile, resident.as_ref()) {
        Ok(opened) => opened,
        Err(reason) => pending_store(reason),
    }
}

fn try_open_store(
    root: &Path,
    profile: Option<&ProfileId>,
    resident: Option<&Resident>,
) -> Result<OpenedStore, String> {
    open_requested(root, profile, resident, None)
}

fn open_admitted(
    root: PathBuf,
    profile: Option<&ProfileId>,
    identity: Arc<CustodyIdentity>,
    resident: Option<(String, Attached)>,
) -> Result<OpenedStore, String> {
    let persona = validate_profile(&identity, profile)?;
    let owner = owner_for_provider(identity.as_ref());
    let directory = match &resident {
        Some((_, mere)) => {
            let location = mere.location()?;
            if location.persona != PersonaId::for_master(&identity.master_public_key().to_bytes()) {
                return Err("This music workspace belongs to another persona.".into());
            }
            attached::workspace_directory(&root, &owner, location)
        },
        None => persona_directory(&root, &owner),
    };
    let sealed = SealedBackend::for_provider(FsBackend::at(&directory), identity.as_ref())
        .map_err(|error| format!("djinn released no sealing key for {persona:?}: {error}"))?;
    let backend = Custodied {
        inner: sealed,
        identity: Arc::clone(&identity),
    };
    initialize_owner(&backend, &directory, &owner)?;
    let protection = identity.protection();
    let mut others: Option<Arc<dyn OtherDevices>> = None;
    let backend: HostBackend = match &resident {
        None => Box::new(backend),
        Some((_, mere)) => {
            let kept = PracticeBackend::open(backend, mere.clone())?;
            others = Some(kept.practice());
            Box::new(kept)
        },
    };
    let storage = SessionStore::new(backend);
    let binding = StoreBinding {
        directory,
        root,
        owner,
        authority: BindingAuthority::Custody(identity),
        resident,
        others,
    };
    Ok(OpenedStore {
        storage,
        seal: PracticeSeal::Sealed {
            persona,
            protection,
        },
        binding: Some(binding),
    })
}

pub(crate) fn pending_store(reason: String) -> OpenedStore {
    OpenedStore {
        storage: SessionStore::new(Box::new(PendingBackend::new()) as HostBackend),
        seal: PracticeSeal::Pending { reason },
        binding: None,
    }
}

fn connect(
    profile: Option<&ProfileId>,
    resident: Option<&Resident>,
) -> Result<CustodyIdentity, CustodyClientError> {
    let endpoint = resident.map_or_else(configured_app_endpoint, |held| held.endpoint.clone());
    let (declaration, profile) = (app_declaration(), profile.cloned());
    CustodyIdentity::connect_declared_as_at(&endpoint, CUSTODY_APP, declaration, profile)
}

fn validate_profile(
    identity: &CustodyIdentity,
    selected: Option<&ProfileId>,
) -> Result<String, String> {
    let profile = identity
        .profile()
        .ok_or("djinn opened no canonical persona profile")?;
    if profile.0.trim().is_empty() || profile.0 != profile.0.trim() {
        return Err("djinn opened an empty or non-canonical persona profile".into());
    }
    if selected.is_some_and(|selected| selected != profile) {
        return Err("djinn opened a different persona from the selected profile".into());
    }
    Ok(profile.0.clone())
}

fn owner_for_provider(provider: &dyn IdentityProvider) -> String {
    owner_for_public_key(&provider.master_public_key().to_bytes())
}

fn owner_for_public_key(public_key: &[u8; 32]) -> String {
    blake3::derive_key("woodshed.persona-store.owner.v1", public_key)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

struct ChoiceIdentity {
    profile: Option<ProfileId>,
    unlocked: bool,
    public_key: Option<[u8; 32]>,
}

fn admit_choice_identity(
    current: ChoiceIdentity,
    expected_profile: &ProfileId,
    retained_public_key: [u8; 32],
    retained_owner: &str,
) -> Result<(), String> {
    if !current.unlocked {
        return Err("The vault locked while the persona choice was being confirmed.".into());
    }
    if current.profile.as_ref() != Some(expected_profile) {
        return Err("The current custody profile differs from the admitted persona. Reopen the selected persona.".into());
    }
    let current_public_key = current
        .public_key
        .ok_or("Custody released no public identity for the selected persona.")?;
    if current_public_key != retained_public_key
        || owner_for_public_key(&current_public_key) != retained_owner
    {
        return Err("The selected profile now belongs to a different cryptographic persona. Reopen the selected persona.".into());
    }
    Ok(())
}

fn persona_directory(root: &Path, owner: &str) -> PathBuf {
    root.join("personas").join("v1").join(owner)
}

fn device_directory(root: &Path, owner: &str) -> PathBuf {
    root.join("personas").join("v2").join(owner)
}

const OWNER_VERSION: u32 = 1;
const OWNER_PURPOSE: &str = "woodshed.persona-practice-store";
const MAX_OWNER_FILE_BYTES: usize = 4096;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnerManifest {
    version: u32,
    purpose: String,
    owner: String,
}

fn admit_owner(bytes: &[u8], owner: &str) -> Result<(), String> {
    let manifest: OwnerManifest = serde_json::from_slice(bytes)
        .map_err(|error| format!("The persona-store owner record could not be decoded: {error}"))?;
    if manifest.version != OWNER_VERSION || manifest.purpose != OWNER_PURPOSE {
        return Err("The persona-store owner record has an unsupported version or purpose.".into());
    }
    if manifest.owner != owner {
        return Err(
            "The persona-store owner record belongs to another cryptographic persona.".into(),
        );
    }
    Ok(())
}

fn initialize_owner<B: Backend + Sync>(
    backend: &B,
    directory: &Path,
    owner: &str,
) -> Result<(), String> {
    if let Some(bytes) = pollster::block_on(backend.get("owner")).map_err(|error| {
        format!("The persona-store owner record could not be authenticated: {error}")
    })? {
        return admit_owner(&bytes, owner);
    }
    std::fs::create_dir_all(directory)
        .map_err(|error| format!("Cannot create the persona-store directory: {error}"))?;
    if std::fs::read_dir(directory)
        .map_err(|error| format!("Cannot inspect the persona-store directory: {error}"))?
        .next()
        .transpose()
        .map_err(|error| format!("Cannot inspect the persona-store directory: {error}"))?
        .is_some()
    {
        if let Some(bytes) = pollster::block_on(backend.get("owner")).map_err(|error| {
            format!("The persona-store owner record could not be authenticated: {error}")
        })? {
            return admit_owner(&bytes, owner);
        }
        return Err("The persona-store directory contains files without an authenticated owner record. Choose an empty WOODSHED_DATA_DIR or repair the incomplete store.".into());
    }
    let manifest = serde_json::to_vec(&OwnerManifest {
        version: OWNER_VERSION,
        purpose: OWNER_PURPOSE.into(),
        owner: owner.into(),
    })
    .map_err(|error| format!("Cannot encode the persona-store owner record: {error}"))?;
    let written = pollster::block_on(backend.put("owner", &manifest));
    let readback = pollster::block_on(backend.get("owner")).map_err(|error| {
        format!("The persona-store owner record could not be verified: {error}")
    })?;
    match readback {
        Some(bytes) => admit_owner(&bytes, owner),
        None => Err(format!(
            "The persona-store owner record was not published: {}",
            written.err().map_or_else(
                || "readback found no record".into(),
                |error| error.to_string()
            )
        )),
    }
}

fn pending(error: CustodyClientError) -> String {
    eprintln!("[woodshed] identity pending ({error}); practice is not saved");
    match error {
        CustodyClientError::Refused(CustodyRefusal::Locked) => "the vault is locked".into(),
        CustodyClientError::Absent(_) => "djinn is not running".into(),
        other => format!("djinn refused: {other}"),
    }
}

struct Custodied<B> {
    inner: B,
    identity: Arc<CustodyIdentity>,
}

impl<B> Custodied<B> {
    fn unlocked(&self) -> Result<(), StoreError> {
        match self.identity.is_locked() {
            true => Err(StoreError::Backend(
                "identity pending: the vault locked".into(),
            )),
            false => Ok(()),
        }
    }
}

#[async_trait]
impl<B: Backend + Send + Sync> Backend for Custodied<B> {
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.unlocked()?;
        self.inner.get(key).await
    }

    async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), StoreError> {
        self.unlocked()?;
        self.inner.put(key, bytes).await
    }

    async fn delete(&self, key: &str) -> Result<(), StoreError> {
        self.unlocked()?;
        self.inner.delete(key).await
    }

    async fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        self.unlocked()?;
        self.inner.list(prefix).await
    }

    async fn scan(&self, start: &str, end: &str) -> Result<Vec<String>, StoreError> {
        self.unlocked()?;
        self.inner.scan(start, end).await
    }

    async fn apply(&self, ops: &[WriteOp]) -> Result<(), StoreError> {
        self.unlocked()?;
        self.inner.apply(ops).await
    }
}

struct PendingBackend {
    inner: MemoryBackend,
    said: AtomicBool,
}

impl PendingBackend {
    fn new() -> Self {
        Self {
            inner: MemoryBackend::new(),
            said: AtomicBool::new(false),
        }
    }

    fn dropped(&self) -> Result<(), StoreError> {
        if !self.said.swap(true, Ordering::Relaxed) {
            eprintln!("[woodshed] identity pending: practice is not being saved");
        }
        Err(StoreError::Backend(
            "Identity pending: this session is not being saved.".into(),
        ))
    }
}

#[async_trait]
impl Backend for PendingBackend {
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.inner.get(key).await
    }

    async fn put(&self, _key: &str, _bytes: &[u8]) -> Result<(), StoreError> {
        self.dropped()
    }

    async fn delete(&self, _key: &str) -> Result<(), StoreError> {
        self.dropped()
    }

    async fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        self.inner.list(prefix).await
    }

    async fn scan(&self, start: &str, end: &str) -> Result<Vec<String>, StoreError> {
        self.inner.scan(start, end).await
    }

    async fn apply(&self, _ops: &[WriteOp]) -> Result<(), StoreError> {
        self.dropped()
    }
}

pub struct FsBackend {
    directory: PathBuf,
}

const MAX_CAPTURE_FILE_BYTES: usize = MAX_PCM_BYTES + 40;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
#[path = "storage/capture_tests.rs"]
mod capture_tests;

#[cfg(test)]
#[path = "storage/persona_store_tests.rs"]
mod persona_store_tests;

#[cfg(test)]
#[path = "storage/dr_c_receipts.rs"]
mod dr_c_receipts;

#[path = "storage/filesystem.rs"]
mod filesystem;

use filesystem::atomic_write;
