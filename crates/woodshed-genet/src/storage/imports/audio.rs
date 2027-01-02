use super::*;
use crate::storage::{self, Custodied, FsBackend};
use domain_store::imports::Location;
use muniment::Backend;
use music_records::practice::MEDIA;
use personae::{IdentityProvider, PersonaId};
use std::sync::Arc;
use woodshed_core::{
    sealed_backend::SealedBackend,
    storage::{MAX_PRACTICE_WAV_BYTES, SessionStore, practice_wav_key},
};
use woodshedding::rehearsal::WavPhrase;

pub(super) fn device(
    owner: &Practice,
    at: Location,
) -> Result<SessionStore<storage::HostBackend>, String> {
    let (root, resident) = owner
        .device
        .as_ref()
        .ok_or("Open the original sealed practice on this device.")?;
    let identity = storage::connect(None, Some(resident)).map_err(storage::pending)?;
    storage::validate_profile(&identity, None)?;
    if PersonaId::for_master(&identity.master_public_key().to_bytes()) != at.persona {
        return Err("Open the original practice persona before copying.".into());
    }
    let owner = storage::owner_for_provider(&identity);
    let path = attached::workspace_directory(root, &owner, at);
    let backend = Custodied {
        inner: SealedBackend::for_provider(FsBackend::at(path), &identity)
            .map_err(|e| e.to_string())?,
        identity: Arc::new(identity),
    };
    let manifest = pollster::block_on(backend.get("owner"))
        .map_err(|e| e.to_string())?
        .ok_or("The original practice recording is unavailable on this device.")?;
    storage::admit_owner(&manifest, &owner)?;
    Ok(SessionStore::new(Box::new(backend)))
}

fn device_bytes(owner: &Practice, at: Location, phrase: &WavPhrase) -> Result<Vec<u8>, String> {
    let storage = device(owner, at)?;
    if phrase.region_only {
        storage.try_read_wav_region(&phrase.wav_blake3, phrase.wav_bytes)
    } else {
        storage.try_read_practice_wav(&phrase.wav_blake3, phrase.wav_bytes)
    }
}

fn reviewed_bytes(
    mere: &impl RecordMere,
    records: &Records,
    phrase: &WavPhrase,
) -> Result<Vec<u8>, String> {
    let key = format!("{MEDIA}/{}", phrase.wav_blake3);
    let get = |name: &str| {
        mere.body(
            records
                .0
                .get(name)
                .ok_or("A practice recording part is missing.")?
                .clone(),
        )
    };
    let mut bytes = get(&key)?;
    if phrase.wav_bytes > MAX_PRACTICE_WAV_BYTES {
        if !phrase.region_only
            || phrase.wav_bytes as u64 > u64::from(u32::MAX) + 8
            || bytes.len() != 32 * phrase.wav_bytes.div_ceil(MAX_PRACTICE_WAV_BYTES)
        {
            return Err("Invalid practice recording index.".into());
        }
        let index = std::mem::take(&mut bytes);
        for &part in index.as_chunks::<32>().0 {
            let digest = blake3::Hash::from_bytes(part);
            let piece = get(&format!("{key}/{}", digest.to_hex()))?;
            if piece.len() != MAX_PRACTICE_WAV_BYTES.min(phrase.wav_bytes - bytes.len())
                || blake3::hash(&piece) != digest
            {
                return Err("Invalid practice recording part.".into());
            }
            bytes.extend_from_slice(&piece);
        }
    }
    if bytes.len() != phrase.wav_bytes
        || blake3::hash(&bytes).to_hex().as_str() != phrase.wav_blake3
    {
        return Err("The recording does not match this Set.".into());
    }
    Ok(bytes)
}

pub(super) fn excerpt(
    owner: &Practice,
    at: Location,
    mere: &impl RecordMere,
    records: &Records,
    phrase: &mut WavPhrase,
) -> Result<Vec<u8>, String> {
    crate::practice_wav::validate_marks(&phrase.source)?;
    practice_wav_key(&phrase.wav_blake3)?;
    let bytes = if records
        .0
        .contains_key(&format!("{MEDIA}/{}", phrase.wav_blake3))
    {
        reviewed_bytes(mere, records, phrase)?
    } else {
        device_bytes(owner, at, phrase)?
    };
    let start = phrase.source.start_ms;
    let end = phrase.source.end_ms;
    let region = if phrase.region_only {
        crate::practice_wav::page::audio_between_marks(&bytes, start, end)
            .map_err(|error| format!("Invalid marked phrase: {error}"))?
    } else {
        crate::wav_file::extract_bytes(bytes, start, end)?
    };
    phrase.wav_blake3 = blake3::hash(&region).to_hex().to_string();
    phrase.wav_bytes = region.len();
    phrase.region_only = true;
    Ok(region)
}

pub(super) fn keep(
    destination: &impl RecordMere,
    records: &mut Records,
    phrase: &WavPhrase,
    region: &[u8],
    guard: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    let key = format!("{MEDIA}/{}", phrase.wav_blake3);
    if !records.0.contains_key(&key) {
        let mut put = |name: &str, bytes: &[u8]| -> Result<(), String> {
            if records.0.contains_key(name) {
                return Ok(());
            }
            guard()?;
            records.put(name.to_owned(), destination.store(bytes.to_vec())?)
        };
        if region.len() <= MAX_PRACTICE_WAV_BYTES {
            put(&key, region)?;
        } else {
            let mut index = Vec::new();
            for chunk in region.chunks(MAX_PRACTICE_WAV_BYTES) {
                let hash = blake3::hash(chunk);
                put(&format!("{key}/{}", hash.to_hex()), chunk)?;
                index.extend_from_slice(hash.as_bytes());
            }
            put(&key, &index)?;
        }
    }
    if reviewed_bytes(destination, records, phrase)? != region {
        return Err("Could not confirm the practice recording.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain_store::test_support::SyntheticMere;
    use woodshedding::rehearsal::WavPhraseSource;

    #[test]
    fn long_region_reads_only_verified_parts_and_stops_at_revocation() {
        let mut region = vec![1; MAX_PRACTICE_WAV_BYTES];
        region.extend([2, 3, 4]);
        let phrase = WavPhrase {
            source: WavPhraseSource {
                title: "Long".into(),
                start_ms: 0,
                end_ms: 1,
                source_page_url: String::new(),
                note: String::new(),
            },
            wav_blake3: blake3::hash(&region).to_hex().to_string(),
            wav_bytes: region.len(),
            region_only: true,
        };
        let destination = SyntheticMere::default();
        let checks = std::cell::Cell::new(0);
        let mut refused = Records::default();
        let error = keep(&destination, &mut refused, &phrase, &region, &|| {
            if checks.replace(1) == 0 {
                Ok(())
            } else {
                Err("withdrawn".into())
            }
        })
        .unwrap_err();
        assert_eq!(error, "withdrawn");
        assert_eq!(refused.of(MEDIA).count(), 1);
        assert!(destination.versions().is_empty());
        let mut records = Records::default();
        keep(&destination, &mut records, &phrase, &region, &|| Ok(())).unwrap();
        assert_eq!(records.of(MEDIA).count(), 3);
        assert_eq!(
            reviewed_bytes(&destination, &records, &phrase).unwrap(),
            region
        );
        let reference = destination.store(vec![4, 3, 2]).unwrap();
        let piece = blake3::hash(&[2, 3, 4]);
        records
            .0
            .insert(format!("{MEDIA}/{}/{piece}", phrase.wav_blake3), reference);
        assert!(reviewed_bytes(&destination, &records, &phrase).is_err());
    }
}
