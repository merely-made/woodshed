//! Portable Set capture references and exact, content-addressed mono PCM.
//!
//! The session owns identities and clocks; companion blobs contain only a
//! versioned sample rate/frame header and finite, exact f32 samples. New blobs
//! use lossless WavPack only when smaller than the original little-endian PCM.
//! Validation is explicit so a host can retain a refused reference and explain
//! it without discarding the rest of an authored session.

use std::collections::BTreeSet;

pub use music_domain::capture::{
    CAPTURE_VERSION, LoopCaptureCodec, LoopCaptureManifest, LoopCaptureRef, MAX_CAPTURE_FRAMES,
    MAX_CAPTURE_TAKES, MAX_PCM_BYTES, MAX_TAKE_LINKS, PCM_HEADER_BYTES, PCM_VERSION, PER_BEAT_CLOCK,
    SECONDS_CLOCK, ActiveTake, GuitarTake, PhraseId, SessionId, TakeLink, TakeLinks, TakeTiming,
    TrackId,
    pcm_key, validate_namespace,
};
use music_domain::capture::{PCM_MAGIC, WAVPACK_MAGIC, WAVPACK_VERSION, validate_pcm_shape};

const MAX_WAVPACK_BLOCK_FRAMES: u32 = 32_768;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodedCapture {
    pub codec: LoopCaptureCodec,
    pub bytes: Vec<u8>,
}

/// Encode exact mono f32 bit patterns; no conversion, normalization or clipping.
pub fn encode_pcm(rate: u32, samples: &[f32]) -> Result<Vec<u8>, String> {
    validate_pcm_shape(rate, samples.len())?;
    if samples.iter().any(|sample| !sample.is_finite()) {
        return Err("Loop PCM contains a nonfinite sample.".into());
    }
    let mut bytes = Vec::with_capacity(PCM_HEADER_BYTES + samples.len() * 4);
    bytes.extend_from_slice(PCM_MAGIC);
    bytes.extend_from_slice(&PCM_VERSION.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(samples.len() as u64).to_le_bytes());
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    Ok(bytes)
}

/// Validate identity/clock metadata, exact header shape and the full blob digest
/// before allocating decoded samples. Missing or corrupt PCM is never silence.
pub fn decode_pcm(bytes: &[u8], reference: &LoopCaptureRef) -> Result<Vec<f32>, String> {
    if reference.codec == LoopCaptureCodec::WavpackF32V1 {
        return Err("Loop PCM reference requires a compressed capture decoder.".into());
    }
    reference.validate_header(bytes)?;
    if pcm_digest(bytes) != reference.digest {
        return Err("Loop PCM integrity check failed.".into());
    }
    let sample = |chunk: &[u8]| f32::from_le_bytes(chunk.try_into().unwrap());
    if bytes[PCM_HEADER_BYTES..]
        .chunks_exact(4)
        .any(|chunk| !sample(chunk).is_finite())
    {
        return Err("Loop PCM contains a nonfinite sample.".into());
    }
    Ok(bytes[PCM_HEADER_BYTES..]
        .chunks_exact(4)
        .map(sample)
        .collect())
}

