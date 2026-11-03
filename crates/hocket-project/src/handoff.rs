// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! Portable signed, transport-neutral Hocket session hand-off.
//!
//! A hand-off is a complete immutable snapshot: project manifest plus every
//! referenced media buffer. The envelope addresses that snapshot to a recipient
//! and is signed by a session-scoped key derived through `personae`. The durable
//! sender identity attests that derived key. Murm, Iroh, a file attachment, or
//! an eventual invite flow can carry its CBOR bytes without changing the
//! application protocol; confidentiality remains the carrier's responsibility.
//!
//! The envelope, and the bytes the signature covers, serialize as CBOR via
//! ciborium (the FT8 serialization migration, 2026-07-14). Signing and
//! verification both re-serialize the same `UnsignedHandoff`; CBOR over these
//! `BTreeMap`/`Vec` types is deterministic, so the verifier reconstructs the
//! exact signed bytes.
//!
//! This module deliberately does not merge edits. `hocket-model::History`
//! retains and integrates divergent branches, but it does not yet synthesize a
//! reconciled head for conflicting concurrent edits.

use std::collections::{BTreeMap, BTreeSet};

use hocket_model::{MediaRef, ProjectBundle, SessionId};
use insigne::DerivedKeyAttestation;
use personae::{Ed25519PublicKey, Ed25519Signature, IdentityProvider};
use serde::{Deserialize, Serialize};

use crate::media::{InMemoryStore, MediaBuffer, MediaStore, hash_buffer};

/// A complete received hand-off, ready for a host to stage for review.
#[derive(Clone, Debug)]
pub struct ReceivedHandoff {
    /// Durable identity that authorized the session-scoped signing key.
    pub sender: Ed25519PublicKey,
    pub bundle: ProjectBundle,
    pub media: InMemoryStore,
}

/// Result of explicitly accepting an incoming branch as the active session
/// head. The local branch remains in the integrated history graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchAcceptance {
    pub integrated_nodes: usize,
    pub accepted_head: hocket_model::NodeId,
    pub imported_media: usize,
}

/// Versioned recipient-addressed session transfer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HandoffEnvelope {
    pub format_version: u16,
    pub session_id: SessionId,
    /// Master-certified session-scoped signing key.
    pub sender: DerivedKeyAttestation,
    /// Intended recipient's public key.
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

impl HandoffEnvelope {
    pub const FORMAT_VERSION: u16 = 2;

