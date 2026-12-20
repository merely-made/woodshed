use async_trait::async_trait;
use muniment::backend::WriteOp;
use muniment::{Backend, StoreError};
use personae::{IdentityProvider, seal_bytes, unseal_bytes};

use crate::storage::WOODSHED_SEAL_CONTEXT;

pub struct SealedBackend<B> {
    inner: B,
    key: [u8; 32],
    adopt_plaintext: bool,
}

impl<B> SealedBackend<B> {
    pub fn new(inner: B, key: [u8; 32]) -> Self {
        Self {
            inner,
            key,
            adopt_plaintext: false,
        }
    }

    pub fn adopting_plaintext(mut self) -> Self {
        self.adopt_plaintext = true;
        self
    }

    pub fn for_provider(
        inner: B,
        provider: &dyn IdentityProvider,
    ) -> Result<Self, personae::IdentityError> {
        let key = provider.derive_secret(WOODSHED_SEAL_CONTEXT)?;
        Ok(Self::new(inner, *key))
    }

    fn seal(&self, bytes: &[u8]) -> Result<Vec<u8>, StoreError> {
        seal_bytes(&self.key, WOODSHED_SEAL_CONTEXT, bytes)
            .map_err(|error| StoreError::Backend(format!("seal failed: {error}")))
    }
}