/// Encode current-policy mono capture storage, retaining exact raw V1 bytes
/// whenever compression is refused or a complete versioned compressed blob
/// would be equally large or larger. Raw fallback marks the policy as evaluated.
pub fn encode_capture(rate: u32, samples: &[f32]) -> Result<EncodedCapture, String> {
    let raw = encode_pcm(rate, samples)?;
    let compressed = match wavicle::encode_float(1, rate, samples) {
        Ok(bytes) if PCM_HEADER_BYTES + bytes.len() < raw.len() => bytes,
        _ => {
            return Ok(EncodedCapture {
                codec: LoopCaptureCodec::RawF32V1,
                bytes: raw,
            });
        },
    };
    let mut bytes = Vec::with_capacity(PCM_HEADER_BYTES + compressed.len());
    bytes.extend_from_slice(WAVPACK_MAGIC);
    bytes.extend_from_slice(&WAVPACK_VERSION.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(samples.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&compressed);
    Ok(EncodedCapture {
        codec: LoopCaptureCodec::WavpackF32V1,
        bytes,
    })
}

/// Check the complete blob and every block's resource/format contract before
/// invoking Wavicle, which allocates decoded sample storage. A malformed blob
/// is refused; it never becomes replacement silence or truncated material.
pub fn decode_capture(bytes: &[u8], reference: &LoopCaptureRef) -> Result<Vec<f32>, String> {
    if reference.codec != LoopCaptureCodec::WavpackF32V1 {
        return decode_pcm(bytes, reference);
    }
    reference.validate_header(bytes)?;
    if pcm_digest(bytes) != reference.digest {
        return Err("Loop PCM integrity check failed.".into());
    }
    let stream = &bytes[PCM_HEADER_BYTES..];
    preflight_wavpack(stream, reference)?;
    // This is an additional boundary for unexpected supplier panics in unwind
    // builds; the framing and quotas above do not depend on catching a panic.
    let decoded = std::panic::catch_unwind(|| wavicle::decode_stream(stream))
        .map_err(|_| "Loop compressed PCM decoder refused malformed content.")?
        .map_err(|error| format!("Loop compressed PCM decode failed: {error}"))?;
    if decoded.channels != 1
        || decoded.sample_rate != reference.sample_rate
        || decoded.bits_per_sample != 32
        || !decoded.is_float
        || decoded.samples.len() != reference.frames
    {
        return Err("Loop compressed PCM decoded format differs from its reference.".into());
    }
    if decoded
        .samples
        .iter()
        .any(|bits| !f32::from_bits(*bits as u32).is_finite())
    {
        return Err("Loop PCM contains a nonfinite sample.".into());
    }
    Ok(decoded
        .samples
        .into_iter()
        .map(|bits| f32::from_bits(bits as u32))
        .collect())
}

fn preflight_wavpack(mut stream: &[u8], reference: &LoopCaptureRef) -> Result<(), String> {
    use wavicle::format::meta;

    let mut expected_index = 0u64;
    let mut stream_version = None;
    while !stream.is_empty() {
        if stream.len() < wavicle::block::HEADER_LEN {
            return Err("Loop compressed PCM has a truncated block header.".into());
        }
        // Guard untrusted u32 size arithmetic before any public Block parser
        // or iterator sees the bytes. The exact slice also refuses truncation.
        let size = u32::from_le_bytes(stream[4..8].try_into().unwrap())
            .checked_add(8)
            .filter(|size| {
                *size >= wavicle::block::HEADER_LEN as u32
                    && *size <= wavicle::format::MAX_BLOCK_SIZE
            })
            .ok_or("Loop compressed PCM has an invalid block size.")? as usize;
        if size > stream.len() {
            return Err("Loop compressed PCM has a truncated block.".into());
        }
        let header = wavicle::BlockHeader::parse(&stream[..size])
            .map_err(|error| format!("Loop compressed PCM block refused: {error}"))?;
        if header.block_samples == 0 || header.block_samples > MAX_WAVPACK_BLOCK_FRAMES {
            return Err("Loop compressed PCM has an empty or oversized audio block.".into());
        }
        if !header.flags.mono_stored()
            || header.flags.output_channels() != 1
            || !header.flags.is_float()
            || header.flags.bytes_per_sample() != 4
            || !header.flags.initial_block()
            || !header.flags.final_block()
        {
            return Err("Loop compressed PCM requires complete mono float32 blocks.".into());
        }
        if header.block_index != expected_index
            || header.total_samples != Some(reference.frames as u64)
            || stream_version.is_some_and(|version| version != header.version)
        {
            return Err("Loop compressed PCM block order or declared length differs.".into());
        }
        stream_version = Some(header.version);
        expected_index = expected_index
            .checked_add(u64::from(header.block_samples))
            .filter(|frames| *frames <= reference.frames as u64)
            .ok_or("Loop compressed PCM exceeds its referenced frame budget.")?;
        let block = wavicle::Block {
            header,
            metadata: &stream[wavicle::block::HEADER_LEN..size],
        };
        let mut seen = BTreeSet::new();
        let mut custom_rate = None;
        for sub in block.sub_blocks() {
            let sub =
                sub.map_err(|error| format!("Loop compressed PCM framing refused: {error}"))?;
            wavicle::metadata::check_scope(sub)
                .map_err(|error| format!("Loop compressed PCM metadata refused: {error}"))?;
            if !seen.insert(sub.id) {
                return Err("Loop compressed PCM repeats block metadata.".into());
            }
            match sub.id {
                meta::SAMPLE_RATE => {
                    if sub.data.len() != 3 {
                        return Err("Loop compressed PCM has an invalid custom rate.".into());
                    }
                    let rate = u32::from(sub.data[0])
                        | u32::from(sub.data[1]) << 8
                        | u32::from(sub.data[2]) << 16;
                    if rate != reference.sample_rate {
                        return Err(
                            "Loop compressed PCM custom rate differs from its reference.".into(),
                        );
                    }
                    custom_rate = Some(rate);
                },
                meta::CHANNEL_INFO if sub.data.first() != Some(&1) => {
                    return Err("Loop compressed PCM metadata requires mono audio.".into());
                },
                meta::FLOAT_INFO if sub.data.len() != 4 => {
                    return Err("Loop compressed PCM has invalid float metadata.".into());
                },
                meta::ENTROPY_VARS if sub.data.len() != 6 => {
                    return Err("Loop compressed PCM has invalid mono entropy metadata.".into());
                },
                meta::WV_BITSTREAM if sub.data.is_empty() => {
                    return Err("Loop compressed PCM has an empty audio bitstream.".into());
                },
                _ => {},
            }
        }
        if header.flags.sample_rate().or(custom_rate) != Some(reference.sample_rate) {
            return Err("Loop compressed PCM block rate differs from its reference.".into());
        }
        if [
            meta::DECORR_TERMS,
            meta::ENTROPY_VARS,
            meta::FLOAT_INFO,
            meta::WV_BITSTREAM,
        ]
        .iter()
        .any(|id| !seen.contains(id))
        {
            return Err("Loop compressed PCM block lacks required audio metadata.".into());
        }
        stream = &stream[size..];
    }
    if expected_index != reference.frames as u64 {
        return Err("Loop compressed PCM actual length differs from its reference.".into());
    }
    Ok(())
}

/// The address covers the complete encoded blob, including rate and frame count.
pub fn pcm_digest(bytes: &[u8]) -> String {
    muniment::blob::Hash::of(bytes).to_hex()
}

#[cfg(test)]
mod tests;
