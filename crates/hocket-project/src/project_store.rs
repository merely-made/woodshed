use std::collections::{BTreeMap, BTreeSet};

use hocket_model::{MediaRef, PersistenceError, ProjectBundle};
use muniment::{Backend, StoreError, WriteOp};

use crate::media::{InMemoryStore, MediaBuffer, MediaStore, hash_buffer};

pub const MANIFEST_KEY: &str = "manifest.cbor";
const MEDIA_PREFIX: &str = "media/";
const META_KEY: &str = "meta.json";

pub struct ProjectStore<B> {
    backend: B,
}

#[derive(Clone, Debug)]
pub struct LoadedProject {
    pub bundle: ProjectBundle,
    pub media: InMemoryStore,
    pub missing_media: BTreeSet<MediaRef>,
    pub unreadable_media: BTreeSet<MediaRef>,
}

impl LoadedProject {
    pub fn unavailable_media(&self) -> BTreeSet<MediaRef> {
        self.missing_media
            .union(&self.unreadable_media)
            .copied()
            .collect()
    }
}

#[derive(Debug)]
pub enum ProjectStoreError {
    Store(StoreError),
    Manifest(PersistenceError),
    MissingManifest,
    MissingMedia(BTreeSet<MediaRef>),
    InvalidMedia {
        reference: MediaRef,
        reason: &'static str,
    },
    MediaEncode(String),
    MediaHashMismatch {
        expected: MediaRef,
        actual: MediaRef,
    },
}

impl std::fmt::Display for ProjectStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Store(error) => write!(f, "storage failed: {error}"),
            Self::Manifest(error) => write!(f, "project manifest failed: {error}"),
            Self::MissingManifest => f.write_str("project manifest is missing"),
            Self::MissingMedia(references) => {
                write!(
                    f,
                    "project save is missing {} media blob(s)",
                    references.len()
                )
            },
            Self::InvalidMedia { reference, reason } => {
                write!(f, "media {reference} is invalid: {reason}")
            },
            Self::MediaEncode(error) => write!(f, "media encoding failed: {error}"),
            Self::MediaHashMismatch { expected, actual } => {
                write!(
                    f,
                    "media hash mismatch: expected {expected}, found {actual}"
                )
            },
        }
    }
}

impl std::error::Error for ProjectStoreError {}

impl From<StoreError> for ProjectStoreError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl From<PersistenceError> for ProjectStoreError {
    fn from(error: PersistenceError) -> Self {
        Self::Manifest(error)
    }
}