#[cfg_attr(not(target_arch = "wasm32"), async_trait)]
#[cfg_attr(target_arch = "wasm32", async_trait(?Send))]
impl<B: Backend + Sync> Backend for SealedBackend<B> {
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let Some(stored) = self.inner.get(key).await? else {
            return Ok(None);
        };
        if let Ok(plain) = unseal_bytes(&self.key, WOODSHED_SEAL_CONTEXT, &stored) {
            return Ok(Some(plain));
        }
        if self.adopt_plaintext && std::str::from_utf8(&stored).is_ok() {
            return Ok(Some(stored));
        }
        Err(StoreError::Backend(
            "Stored bytes could not be unsealed with this persona; original data is retained."
                .into(),
        ))
    }

    async fn put(&self, key: &str, bytes: &[u8]) -> Result<(), StoreError> {
        let sealed = self.seal(bytes)?;
        self.inner.put(key, &sealed).await
    }

    async fn delete(&self, key: &str) -> Result<(), StoreError> {
        self.inner.delete(key).await
    }

    async fn list(&self, prefix: &str) -> Result<Vec<String>, StoreError> {
        self.inner.list(prefix).await
    }

    async fn scan(&self, start: &str, end: &str) -> Result<Vec<String>, StoreError> {
        self.inner.scan(start, end).await
    }

    async fn apply(&self, ops: &[WriteOp]) -> Result<(), StoreError> {
        let mut sealed = Vec::with_capacity(ops.len());
        for op in ops {
            sealed.push(match op {
                WriteOp::Put { key, value } => WriteOp::Put {
                    key: key.clone(),
                    value: self.seal(value)?,
                },
                WriteOp::Delete { key } => WriteOp::Delete { key: key.clone() },
            });
        }
        self.inner.apply(&sealed).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use muniment::MemoryBackend;

    fn backend() -> SealedBackend<MemoryBackend> {
        SealedBackend::new(MemoryBackend::default(), [1u8; 32])
    }

    #[tokio::test]
    async fn what_is_written_reads_back_and_is_not_stored_in_the_clear() {
        let inner = MemoryBackend::default();
        let sealed = SealedBackend::new(inner.clone(), [1u8; 32]);
        sealed.put("session", b"my practice state").await.unwrap();

        assert_eq!(
            sealed.get("session").await.unwrap().as_deref(),
            Some(&b"my practice state"[..])
        );
        let at_rest = inner.get("session").await.unwrap().expect("stored");
        assert!(
            !at_rest.windows(8).any(|w| w == b"practice"),
            "the plaintext must not survive in the store"
        );
    }

    #[tokio::test]
    async fn another_persona_refuses_an_unreadable_session() {
        let inner = MemoryBackend::default();
        SealedBackend::new(inner.clone(), [1u8; 32])
            .put("session", b"mine")
            .await
            .unwrap();

        let theirs = SealedBackend::new(inner, [2u8; 32]);
        assert!(
            theirs.get("session").await.is_err(),
            "a wrong key must not authorize a fresh session overwrite"
        );
    }

    #[tokio::test]
    async fn every_slot_is_sealed_not_just_the_session() {
        let inner = MemoryBackend::default();
        let sealed = SealedBackend::new(inner.clone(), [1u8; 32]);
        sealed.put("settings", b"tuning=drop-d").await.unwrap();
        let at_rest = inner.get("settings").await.unwrap().expect("stored");
        assert!(
            !at_rest.windows(6).any(|w| w == b"drop-d"),
            "settings are sealed too"
        );
    }

    #[tokio::test]
    async fn a_batch_seals_every_put_and_stays_one_unit() {
        let inner = MemoryBackend::default();
        let sealed = SealedBackend::new(inner.clone(), [1u8; 32]);
        sealed
            .apply(&[
                WriteOp::Put {
                    key: "session".into(),
                    value: b"state".to_vec(),
                },
                WriteOp::Put {
                    key: "settings".into(),
                    value: b"prefs".to_vec(),
                },
            ])
            .await
            .unwrap();

        assert_eq!(
            sealed.get("session").await.unwrap().as_deref(),
            Some(&b"state"[..])
        );
        assert_eq!(
            sealed.get("settings").await.unwrap().as_deref(),
            Some(&b"prefs"[..])
        );
        for key in ["session", "settings"] {
            let at_rest = inner.get(key).await.unwrap().expect("stored");
            assert!(at_rest.len() > 5, "sealed bytes carry nonce and tag");
        }
    }

    #[tokio::test]
    async fn a_second_device_with_the_same_persona_reads_what_the_first_sealed() {
        use personae::InMemoryProvider;
        let inner = MemoryBackend::default();
        let seed = [3u8; 32];

        SealedBackend::for_provider(inner.clone(), &InMemoryProvider::from_seed(seed))
            .unwrap()
            .put("session", b"my practice state")
            .await
            .unwrap();

        let device_b =
            SealedBackend::for_provider(inner.clone(), &InMemoryProvider::from_seed(seed)).unwrap();
        assert_eq!(
            device_b.get("session").await.unwrap().as_deref(),
            Some(&b"my practice state"[..])
        );

        let other =
            SealedBackend::for_provider(inner, &InMemoryProvider::from_seed([4u8; 32])).unwrap();
        assert!(other.get("session").await.is_err());
    }

    #[tokio::test]
    async fn a_plaintext_store_is_adopted_and_sealed_on_the_next_write() {
        let inner = MemoryBackend::default();
        inner.put("session", br#"{"tab":"Stage"}"#).await.unwrap();

        let sealed = SealedBackend::new(inner.clone(), [1u8; 32]).adopting_plaintext();
        let read = sealed.get("session").await.unwrap().expect("adopted");
        assert_eq!(read, br#"{"tab":"Stage"}"#);

        sealed.put("session", &read).await.unwrap();
        let at_rest = inner.get("session").await.unwrap().expect("stored");
        assert!(
            !at_rest.windows(5).any(|w| w == b"Stage"),
            "the next write sealed what the migration read"
        );
        assert_eq!(
            sealed.get("session").await.unwrap().as_deref(),
            Some(&read[..])
        );
    }

    #[tokio::test]
    async fn plaintext_is_not_adopted_unless_asked_for() {
        let inner = MemoryBackend::default();
        inner.put("session", br#"{"tab":"Stage"}"#).await.unwrap();
        let strict = SealedBackend::new(inner, [1u8; 32]);
        assert!(
            strict.get("session").await.is_err(),
            "adoption is opt-in, so a strict store refuses unsealed bytes"
        );
    }

    #[tokio::test]
    async fn keys_stay_readable_so_the_store_can_still_find_things() {
        let sealed = backend();
        sealed.put("session", b"x").await.unwrap();
        assert_eq!(sealed.list("").await.unwrap(), vec!["session".to_string()]);
    }
}