    /// Build a signed complete snapshot for `recipient`.
    pub fn create(
        bundle: &ProjectBundle,
        media: &impl MediaStore,
        recipient: Ed25519PublicKey,
        identity: &impl IdentityProvider,
    ) -> Result<Self, HandoffError> {
        bundle.validate().map_err(HandoffError::Manifest)?;
        let references = referenced_media(bundle);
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
            bundle: bundle.clone(),
            media: handoff_media,
        };
        let salt = handoff_salt(bundle.session.id);
        let signer = identity.derive_keypair(&salt)?;
        let sender = identity.attest_derived_key(&salt)?;
        if sender.derived() != &signer.public_key().to_bytes() {
            return Err(HandoffError::InvalidSenderAttestation);
        }
        let recipient = recipient.to_bytes();
        let unsigned = UnsignedHandoff {
            format_version: Self::FORMAT_VERSION,
            session_id: bundle.session.id,
            sender: &sender,
            recipient,
            payload: &payload,
        };
        let signature = signer.sign(&cbor_bytes(&unsigned)?).to_bytes().to_vec();
        Ok(Self {
            format_version: Self::FORMAT_VERSION,
            session_id: bundle.session.id,
            sender,
            recipient,
            payload,
            signature,
        })
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, HandoffError> {
        cbor_bytes(self)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, HandoffError> {
        let envelope: Self = ciborium::from_reader(bytes)
            .map_err(|error| HandoffError::Decode(error.to_string()))?;
        if envelope.format_version != Self::FORMAT_VERSION {
            return Err(HandoffError::UnsupportedVersion(envelope.format_version));
        }
        Ok(envelope)
    }

    /// Authenticate the envelope, check its address, and materialize its
    /// complete project snapshot. Address matching is not proof of private-key
    /// possession; the carrier supplies access control and confidentiality.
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

        self.payload.bundle.validate().map_err(HandoffError::Manifest)?;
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
    /// Accept this snapshot's head into a same-session local bundle.
    ///
    /// The operation is transactional in memory: local bundle and media stay
    /// unchanged unless graph integration, checkout, manifest validation, and
    /// media validation all succeed. This chooses the incoming branch as active
    /// but preserves the prior local branch for later checkout; it does not
    /// synthesize a semantic merge of concurrent edits.
    /// Both append-only phrase pools are retained, including captured phrases
    /// on inactive branches. An existing phrase identity cannot change contents.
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
        // Checkout changes active layers, but intentionally never removes
        // captured phrases. Compare against the incoming snapshot with the
        // retained local pool included, rather than requiring it to forget
        // local captures the sender has not seen.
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
        // Incoming captures on retained, inactive branches are not visited by
        // checkout. Admit those immutable phrases only when the incoming pool
        // matches its capture edits. Missing or changed historical phrases must
        // still fail snapshot validation, even when the local pool has them.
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

/// Serialize a value to CBOR. Used for both the on-wire envelope and the exact
/// bytes the signature covers, so signing and verification stay byte-identical.
fn cbor_bytes<T: Serialize>(value: &T) -> Result<Vec<u8>, HandoffError> {
    let mut bytes = Vec::new();
    ciborium::into_writer(value, &mut bytes)
        .map_err(|error| HandoffError::Encode(error.to_string()))?;
    Ok(bytes)
}

/// The text every hand-off session signer's salt begins with; the session id
/// follows it.
pub const HANDOFF_SALT_PREFIX: &str = "hocket/handoff/v2/";

fn handoff_salt(session_id: SessionId) -> Vec<u8> {
    let mut salt = HANDOFF_SALT_PREFIX.as_bytes().to_vec();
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
mod tests {
    use hocket_model::{Edit, History, Layer, Phrase, Session};
    use personae::{IdentityProvider, InMemoryProvider};

    use super::*;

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

    fn corrupt_history(bundle: &mut ProjectBundle, case: &str) {
        let h = &mut bundle.history;
        let head = h.head;
        match case {
            "self cycle" => h.nodes.get_mut(&head).unwrap().parent = Some(head),
            "two node cycle" => {
                let id = hocket_model::NodeId::new();
                h.nodes.insert(id, hocket_model::HistoryNode { id, parent: Some(head),
                    edit: Edit::SetBpm { from: 120.0, to: 90.0 }, timestamp_ms: 4 });
                h.nodes.get_mut(&head).unwrap().parent = Some(id);
            }
            "missing root" => h.root = hocket_model::NodeId::new(),
            "missing head" => h.head = hocket_model::NodeId::new(),
            "invalid root" => h.nodes.get_mut(&h.root).unwrap().parent = Some(head),
            "disconnected" => h.nodes.get_mut(&head).unwrap().parent = None,
            "key mismatch" => h.nodes.get_mut(&head).unwrap().id = hocket_model::NodeId::new(),
            _ => unreachable!(),
        }
    }

    #[test]
    fn malformed_graphs_are_refused_by_create_receive_and_accept_without_mutation() {
        for case in ["self cycle", "two node cycle", "missing root", "missing head",
            "invalid root", "disconnected", "key mismatch"] {
            let sender = InMemoryProvider::from_seed([1; 32]);
            let recipient = InMemoryProvider::from_seed([2; 32]);
            let (mut local, mut local_media, incoming, incoming_media) = divergent_captures();
            let mut envelope = HandoffEnvelope::create(&incoming, &incoming_media,
                recipient.master_public_key(), &sender).unwrap();
            corrupt_history(&mut envelope.payload.bundle, case);
            assert!(matches!(HandoffEnvelope::create(&envelope.payload.bundle, &incoming_media,
                recipient.master_public_key(), &sender), Err(HandoffError::Manifest(_))), "{case}");
            // Sign the malformed payload as an authenticated hostile peer.
            // Admission must fail for topology, after signature verification.
            let unsigned = UnsignedHandoff { format_version: envelope.format_version,
                session_id: envelope.session_id, sender: &envelope.sender,
                recipient: envelope.recipient, payload: &envelope.payload };
            envelope.signature = sender.derive_keypair(&handoff_salt(envelope.session_id)).unwrap()
                .sign(&cbor_bytes(&unsigned).unwrap()).to_bytes().to_vec();
            let decoded = HandoffEnvelope::from_bytes(&envelope.to_bytes().unwrap()).unwrap();
            assert!(matches!(decoded.receive(recipient.master_public_key()),
                Err(HandoffError::Manifest(_))), "{case}");
            // Public ReceivedHandoff construction must not bypass validation.
            let received = ReceivedHandoff { sender: sender.master_public_key(),
                bundle: envelope.payload.bundle, media: incoming_media };
            let before = local.clone();
            let before_media = local_media.clone();
            assert!(matches!(received.accept_branch(&mut local, &mut local_media),
                Err(HandoffError::Manifest(_))), "{case}");
            assert_eq!(local, before, "{case}");
            assert_eq!(local_media.len(), before_media.len(), "{case}");
            for phrase in before.session.phrases.values() {
                assert_eq!(local_media.get(&phrase.media), before_media.get(&phrase.media), "{case}");
            }
        }
    }

    #[test]
    fn acceptance_rejects_malformed_local_graph_without_mutation() {
        let (mut local, mut local_media, incoming, incoming_media) = divergent_captures();
        let received = receive_bundle(&incoming, &incoming_media);
        corrupt_history(&mut local, "self cycle");
        let before = local.clone();
        let before_media = local_media.clone();
        assert!(matches!(received.accept_branch(&mut local, &mut local_media),
            Err(HandoffError::Manifest(_))));
        assert_eq!(local, before);
        assert_eq!(local_media.len(), before_media.len());
        for phrase in before.session.phrases.values() {
            assert_eq!(local_media.get(&phrase.media), before_media.get(&phrase.media));
        }
    }

    #[test]
    fn acceptance_rejects_missing_public_media_without_mutation() {
        let (mut local, mut local_media, incoming, _) = divergent_captures();
        let before = local.clone();
        let before_media = local_media.clone();
        let received = ReceivedHandoff {
            sender: InMemoryProvider::from_seed([1; 32]).master_public_key(),
            bundle: incoming,
            media: InMemoryStore::new(),
        };
        assert!(matches!(received.accept_branch(&mut local, &mut local_media),
            Err(HandoffError::MissingMedia(_))));
        assert_eq!(local, before);
        assert_eq!(local_media.len(), before_media.len());
        for phrase in before.session.phrases.values() {
            assert_eq!(local_media.get(&phrase.media), before_media.get(&phrase.media));
        }
    }

    #[test]
    fn signed_handoff_round_trips_complete_project_media() {
        let sender = InMemoryProvider::from_seed([1; 32]);
        let recipient = InMemoryProvider::from_seed([2; 32]);
        let mut store = InMemoryStore::new();
        let bundle = bundle_with_media(&mut store);

        let envelope =
            HandoffEnvelope::create(&bundle, &store, recipient.master_public_key(), &sender)
                .unwrap();
        let received = HandoffEnvelope::from_bytes(&envelope.to_bytes().unwrap())
            .unwrap()
            .receive(recipient.master_public_key())
            .unwrap();
        assert_eq!(received.bundle, bundle);
        assert_eq!(received.media.len(), 1);
        assert_eq!(received.sender, sender.master_public_key());
    }

    #[test]
    fn handoff_rejects_the_wrong_recipient_and_tampering() {
        let sender = InMemoryProvider::from_seed([1; 32]);
        let recipient = InMemoryProvider::from_seed([2; 32]);
        let other = InMemoryProvider::from_seed([3; 32]);
        let mut store = InMemoryStore::new();
        let bundle = bundle_with_media(&mut store);
        let envelope =
            HandoffEnvelope::create(&bundle, &store, recipient.master_public_key(), &sender)
                .unwrap();
        assert!(matches!(
            envelope.clone().receive(other.master_public_key()),
            Err(HandoffError::RecipientMismatch)
        ));
        let mut tampered = envelope;
        tampered.payload.bundle.session.bpm = 90.0;
        assert!(matches!(
            tampered.receive(recipient.master_public_key()),
            Err(HandoffError::InvalidSignature)
        ));

        let mut wrong_session =
            HandoffEnvelope::create(&bundle, &store, recipient.master_public_key(), &sender)
                .unwrap();
        wrong_session.session_id = SessionId::new();
        assert!(matches!(
            wrong_session.receive(recipient.master_public_key()),
            Err(HandoffError::InvalidSenderAttestation)
        ));
    }

    #[test]
    fn handoff_requires_all_referenced_media() {
        let sender = InMemoryProvider::from_seed([1; 32]);
        let recipient = InMemoryProvider::from_seed([2; 32]);
        let mut complete = InMemoryStore::new();
        let bundle = bundle_with_media(&mut complete);
        assert!(matches!(
            HandoffEnvelope::create(
                &bundle,
                &InMemoryStore::new(),
                recipient.master_public_key(),
                &sender,
            ),
            Err(HandoffError::MissingMedia(_))
        ));
    }

    #[test]
    fn accepting_a_same_root_handoff_retains_the_local_branch() {
        let sender = InMemoryProvider::from_seed([1; 32]);
        let recipient = InMemoryProvider::from_seed([2; 32]);
        let mut local_media = InMemoryStore::new();
        let mut local_bundle = bundle_with_media(&mut local_media);
        let mut remote_bundle = local_bundle.clone();
        let mut remote_media = local_media.clone();
        let remote_head = remote_bundle.history.commit(
            Edit::SetBpm {
                from: remote_bundle.session.bpm,
                to: 90.0,
            },
            &mut remote_bundle.session,
            2,
        );
        let new_media = remote_media.put(&[0.5, -0.5], 48_000);
        let phrase = Phrase::new(new_media, remote_bundle.session.bars_per_phrase, 90.0, 3);
        let layer = Layer::new(phrase.id);
        remote_bundle.history.commit(
            Edit::AppendLayer {
                track_id: remote_bundle.session.tracks[1].id,
                phrase,
                layer,
            },
            &mut remote_bundle.session,
            3,
        );

        let envelope = HandoffEnvelope::create(
            &remote_bundle,
            &remote_media,
            recipient.master_public_key(),
            &sender,
        )
        .unwrap();
        let received = envelope.receive(recipient.master_public_key()).unwrap();
        let report = received
            .accept_branch(&mut local_bundle, &mut local_media)
            .unwrap();

        assert_eq!(report.accepted_head, remote_bundle.history.head);
        assert!(report.integrated_nodes >= 2);
        assert_eq!(report.imported_media, 1);
        assert_eq!(local_bundle.session, remote_bundle.session);
        assert!(local_bundle.history.nodes.contains_key(&remote_head));
        assert_eq!(local_media.len(), 2);
    }

    fn append_capture(
        bundle: &mut ProjectBundle,
        media: &mut InMemoryStore,
        track: usize,
        samples: &[f32],
    ) {
        let reference = media.put(samples, 48_000);
        let phrase = Phrase::new(
            reference,
            bundle.session.bars_per_phrase,
            bundle.session.bpm,
            2,
        );
        let layer = Layer::new(phrase.id);
        bundle.history.commit(
            Edit::AppendLayer {
                track_id: bundle.session.tracks[track].id,
                phrase,
                layer,
            },
            &mut bundle.session,
            2,
        );
    }

    fn divergent_captures() -> (ProjectBundle, InMemoryStore, ProjectBundle, InMemoryStore) {
        let mut local_media = InMemoryStore::new();
        let mut local = bundle_with_media(&mut local_media);
        let mut incoming = local.clone();
        let mut incoming_media = local_media.clone();
        append_capture(&mut local, &mut local_media, 0, &[0.6, -0.2]);
        append_capture(&mut incoming, &mut incoming_media, 1, &[-0.3, 0.8]);
        (local, local_media, incoming, incoming_media)
    }

    fn receive_bundle(bundle: &ProjectBundle, media: &InMemoryStore) -> ReceivedHandoff {
        let sender = InMemoryProvider::from_seed([1; 32]);
        let recipient = InMemoryProvider::from_seed([2; 32]);
        let envelope =
            HandoffEnvelope::create(bundle, media, recipient.master_public_key(), &sender).unwrap();
        HandoffEnvelope::from_bytes(&envelope.to_bytes().unwrap())
            .unwrap()
            .receive(recipient.master_public_key())
            .unwrap()
    }

    #[test]
    fn accepting_divergent_captures_retains_both_pools_and_local_checkout() {
        let (mut local, mut local_media, incoming, incoming_media) = divergent_captures();
        let before = local.clone();
        let before_media = local_media.clone();
        let local_head = local.history.head;
        let report = receive_bundle(&incoming, &incoming_media)
            .accept_branch(&mut local, &mut local_media)
            .unwrap();

        assert_eq!(report.accepted_head, incoming.history.head);
        assert_eq!(report.integrated_nodes, 1);
        assert_eq!(report.imported_media, 1);
        assert_eq!(local.history.head, incoming.history.head);
        assert_eq!(local.session.tracks, incoming.session.tracks);
        assert_eq!(local.session.phrases.len(), 3);
        assert_eq!(local_media.len(), 3);
        for (bundle, media) in [(&before, &before_media), (&incoming, &incoming_media)] {
            for (id, phrase) in &bundle.session.phrases {
                assert_eq!(local.session.phrases.get(id), Some(phrase));
                assert_eq!(local_media.get(&phrase.media), media.get(&phrase.media));
            }
            for (id, node) in &bundle.history.nodes {
                assert_eq!(local.history.nodes.get(id), Some(node));
            }
        }

        local
            .history
            .checkout(local_head, &mut local.session)
            .unwrap();
        assert_eq!(local.history.head, local_head);
        assert_eq!(local.session.tracks, before.session.tracks);
        assert_eq!(local.session.phrases.len(), 3);
        assert_eq!(local_media.len(), 3);
        assert!(local.history.nodes.contains_key(&incoming.history.head));
    }

    #[test]
    fn acceptance_retains_incoming_captures_from_an_inactive_branch() {
        let (mut local, mut local_media, mut incoming, mut incoming_media) = divergent_captures();
        let retained_head = incoming.history.head;
        assert!(incoming.history.undo(&mut incoming.session));
        append_capture(&mut incoming, &mut incoming_media, 2, &[0.1, -0.7]);

        receive_bundle(&incoming, &incoming_media)
            .accept_branch(&mut local, &mut local_media)
            .unwrap();
        assert_eq!(local.session.tracks, incoming.session.tracks);
        assert_eq!(local.session.phrases.len(), 4);
        assert_eq!(local_media.len(), 4);
        local
            .history
            .checkout(retained_head, &mut local.session)
            .unwrap();
        assert_eq!(local.session.tracks[1].layers.len(), 1);
        assert!(local.session.tracks[2].layers.is_empty());
        for phrase in incoming.session.phrases.values() {
            assert_eq!(
                local_media.get(&phrase.media),
                incoming_media.get(&phrase.media)
            );
        }
    }

    #[test]
    fn acceptance_rejects_malformed_snapshots_without_mutation() {
        for case in [
            "changed tempo",
            "missing historical phrase",
            "unrecorded phrase",
        ] {
            let (mut local, mut local_media, mut incoming, mut incoming_media) =
                divergent_captures();
            match case {
                "changed tempo" => incoming.session.bpm += 1.0,
                "missing historical phrase" => {
                    let common = local.session.tracks[0].layers[0].phrase_id;
                    incoming.session.phrases.remove(&common);
                },
                "unrecorded phrase" => {
                    let media = incoming_media.put(&[0.9], 48_000);
                    let phrase = Phrase::new(media, 4, 120.0, 3);
                    incoming.session.phrases.insert(phrase.id, phrase);
                },
                _ => unreachable!(),
            }
            let before = local.clone();
            let before_media = local_media.clone();
            let result = receive_bundle(&incoming, &incoming_media)
                .accept_branch(&mut local, &mut local_media);
            assert!(
                matches!(result, Err(HandoffError::SnapshotMismatch)),
                "{case}: {result:?}"
            );
            assert_eq!(local, before, "{case}");
            assert_eq!(local_media.len(), before_media.len(), "{case}");
            for phrase in before.session.phrases.values() {
                assert_eq!(
                    local_media.get(&phrase.media),
                    before_media.get(&phrase.media),
                    "{case}"
                );
            }
        }
    }

    #[test]
    fn acceptance_rejects_conflicting_phrase_identity_without_mutation() {
        let (mut local, mut local_media, mut incoming, incoming_media) = divergent_captures();
        let common = local.session.tracks[0].layers[0].phrase_id;
        incoming
            .session
            .phrases
            .get_mut(&common)
            .unwrap()
            .captured_at_ms += 1;
        let before = local.clone();
        let before_media = local_media.clone();

        let result =
            receive_bundle(&incoming, &incoming_media).accept_branch(&mut local, &mut local_media);
        assert!(matches!(result, Err(HandoffError::ConflictingPhrase(id)) if id == common));
        assert_eq!(local, before);
        assert_eq!(local_media.len(), before_media.len());
        for phrase in before.session.phrases.values() {
            assert_eq!(
                local_media.get(&phrase.media),
                before_media.get(&phrase.media)
            );
        }
    }
}
