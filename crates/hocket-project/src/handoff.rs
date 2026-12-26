use std::collections::{BTreeMap, BTreeSet};

use hocket_model::{MediaRef, ProjectBundle, SessionId};
use insigne::DerivedKeyAttestation;
use personae::{Ed25519PublicKey, Ed25519Signature, IdentityProvider};
use serde::{Deserialize, Serialize};

use crate::media::{InMemoryStore, MediaBuffer, MediaStore, hash_buffer};

#[derive(Clone, Debug)]
pub struct ReceivedHandoff {
    pub sender: Ed25519PublicKey,
    pub bundle: ProjectBundle,
    pub media: InMemoryStore,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchAcceptance {
    pub integrated_nodes: usize,
    pub accepted_head: hocket_model::NodeId,
    pub imported_media: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HandoffEnvelope {
    pub format_version: u16,
    pub session_id: SessionId,
    pub sender: DerivedKeyAttestation,
    pub recipient: [u8; 32],
    payload: HandoffPayload,
    signature: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct HandoffPayload {
    bundle: ProjectBundle,
    media: BTreeMap<MediaRef, MediaBuffer>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct UnsignedHandoff<'a> {
    format_version: u16,
    session_id: SessionId,
    sender: &'a DerivedKeyAttestation,
    recipient: [u8; 32],
    payload: &'a HandoffPayload,
}

#[derive(Debug)]
pub enum HandoffError {
    Manifest(hocket_model::PersistenceError),
    Encode(String),
    Decode(String),
    Identity(personae::IdentityError),
    UnsupportedVersion(u16),
    RecipientMismatch,
    InvalidSender,
    InvalidSenderAttestation,
    InvalidSignature,
    SessionMismatch,
    SnapshotMismatch,
    ConflictingPhrase(hocket_model::PhraseId),
    History(hocket_model::HistoryError),
    MissingMedia(BTreeSet<MediaRef>),
    MediaHashMismatch {
        expected: MediaRef,
        actual: MediaRef,
    },
}

impl std::fmt::Display for HandoffError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Manifest(error) => write!(f, "handoff manifest failed: {error}"),
            Self::Encode(error) => write!(f, "handoff encoding failed: {error}"),
            Self::Decode(error) => write!(f, "handoff decoding failed: {error}"),
            Self::Identity(error) => write!(f, "handoff identity failed: {error}"),
            Self::UnsupportedVersion(version) => {
                write!(f, "unsupported handoff format version {version}")
            },
            Self::RecipientMismatch => f.write_str("handoff is addressed to another recipient"),
            Self::InvalidSender => f.write_str("handoff sender key is invalid"),
            Self::InvalidSenderAttestation => {
                f.write_str("handoff sender key is not authorized by its durable identity")
            },
            Self::InvalidSignature => f.write_str("handoff signature does not verify"),
            Self::SessionMismatch => f.write_str("handoff belongs to another session"),
            Self::SnapshotMismatch => {
                f.write_str("handoff manifest does not match its history head")
            },
            Self::ConflictingPhrase(id) => {
                write!(f, "handoff phrase {id} conflicts with local data")
            },
            Self::History(error) => write!(f, "handoff history failed: {error}"),
            Self::MissingMedia(references) => {
                write!(f, "handoff is missing {} media blob(s)", references.len())
            },
            Self::MediaHashMismatch { expected, actual } => {
                write!(
                    f,
                    "handoff media hash mismatch: expected {expected}, found {actual}"
                )
            },
        }
    }
}

impl std::error::Error for HandoffError {}

impl From<personae::IdentityError> for HandoffError {
    fn from(error: personae::IdentityError) -> Self {
        Self::Identity(error)
    }
}

impl From<hocket_model::HistoryError> for HandoffError {
    fn from(error: hocket_model::HistoryError) -> Self {
        Self::History(error)
    }
}

/// The signing identity stays with its owner. Only this public attestation
/// travels to the worker, bound to the session being sent.
pub struct HandoffSender {
    session_id: SessionId,
    sender: DerivedKeyAttestation,
}

pub struct PreparedHandoff {
    sender: HandoffSender,
    recipient: [u8; 32],
    payload: HandoffPayload,
    unsigned: Vec<u8>,
}

impl HandoffSender {
    pub fn attest(
        session_id: SessionId,
        identity: &impl IdentityProvider,
    ) -> Result<Self, HandoffError> {
        let sender = identity.attest_derived_key(&handoff_salt(session_id))?;
        Ok(Self { session_id, sender })
    }

