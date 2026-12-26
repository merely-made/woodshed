use std::path::{Path, PathBuf};

use castellan_client::custody_identity::CustodyIdentity;
use insigne::DerivedKeyAttestation;
use personae::{Ed25519Keypair, Ed25519PublicKey, IdentityError, IdentityProvider, ProfileId};

pub(crate) const CUSTODY_APP: &str = "hocket";

#[path = "identity/declaration.rs"]
mod declaration;
pub(crate) use declaration::app_declaration;

const MARKER: &str = "custody-profile.json";

const LEGACY_ROOT: &str = "personae/auto-unlock-root.json";

#[derive(serde::Deserialize)]
struct CustodyNote {
    profile: String,
    public_key: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdentityHome {
    Family { profile: String, protection: String },
    Apart {
        profile: String,
        family_profile: String,
    },
}

impl IdentityHome {
    pub fn summary(&self) -> String {
        match self {
            Self::Family { profile, .. } => {
                format!("Persona {profile}, shared across your Merely apps.")
            }
            Self::Apart { family_profile, .. } => format!(
                "Hocket's own identity. Your persona {family_profile} is a different key, and moving to it would change the contact token you have already shared."
            ),
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct FamilyConsent {
    profile: String,
    public_key: String,
}

fn consent_path(data_root: &Path) -> PathBuf {
    data_root.join("family-persona.json")
}

fn load_consent(data_root: &Path) -> Option<FamilyConsent> {
    let bytes = std::fs::read(consent_path(data_root)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn save_consent(data_root: &Path, consent: &FamilyConsent) -> Result<(), IdentityError> {
    let path = consent_path(data_root);
    let write = || -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(consent).unwrap_or_default())?;
        std::fs::rename(tmp, &path)
    };
    write().map_err(|error| IdentityError::Backend(format!("record family persona: {error}")))
}

fn load_note(data_root: &Path) -> Option<CustodyNote> {
    let bytes = std::fs::read(data_root.join(MARKER)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn pending(reason: impl std::fmt::Display) -> IdentityError {
    IdentityError::Backend(format!("identity pending: {reason}"))
}

fn admit_family_offer(
    data_root: &Path,
    current_home: &IdentityHome,
    staged_profile: &str,
    staged_key: &str,
    staged_losing_token: &str,
    actual_profile: &str,
    actual_key: &str,
    actual_losing_token: &str,
    protection: String,
) -> Result<IdentityHome, IdentityError> {
    let IdentityHome::Apart { family_profile, .. } = current_home else {
        return Err(IdentityError::Backend(
            "this identity is already the family persona".into(),
        ));
    };
    if family_profile != staged_profile
        || staged_profile != actual_profile
        || staged_key != actual_key
        || staged_losing_token != actual_losing_token
    {
        return Err(IdentityError::Backend(
            "persona identity changed since the offer; offer it again".into(),
        ));
    }

    save_consent(
        data_root,
        &FamilyConsent {
            profile: actual_profile.to_owned(),
            public_key: actual_key.to_owned(),
        },
    )?;
    Ok(IdentityHome::Family {
        profile: actual_profile.to_owned(),
        protection,
    })
}

pub struct LocalIdentity {
    speaker: Box<dyn IdentityProvider>,
    home: IdentityHome,
    data_root: PathBuf,
}

impl LocalIdentity {
    pub fn open_default() -> Result<Self, IdentityError> {
        let data_root = default_data_root()?;
        adopt_legacy_data_root(&data_root)?;
        Self::open_at(data_root)
    }

    fn open_at(data_root: PathBuf) -> Result<Self, IdentityError> {
        let family = CustodyIdentity::connect_declared_as(CUSTODY_APP, app_declaration(), None)
            .map_err(pending)?;
        let family_profile = family
            .profile()
            .map(|profile| profile.0.clone())
            .unwrap_or_default();
        let protection = family.protection();
        let family_token = encode_contact_token(&family.master_public_key());
        let note = load_note(&data_root);
        let Some(note) = note else {
            if data_root.join(LEGACY_ROOT).is_file() {
                return Err(pending(
                    "djinn has not adopted Hocket's own identity yet; nothing is signed until it does",
                ));
            }
            return Ok(Self {
                speaker: Box::new(family),
                home: IdentityHome::Family {
                    profile: family_profile,
                    protection,
                },
                data_root,
            });
        };
        let joined = load_consent(&data_root)
            .is_some_and(|c| c.profile == family_profile && c.public_key == family_token);
        if note.public_key == family_token || joined {
            return Ok(Self {
                speaker: Box::new(family),
                home: IdentityHome::Family {
                    profile: family_profile,
                    protection,
                },
                data_root,
            });
        }
        let own = CustodyIdentity::connect_declared_as(
            CUSTODY_APP,
            app_declaration(),
            Some(ProfileId(note.profile.clone())),
        )
        .map_err(pending)?;
        if encode_contact_token(&own.master_public_key()) != note.public_key {
            return Err(pending(
                "djinn's note does not match the persona it names; nothing is signed",
            ));
        }
        Ok(Self {
            speaker: Box::new(own),
            home: IdentityHome::Apart {
                profile: note.profile,
                family_profile,
            },
            data_root,
        })
    }

    pub fn family_offer(&self) -> Result<(String, String), IdentityError> {
        let IdentityHome::Apart { family_profile, .. } = &self.home else {
            return Err(IdentityError::Backend(
                "this identity is already the family persona".into(),
            ));
        };
        let family = CustodyIdentity::connect_declared_as(
            CUSTODY_APP,
            app_declaration(),
            Some(ProfileId(family_profile.clone())),
        )
        .map_err(pending)?;
        let actual_profile = family
            .profile()
            .map(|profile| profile.0.clone())
            .unwrap_or_default();
        if actual_profile != *family_profile {
            return Err(IdentityError::Backend(
                "custody returned a different family persona".into(),
            ));
        }
        Ok((
            family_profile.clone(),
            encode_contact_token(&family.master_public_key()),
        ))
    }

    pub fn join_family(
        &mut self,
        profile: &str,
        public_key: &str,
        losing_token: &str,
    ) -> Result<(), IdentityError> {
        if !matches!(self.home, IdentityHome::Apart { .. }) {
            return Err(IdentityError::Backend(
                "this identity is already the family persona".into(),
            ));
        }
        let actual_losing_token = encode_contact_token(&self.speaker.master_public_key());
        let family = CustodyIdentity::connect_declared_as(
            CUSTODY_APP,
            app_declaration(),
            Some(ProfileId(profile.to_owned())),
        )
        .map_err(pending)?;
        let actual_profile = family
            .profile()
            .map(|profile| profile.0.clone())
            .unwrap_or_default();
        let actual_key = encode_contact_token(&family.master_public_key());
        let home = admit_family_offer(
            &self.data_root,
            &self.home,
            profile,
            public_key,
            losing_token,
            &actual_profile,
            &actual_key,
            &actual_losing_token,
            family.protection(),
        )?;
        self.speaker = Box::new(family);
        self.home = home;
        Ok(())
    }

    pub fn family_to_join(&self) -> Option<&str> {
        match &self.home {
            IdentityHome::Apart { family_profile, .. } => Some(family_profile.as_str()),
            IdentityHome::Family { .. } => None,
        }
    }

    pub fn home(&self) -> &IdentityHome {
        &self.home
    }

    pub fn fingerprint(&self) -> String {
        self.speaker
            .master_public_key()
            .to_bytes()
            .iter()
            .take(6)
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    pub fn contact_token(&self) -> String {
        encode_contact_token(&self.speaker.master_public_key())
    }
}

pub fn encode_contact_token(key: &Ed25519PublicKey) -> String {
    key.to_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn parse_contact_token(token: &str) -> Result<Ed25519PublicKey, String> {
    let cleaned: String = token.chars().filter(|c| !c.is_whitespace()).collect();
    if cleaned.len() != 64 {
        return Err(format!(
            "a contact token is 64 hex characters; this is {}",
            cleaned.len()
        ));
    }
    let mut bytes = [0u8; 32];
    for (index, pair) in cleaned.as_bytes().chunks(2).enumerate() {
        let pair = std::str::from_utf8(pair).map_err(|_| "token has invalid text".to_string())?;
        bytes[index] = u8::from_str_radix(pair, 16)
            .map_err(|_| "a contact token must be hexadecimal".to_string())?;
    }
    Ed25519PublicKey::from_bytes(&bytes).map_err(|_| "not a valid identity key".to_string())
}

impl IdentityProvider for LocalIdentity {
    fn master_public_key(&self) -> Ed25519PublicKey {
        self.speaker.master_public_key()
    }

    fn derive_keypair(&self, salt: &[u8]) -> Result<Ed25519Keypair, IdentityError> {
        self.speaker.derive_keypair(salt)
    }

    fn attest_derived_key(&self, salt: &[u8]) -> Result<DerivedKeyAttestation, IdentityError> {
        self.speaker.attest_derived_key(salt)
    }

    fn sign_derived(
        &self,
        salt: &[u8],
        message: &[u8],
    ) -> Result<([u8; 32], [u8; 64]), IdentityError> {
        // Custody signs in place and never exports a derived keypair.
        self.speaker.sign_derived(salt, message)
    }
}

fn default_data_root() -> Result<PathBuf, IdentityError> {
    if let Some(root) = std::env::var_os("LOCALAPPDATA") {
        return Ok(PathBuf::from(root).join("Hocket"));
    }
    if let Some(root) = std::env::var_os("XDG_DATA_HOME") {
        return Ok(PathBuf::from(root).join("hocket"));
    }
    if let Some(home) = std::env::var_os("HOME") {
        return Ok(PathBuf::from(home).join(".local/share/hocket"));
    }
    Err(IdentityError::Backend(
        "could not determine Hocket's local data directory".to_string(),
    ))
}

fn legacy_data_root() -> Option<PathBuf> {
    if let Some(root) = std::env::var_os("LOCALAPPDATA") {
        return Some(PathBuf::from(root).join("Strophe"));
    }
    if let Some(root) = std::env::var_os("XDG_DATA_HOME") {
        return Some(PathBuf::from(root).join("strophe"));
    }
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share/strophe"))
}

fn adopt_legacy_data_root(data_root: &Path) -> Result<(), IdentityError> {
    if data_root.exists() {
        return Ok(());
    }
    let Some(legacy) = legacy_data_root() else {
        return Ok(());
    };
    if !legacy.exists() {
        return Ok(());
    }
    std::fs::rename(&legacy, data_root).map_err(|err| {
        IdentityError::Backend(format!(
            "move pre-rename identity {legacy:?} -> {data_root:?}: {err}"
        ))
    })
}

#[cfg(test)]
mod tests {
    use personae::IdentityProvider;

    use super::*;

    struct SignOnly(personae::InMemoryProvider);
    impl IdentityProvider for SignOnly {
        fn master_public_key(&self) -> Ed25519PublicKey {
            self.0.master_public_key()
        }
        fn derive_keypair(&self, _: &[u8]) -> Result<Ed25519Keypair, IdentityError> {
            Err(IdentityError::DerivationFailed(
                "identity stays in custody".into(),
            ))
        }
        fn attest_derived_key(&self, salt: &[u8]) -> Result<DerivedKeyAttestation, IdentityError> {
            self.0.attest_derived_key(salt)
        }
        fn sign_derived(
            &self,
            salt: &[u8],
            bytes: &[u8],
        ) -> Result<([u8; 32], [u8; 64]), IdentityError> {
            self.0.sign_derived(salt, bytes)
        }
    }

    impl LocalIdentity {
        pub(crate) fn isolated() -> Self {
            Self {
                speaker: Box::new(SignOnly(personae::InMemoryProvider::from_seed([41; 32]))),
                home: IdentityHome::Family {
                    profile: "test".into(),
                    protection: "memory".into(),
                },
                data_root: PathBuf::new(),
            }
        }
    }

    #[test]
    fn contact_token_round_trips_and_rejects_malformed() {
        use personae::InMemoryProvider;
        let key = InMemoryProvider::from_seed([9; 32]).master_public_key();
        let token = encode_contact_token(&key);
        assert_eq!(token.len(), 64);
        assert_eq!(parse_contact_token(&token).unwrap(), key);
        assert_eq!(parse_contact_token(&format!("  {token}\n")).unwrap(), key);
        assert!(parse_contact_token("too short").is_err());
        assert!(parse_contact_token(&"z".repeat(64)).is_err());
    }

    #[test]
    fn every_home_says_which_situation_the_user_is_in() {
        let family = IdentityHome::Family {
            profile: "default".into(),
            protection: "AutoOs".into(),
        };
        assert!(family.summary().contains("default"));
        let apart = IdentityHome::Apart {
            profile: "hocket".into(),
            family_profile: "work".into(),
        };
        assert!(apart.summary().contains("work"));
        assert!(apart.summary().contains("contact token"));
    }

    #[test]
    fn a_pending_identity_names_why() {
        assert!(pending("djinn is not running").to_string().contains("pending"));
    }

    #[test]
    fn family_offer_admission_binds_target_old_key_consent_and_installed_home() {
        let dir = tempfile::tempdir().unwrap();
        let current = IdentityHome::Apart {
            profile: "hocket-own".into(),
            family_profile: "family".into(),
        };
        let consent_path = consent_path(dir.path());
        std::fs::write(&consent_path, b"prior consent bytes").unwrap();

        for (profile, key, losing_key) in [
            ("other-family", "target-key", "old-key"),
            ("family", "rotated-key", "old-key"),
            ("family", "target-key", "replaced-old-key"),
        ] {
            let rejected = admit_family_offer(
                dir.path(), &current, "family", "target-key", "old-key",
                profile, key, losing_key, "unlocked".into(),
            );
            assert!(rejected.is_err(), "changed offer identity must be rejected");
            assert_eq!(std::fs::read(&consent_path).unwrap(), b"prior consent bytes");
            assert_eq!(
                current,
                IdentityHome::Apart {
                    profile: "hocket-own".into(),
                    family_profile: "family".into(),
                },
            );
        }

        let installed = admit_family_offer(
            dir.path(), &current, "family", "target-key", "old-key",
            "family", "target-key", "old-key", "unlocked".into(),
        ).unwrap();
        assert_eq!(
            installed,
            IdentityHome::Family {
                profile: "family".into(),
                protection: "unlocked".into(),
            },
        );
        let saved = load_consent(dir.path()).unwrap();
        assert_eq!(saved.profile, "family");
        assert_eq!(saved.public_key, "target-key");
    }

    #[test]
    fn family_offer_consent_write_failure_keeps_existing_consent() {
        let dir = tempfile::tempdir().unwrap();
        let current = IdentityHome::Apart {
            profile: "hocket-own".into(),
            family_profile: "family".into(),
        };
        let consent_path = consent_path(dir.path());
        std::fs::write(&consent_path, b"prior consent bytes").unwrap();
        std::fs::create_dir(consent_path.with_extension("json.tmp")).unwrap();

        assert!(admit_family_offer(
            dir.path(), &current, "family", "target-key", "old-key",
            "family", "target-key", "old-key", "unlocked".into(),
        ).is_err());
        assert_eq!(std::fs::read(consent_path).unwrap(), b"prior consent bytes");
        assert!(matches!(current, IdentityHome::Apart { .. }));
    }
}

#[cfg(test)]
#[path = "identity/receipts.rs"]
mod dr_c_receipts;

pub(crate) fn protected_data_directories() -> Vec<PathBuf> {
    [default_data_root().ok(), legacy_data_root()]
        .into_iter()
        .flatten()
        .collect()
}

pub(crate) fn protected_appearance_destinations() -> Vec<PathBuf> {
    protected_data_directories()
        .into_iter()
        .flat_map(|root| {
            [
                root.join(MARKER),
                root.join("family-persona.json"),
                root.join(LEGACY_ROOT),
            ]
        })
        .collect()
}