impl<B: Backend> ProjectStore<B> {
    pub fn new(backend: B) -> Self {
        Self { backend }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub async fn save(
        &self,
        bundle: &ProjectBundle,
        media: &impl MediaStore,
    ) -> Result<(), ProjectStoreError> {
        self.save_with_unavailable(bundle, media, &BTreeSet::new())
            .await
    }

    /// Keep references to audio that was missing or unreadable at load time.
    /// Any other missing recording still prevents the entire write.
    pub async fn save_with_unavailable(
        &self,
        bundle: &ProjectBundle,
        media: &impl MediaStore,
        allowed_missing: &BTreeSet<MediaRef>,
    ) -> Result<(), ProjectStoreError> {
        let writes = self
            .plan_save(bundle, media, &BTreeMap::new(), allowed_missing)
            .await?;
        self.backend.apply(&writes).await?;
        Ok(())
    }

    pub async fn plan_save(
        &self,
        bundle: &ProjectBundle,
        media: &impl MediaStore,
        pre_encoded: &BTreeMap<MediaRef, Vec<u8>>,
        allowed_missing: &BTreeSet<MediaRef>,
    ) -> Result<Vec<WriteOp>, ProjectStoreError> {
        bundle.validate()?;
        let references = referenced_media(bundle);
        let missing: BTreeSet<MediaRef> = references
            .iter()
            .filter(|reference| {
                media.get(reference).is_none() && !allowed_missing.contains(reference)
            })
            .copied()
            .collect();
        if !missing.is_empty() {
            return Err(ProjectStoreError::MissingMedia(missing));
        }

        let wanted_keys: BTreeSet<String> = references
            .iter()
            .map(|reference| media_key(*reference))
            .collect();
        let existing: BTreeSet<String> =
            self.backend.list(MEDIA_PREFIX).await?.into_iter().collect();

        let mut writes = Vec::with_capacity(references.len() + 2);
        for reference in &references {
            let reference = *reference;
            let key = media_key(reference);
            if existing.contains(&key) {
                continue;
            }
            let Some(buffer) = media.get(&reference) else {
                continue;
            };
            let value = match pre_encoded.get(&reference) {
                Some(bytes) => bytes.clone(),
                None => {
                    let actual = hash_buffer(&buffer.samples, buffer.sample_rate);
                    if actual != reference {
                        return Err(ProjectStoreError::MediaHashMismatch {
                            expected: reference,
                            actual,
                        });
                    }
                    encode_media(buffer)?
                },
            };
            writes.push(WriteOp::Put { key, value });
        }

        for existing_key in existing {
            if !wanted_keys.contains(&existing_key) {
                writes.push(WriteOp::Delete { key: existing_key });
            }
        }

        writes.push(WriteOp::Put {
            key: META_KEY.to_string(),
            value: meta_json(),
        });
        writes.push(WriteOp::Put {
            key: MANIFEST_KEY.to_string(),
            value: bundle.to_bytes()?,
        });
        Ok(writes)
    }

    pub async fn repair_media(
        &self,
        media: &impl MediaStore,
        bundle: &ProjectBundle,
    ) -> Result<usize, ProjectStoreError> {
        let mut writes = Vec::new();
        for reference in referenced_media(bundle) {
            let Some(buffer) = media.get(&reference) else {
                continue;
            };
            let key = media_key(reference);
            let good = match self.backend.get(&key).await? {
                Some(existing) => decode_media(reference, &existing)
                    .map(|stored| hash_buffer(&stored.samples, stored.sample_rate) == reference)
                    .unwrap_or(false),
                None => false,
            };
            if !good {
                writes.push(WriteOp::Put {
                    key,
                    value: encode_media(buffer)?,
                });
            }
        }
        let repaired = writes.len();
        if repaired > 0 {
            self.backend.apply(&writes).await?;
        }
        Ok(repaired)
    }

    pub async fn load(&self) -> Result<LoadedProject, ProjectStoreError> {
        let bytes = self
            .backend
            .get(MANIFEST_KEY)
            .await?
            .ok_or(ProjectStoreError::MissingManifest)?;
        let bundle = ProjectBundle::from_bytes(&bytes)?;
        let mut media = InMemoryStore::new();
        let mut missing_media = BTreeSet::new();
        let mut unreadable_media = BTreeSet::new();

        for reference in referenced_media(&bundle) {
            let Some(bytes) = self.backend.get(&media_key(reference)).await? else {
                missing_media.insert(reference);
                continue;
            };
            let Ok(buffer) = decode_media(reference, &bytes) else {
                unreadable_media.insert(reference);
                continue;
            };
            if hash_buffer(&buffer.samples, buffer.sample_rate) != reference {
                unreadable_media.insert(reference);
                continue;
            }
            media.put(&buffer.samples, buffer.sample_rate);
        }

        Ok(LoadedProject {
            bundle,
            media,
            missing_media,
            unreadable_media,
        })
    }
}

fn referenced_media(bundle: &ProjectBundle) -> BTreeSet<MediaRef> {
    bundle
        .session
        .phrases
        .values()
        .map(|phrase| phrase.media)
        .collect()
}

fn meta_json() -> Vec<u8> {
    format!(
        "{{\n  \"format\": \"hocket-project\",\n  \"manifest_format\": {},\n  \"generator\": \"hocket-engine {}\"\n}}\n",
        ProjectBundle::FORMAT_VERSION,
        env!("CARGO_PKG_VERSION"),
    )
    .into_bytes()
}

fn media_key(reference: MediaRef) -> String {
    let mut key = String::with_capacity(MEDIA_PREFIX.len() + 64 + 4);
    key.push_str(MEDIA_PREFIX);
    for byte in reference.0 {
        use std::fmt::Write as _;
        write!(&mut key, "{byte:02x}").expect("writing to a string cannot fail");
    }
    key.push_str(".wv");
    key
}

fn encode_media(buffer: &MediaBuffer) -> Result<Vec<u8>, ProjectStoreError> {
    encode_samples(&buffer.samples, buffer.sample_rate)
}

fn encode_samples(samples: &[f32], sample_rate: u32) -> Result<Vec<u8>, ProjectStoreError> {
    wavicle::encode_float(1, sample_rate, samples)
        .map_err(|error| ProjectStoreError::MediaEncode(error.to_string()))
}

pub fn encode_media_buffer(
    samples: &[f32],
    sample_rate: u32,
) -> Result<(MediaRef, Vec<u8>), ProjectStoreError> {
    Ok((
        hash_buffer(samples, sample_rate),
        encode_samples(samples, sample_rate)?,
    ))
}

pub fn decode_media_buffer(
    reference: MediaRef,
    bytes: &[u8],
) -> Result<MediaBuffer, ProjectStoreError> {
    let buffer = decode_media(reference, bytes)?;
    let actual = hash_buffer(&buffer.samples, buffer.sample_rate);
    if actual != reference {
        return Err(ProjectStoreError::MediaHashMismatch {
            expected: reference,
            actual,
        });
    }
    Ok(buffer)
}

fn decode_media(reference: MediaRef, bytes: &[u8]) -> Result<MediaBuffer, ProjectStoreError> {
    let decoded = wavicle::decode_stream(bytes).map_err(|_| ProjectStoreError::InvalidMedia {
        reference,
        reason: "unreadable WavPack",
    })?;
    if decoded.channels != 1 || !decoded.is_float {
        return Err(ProjectStoreError::InvalidMedia {
            reference,
            reason: "expected mono 32-bit float media",
        });
    }
    let samples = decoded
        .samples
        .iter()
        .map(|&s| f32::from_bits(s as u32))
        .collect();
    Ok(MediaBuffer {
        samples,
        sample_rate: decoded.sample_rate,
    })
}

#[cfg(test)]
mod tests;