    /// Validate and copy the referenced media and encode the exact v3 signing input.
    pub fn prepare(
        self,
        bundle: ProjectBundle,
        media: &impl MediaStore,
        recipient: Ed25519PublicKey,
    ) -> Result<PreparedHandoff, HandoffError> {
        if bundle.session.id != self.session_id {
            return Err(HandoffError::SessionMismatch);
        }
        bundle.validate().map_err(HandoffError::Manifest)?;
        let references = referenced_media(&bundle);
        let missing: BTreeSet<MediaRef> = references
            .iter()
            .filter(|reference| media.get(reference).is_none())
            .copied()
            .collect();
        if !missing.is_empty() {
            return Err(HandoffError::MissingMedia(missing));
        }
        let mut handoff_media = BTreeMap::new();
        for reference in references {
            let buffer = media
                .get(&reference)
                .expect("missing media checked before handoff construction");
            let actual = hash_buffer(&buffer.samples, buffer.sample_rate);
            if actual != reference {
                return Err(HandoffError::MediaHashMismatch {
                    expected: reference,
                    actual,
                });
            }
            handoff_media.insert(reference, buffer.clone());
        }
        let payload = HandoffPayload {
            bundle,
            media: handoff_media,
        };
        let recipient = recipient.to_bytes();
        let unsigned = UnsignedHandoff {
            format_version: HandoffEnvelope::FORMAT_VERSION,
            session_id: self.session_id,
            sender: &self.sender,
            recipient,
            payload: &payload,
        };
        let unsigned = cbor_bytes(&unsigned)?;
        Ok(PreparedHandoff {
            sender: self,
            recipient,
            payload,
            unsigned,
        })
    }
}

impl PreparedHandoff {
    pub fn sign(self, identity: &impl IdentityProvider) -> Result<HandoffEnvelope, HandoffError> {
        let HandoffSender { sender, session_id } = self.sender;
        let (signer, signature) =
            identity.sign_derived(&handoff_salt(session_id), &self.unsigned)?;
        if sender.derived() != &signer {
            return Err(HandoffError::InvalidSenderAttestation);
        }
        Ok(HandoffEnvelope {
            format_version: HandoffEnvelope::FORMAT_VERSION,
            session_id,
            sender,
            recipient: self.recipient,
            payload: self.payload,
            signature: signature.to_vec(),
        })
    }
}

impl HandoffEnvelope {
    pub const FORMAT_VERSION: u16 = 3;

