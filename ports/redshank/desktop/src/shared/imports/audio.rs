use super::*;
use domain_store::imports::Location;
use listening_records::{STORED_AUDIO, audio, put_voice, voices};
use redshank_playback::{HostBlobReader, MAX_HOST_BLOB_BYTES, check_host_audio};
use serde_json::Value;
use std::{io::Read, path::Path, sync::Arc};

fn verify(id: &str, prefix: &str, bytes: &[u8]) -> Result<(), String> {
    if id.strip_prefix(prefix) != Some(blake3::hash(bytes).to_hex().as_str()) {
        return Err("This recording has changed or cannot be verified.".into());
    }
    Ok(())
}

fn local(root: &Path, location: Location, item: &LibraryItem) -> Result<Vec<u8>, String> {
    let directory = location.local_path(
        root.join("personas")
            .join(location.persona.as_uuid().to_string()),
    );
    let bytes = std::fs::read(directory.join(super::super::DEVICE_FILE))
        .map_err(|_| "This recording needs its original device.")?;
    let file: super::super::DeviceFile = serde_json::from_slice(&bytes)
        .map_err(|_| "Unable to verify this device's recording library.")?;
    let path = file
        .device
        .paths
        .get(item.id())
        .ok_or("Open this file on the original device before importing it.")?;
    if !Path::new(path).is_absolute() || !Path::new(path).is_file() {
        return Err("The original file is unavailable.".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| {
            file.take(MAX_HOST_BLOB_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|_| "Could not read the original recording.")?;
    if bytes.len() > MAX_HOST_BLOB_BYTES {
        return Err("This recording exceeds the 16 MiB host playback limit.".into());
    }
    verify(&item.id().0, "local:", &bytes)?;
    Ok(bytes)
}

fn hosted(
    mere: &impl RecordMere,
    records: &Records,
    item: &LibraryItem,
) -> Result<Vec<u8>, String> {
    let MediaSource::HostBlob { id } = item.source() else {
        return Err("Not a hosted recording.".into());
    };
    let bytes = mere.body(audio(records, item.id())?)?;
    verify(id, STORED_AUDIO, &bytes)?;
    Ok(bytes)
}

pub(super) fn recording(
    root: &Path,
    pair: Pair,
    source: &impl RecordMere,
    records: &Records,
    item: &LibraryItem,
) -> Result<Option<Vec<u8>>, String> {
    let bytes = match item.source() {
        MediaSource::Local { .. } => local(root, pair.source, item)?,
        MediaSource::HostBlob { .. } => hosted(source, records, item)?,
        MediaSource::Enclosure { .. } => return Ok(None),
        MediaSource::Cached { .. } => {
            return Err("A cached recording requires its enclosure URL.".into());
        },
    };
    // Decode the whole selection for review. Ordinary playback rechecks
    // identity, then starts its own decoder without a second full scan.
    check_host_audio(&bytes)?;
    Ok(Some(bytes))
}

pub(super) fn voice(
    source: &impl RecordMere,
    records: &Records,
    body: &NoteBody,
) -> Result<Vec<u8>, String> {
    let NoteBody::Audio {
        blob_id,
        media_type,
        duration_ms,
    } = body
    else {
        return Err("Not a voice note.".into());
    };
    let reference = voices(records)?
        .into_iter()
        .find(|(id, _)| id == blob_id)
        .and_then(|(_, r)| r)
        .ok_or("The selected voice note is unavailable.")?;
    let bytes = source.body(reference)?;
    if blob_id.strip_prefix("voice:") != Some(blake3::hash(&bytes).to_hex().as_str())
        || media_type != "audio/wav"
    {
        return Err("The recording does not match the voice note.".into());
    }
    let mut reader =
        hound::WavReader::new(std::io::Cursor::new(&bytes)).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    if spec.channels != 1
        || spec.sample_rate == 0
        || spec.sample_format != hound::SampleFormat::Int
        || spec.bits_per_sample != 16
        || reader.duration() == 0
        || reader.duration() as u64 * 1000 / u64::from(spec.sample_rate) != *duration_ms
        || reader.samples::<i16>().any(|s| s.is_err())
    {
        return Err("The selected voice note is not playable.".into());
    }
    Ok(bytes)
}

fn store(
    destination: &impl RecordMere,
    bytes: Vec<u8>,
    guard: &dyn Fn() -> Result<(), String>,
) -> Result<Value, String> {
    let digest = blake3::hash(&bytes);
    guard()?;
    let stored = destination.store(bytes)?;
    if blake3::hash(&destination.body(stored.clone())?) != digest {
        return Err("Could not verify the copied recording.".into());
    }
    Ok(stored)
}

pub(super) fn keep(
    copy: &mut Recording,
    destination: &impl RecordMere,
    records: &mut Records,
    guard: &dyn Fn() -> Result<(), String>,
) -> Result<(), String> {
    let audio = copy
        .audio
        .take()
        .map(|bytes| store(destination, bytes, guard))
        .transpose()?;
    append_copy(
        records,
        &copy.item,
        audio,
        copy.transcript.as_ref(),
        &copy.notes,
    )?;
    let existing = voices(records)?;
    for (id, bytes) in std::mem::take(&mut copy.voices) {
        if let Some(reference) = existing
            .iter()
            .find(|(held, _)| held == &id)
            .and_then(|(_, r)| r.clone())
        {
            if destination.body(reference)? != bytes {
                return Err("The destination has a different voice note at this address.".into());
            }
        } else {
            put_voice(records, &id, store(destination, bytes, guard)?)?;
        }
    }
    validate(records)
}

pub(crate) fn reader(mere: impl RecordMere + 'static) -> HostBlobReader {
    Arc::new(move |id| {
        let lines = mere.lines()?;
        let records = match lines.as_slice() {
            [line] if !line.retired && line.heads.len() == 1 => &line.heads[0],
            _ => {
                return Err(
                    "Resolve this library's versions before playing imported audio.".into(),
                );
            },
        };
        let model = join(records, &Device::default())?;
        let item = model
            .library
            .values()
            .find(|item| matches!(item.source(), MediaSource::HostBlob { id: key } if id == key))
            .ok_or("The recording is not in this library.")?;
        hosted(&mere, records, item)
    })
}
