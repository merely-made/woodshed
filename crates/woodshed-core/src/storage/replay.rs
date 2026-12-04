//! Immutable model decision checkpoints. Only the accepted record references a
//! companion, and only the host holding the persona's session store publishes one.
use super::SessionStore;
use crate::suggestions::ReplayRef;
use muniment::Backend;

/// Bound the checkpoint, including the expanded output grammar, prompt and tokens.
pub const MAX_SUGGESTION_REPLAY_BYTES: usize = 16 * 1024 * 1024;

pub fn suggestion_replay_key(digest: &str) -> Result<String, String> {
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("Invalid suggestion replay digest.".into());
    }
    Ok(format!("suggestion-replay/{digest}"))
}

impl<B: Backend> SessionStore<B> {
    pub fn try_read_suggestion_replay(&self, reference: &ReplayRef) -> Result<Vec<u8>, String> {
        let key = suggestion_replay_key(&reference.blake3)?;
        if !(1..=MAX_SUGGESTION_REPLAY_BYTES).contains(&reference.bytes) {
            return Err("Invalid suggestion replay length.".into());
        }
        let bytes = pollster::block_on(self.backend.get(&key))
            .map_err(|e| e.to_string())?
            .ok_or("replay record missing")?;
        if bytes.len() != reference.bytes
            || blake3::hash(&bytes).to_hex().as_str() != reference.blake3
        {
            return Err("Suggestion replay failed its integrity check.".into());
        }
        Ok(bytes)
    }

    /// Publish and read back the companion before accepting the reference.
    pub fn try_write_suggestion_replay(&self, bytes: &[u8]) -> Result<ReplayRef, String> {
        self.writable().map_err(|e| e.to_string())?;
        if !(1..=MAX_SUGGESTION_REPLAY_BYTES).contains(&bytes.len()) {
            return Err("Suggestion replay exceeds its bounded byte budget.".into());
        }
        let reference = ReplayRef::from_bytes(bytes);
        let key = suggestion_replay_key(&reference.blake3)?;
        match pollster::block_on(self.backend.get(&key)).map_err(|e| e.to_string())? {
            Some(existing) if existing == bytes => return Ok(reference),
            Some(_) => return Err("Existing suggestion replay differs from its address.".into()),
            None => {},
        }
        let put = pollster::block_on(self.backend.put(&key, bytes));
        // The immutable native slot may have been published by another writer
        // between the read and put. Identical verified plaintext is sufficient.
        match self.try_read_suggestion_replay(&reference) {
            Ok(stored) if stored == bytes => Ok(reference),
            Ok(_) => Err("Suggestion replay write differs on readback.".into()),
            Err(e) => Err(put.err().map_or(e, |error| error.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sealed_backend::SealedBackend;

    #[test]
    fn suggestions_replay_is_immutable_sealed_and_missing_is_reported() {
        let backend = muniment::MemoryBackend::default();
        let store = SessionStore::new(SealedBackend::new(backend.clone(), [1; 32]));
        let prompt = b"session-private replay";
        let r = store.try_write_suggestion_replay(prompt).unwrap();
        assert_eq!(store.try_read_suggestion_replay(&r).unwrap(), prompt);
        let key = suggestion_replay_key(&r.blake3).unwrap();
        let sealed = pollster::block_on(backend.get(&key)).unwrap().unwrap();
        assert_ne!(&sealed, prompt);
        store.try_write_suggestion_replay(prompt).unwrap();
        assert_eq!(
            pollster::block_on(backend.get(&key)).unwrap().unwrap(),
            sealed
        );
        let wrong = SessionStore::new(SealedBackend::new(backend.clone(), [2; 32]));
        assert!(wrong.try_read_suggestion_replay(&r).is_err());
        pollster::block_on(backend.delete(&key)).unwrap();
        assert_eq!(
            store.try_read_suggestion_replay(&r).unwrap_err(),
            "replay record missing"
        );
    }
}