    pub fn create(
        bundle: &ProjectBundle,
        media: &impl MediaStore,
        recipient: Ed25519PublicKey,
        identity: &impl IdentityProvider,
    ) -> Result<Self, HandoffError> {
        HandoffSender::attest(bundle.session.id, identity)?
            .prepare(bundle.clone(), media, recipient)?
            .sign(identity)
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, HandoffError> {
        cbor_bytes(self)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, HandoffError> {
        let envelope: Self = cbor_core::DecodeOptions::new()
            .decode(bytes)
            .map_err(|error| HandoffError::Decode(error.to_string()))?
            .deserialized()
            .map_err(|error| HandoffError::Decode(error.to_string()))?;
        if envelope.format_version != Self::FORMAT_VERSION {
            return Err(HandoffError::UnsupportedVersion(envelope.format_version));
        }
        Ok(envelope)
    }

    pub fn receive(
        self,
        expected_recipient: Ed25519PublicKey,
    ) -> Result<ReceivedHandoff, HandoffError> {
        if self.recipient != expected_recipient.to_bytes() {
            return Err(HandoffError::RecipientMismatch);
        }
        let salt = handoff_salt(self.session_id);
        let checked = self
            .sender
            .check(&salt)
            .map_err(|_| HandoffError::InvalidSenderAttestation)?;
        let sender = Ed25519PublicKey::from_bytes(checked.derived())
            .map_err(|_| HandoffError::InvalidSender)?;
        let sender_identity = Ed25519PublicKey::from_bytes(checked.master())
            .map_err(|_| HandoffError::InvalidSender)?;
        let unsigned = UnsignedHandoff {
            format_version: self.format_version,
            session_id: self.session_id,
            sender: &self.sender,
            recipient: self.recipient,
            payload: &self.payload,
        };
        let signed_bytes = cbor_bytes(&unsigned)?;
        let signature = Ed25519Signature::from_bytes(
            self.signature
                .as_slice()
                .try_into()
                .map_err(|_| HandoffError::InvalidSignature)?,
        );
        if !sender.verify(&signed_bytes, &signature) {
            return Err(HandoffError::InvalidSignature);
        }
        if self.payload.bundle.session.id != self.session_id {
            return Err(HandoffError::InvalidSignature);
        }

        self.payload
            .bundle
            .validate()
            .map_err(HandoffError::Manifest)?;
        let references = referenced_media(&self.payload.bundle);
        let missing: BTreeSet<MediaRef> = references
            .iter()
            .filter(|reference| !self.payload.media.contains_key(reference))
            .copied()
            .collect();
        if !missing.is_empty() {
            return Err(HandoffError::MissingMedia(missing));
        }
        let mut media = InMemoryStore::new();
        for reference in references {
            let buffer = &self.payload.media[&reference];
            let actual = media.put(&buffer.samples, buffer.sample_rate);
            if actual != reference {
                return Err(HandoffError::MediaHashMismatch {
                    expected: reference,
                    actual,
                });
            }
        }
        Ok(ReceivedHandoff {
            sender: sender_identity,
            bundle: self.payload.bundle,
            media,
        })
    }
}

impl ReceivedHandoff {
    pub fn accept_branch(
        self,
        local_bundle: &mut ProjectBundle,
        local_media: &mut InMemoryStore,
    ) -> Result<BranchAcceptance, HandoffError> {
        local_bundle.validate().map_err(HandoffError::Manifest)?;
        self.bundle.validate().map_err(HandoffError::Manifest)?;
        if local_bundle.session.id != self.bundle.session.id {
            return Err(HandoffError::SessionMismatch);
        }
        let mut expected_session = self.bundle.session.clone();
        for (id, phrase) in &local_bundle.session.phrases {
            if let Some(incoming) = expected_session.phrases.get(id) {
                if incoming != phrase {
                    return Err(HandoffError::ConflictingPhrase(*id));
                }
            } else {
                expected_session.phrases.insert(*id, phrase.clone());
            }
        }
        let accepted_head = self.bundle.history.head;
        let mut history = local_bundle.history.clone();
        let integrated_nodes = history.integrate(&self.bundle.history)?;
        let mut session = local_bundle.session.clone();
        history.checkout(accepted_head, &mut session)?;
        for node in self.bundle.history.nodes.values() {
            if let hocket_model::Edit::AppendLayer { phrase, .. } = &node.edit {
                if self.bundle.session.phrases.get(&phrase.id) != Some(phrase) {
                    return Err(HandoffError::SnapshotMismatch);
                }
                if let Some(existing) = session.phrases.get(&phrase.id) {
                    if existing != phrase {
                        return Err(HandoffError::ConflictingPhrase(phrase.id));
                    }
                } else {
                    session.phrases.insert(phrase.id, phrase.clone());
                }
            }
        }
        if session != expected_session {
            return Err(HandoffError::SnapshotMismatch);
        }
        let mut media = local_media.clone();
        let mut imported_media = 0;
        for reference in referenced_media(&self.bundle) {
            let buffer = self
                .media
                .get(&reference)
                .ok_or_else(|| HandoffError::MissingMedia(BTreeSet::from([reference])))?;
            let actual = media.put(&buffer.samples, buffer.sample_rate);
            if actual != reference {
                return Err(HandoffError::MediaHashMismatch {
                    expected: reference,
                    actual,
                });
            }
            if local_media.get(&reference).is_none() {
                imported_media += 1;
            }
        }
        local_bundle.session = session;
        local_bundle.history = history;
        *local_media = media;
        Ok(BranchAcceptance {
            integrated_nodes,
            accepted_head,
            imported_media,
        })
    }
}

fn cbor_bytes<T: Serialize>(value: &T) -> Result<Vec<u8>, HandoffError> {
    cbor_core::Value::serialized(value)
        .map(|value| value.encode())
        .map_err(|error| HandoffError::Encode(error.to_string()))
}

fn handoff_salt(session_id: SessionId) -> Vec<u8> {
    let mut salt = b"hocket/handoff/v3/".to_vec();
    salt.extend_from_slice(session_id.0.as_bytes());
    salt
}

fn referenced_media(bundle: &ProjectBundle) -> BTreeSet<MediaRef> {
    bundle
        .session
        .phrases
        .values()
        .map(|phrase| phrase.media)
        .collect()
}

#[cfg(test)]
mod tests;
