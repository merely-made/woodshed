// SPDX-License-Identifier: MPL-2.0
//! The guitar's loop header, read from a copy on the USB volume (GUI plan R7).
//!
//! A loop is a RIFF/WAVE file whose `JUNK` chunk starts with the label
//! `HyVibe loop file` and carries six 32-bit little-endian values:
//!
//! ```text
//! version, tempo_bpm, beats_per_bar, beat_unit, bars, partial
//! ```
//!
//! This mirrors the documented reading in the private `ringdown::loopfile`
//! without depending on it: `tempo_bpm` counts `beat_unit` notes (eighths
//! when the unit is 8), the meter is `beats_per_bar`/`beat_unit`, and a
//! non-zero `partial` marks a take that stopped short of its bar count. The
//! chunk list is walked, padding odd chunks, rather than assuming the
//! vendor's layout.

/// The label the guitar writes at the start of its `JUNK` chunk.
pub const JUNK_LABEL: &[u8] = b"HyVibe loop file";
/// Count of 32-bit values after [`JUNK_LABEL`].
pub const META_VALUES: usize = 6;

/// The guitar's six values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopMeta {
    pub version: u32,
    /// Beats per minute, counting `beat_unit` notes.
    pub tempo_bpm: u32,
    pub beats_per_bar: u32,
    pub beat_unit: u32,
    pub bars: u32,
    pub partial: u32,
}
impl LoopMeta {
    pub fn is_partial(&self) -> bool {
        self.partial != 0
    }
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    let bytes = data.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// Read the six values from the start of a loop file.
///
/// # Errors
/// Refuses bytes that are not RIFF/WAVE, and a WAV without the guitar's
/// label (a file copied in from elsewhere has no tempo to land on).
pub fn parse(data: &[u8]) -> Result<LoopMeta, String> {
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err("not a RIFF/WAVE file".into());
    }
    let mut at = 12usize;
    while at + 8 <= data.len() {
        let id = &data[at..at + 4];
        let size = u32_at(data, at + 4).unwrap_or_default() as usize;
        let body = at + 8;
        if id == b"data" {
            break;
        }
        if id == b"JUNK" {
            if let Some(meta) = data.get(body..body.saturating_add(size)).and_then(meta) {
                return Ok(meta);
            }
        }
        at = body.saturating_add(size).saturating_add(size & 1);
    }
    Err("no loop header (tempo, meter and bars) in the file".into())
}

fn meta(body: &[u8]) -> Option<LoopMeta> {
    if body.len() < JUNK_LABEL.len() + META_VALUES * 4 || !body.starts_with(JUNK_LABEL) {
        return None;
    }
    let value = |i: usize| u32_at(body, JUNK_LABEL.len() + i * 4);
    Some(LoopMeta {
        version: value(0)?,
        tempo_bpm: value(1)?,
        beats_per_bar: value(2)?,
        beat_unit: value(3)?,
        bars: value(4)?,
        partial: value(5)?,
    })
}

/// A mono 16-bit loop as the guitar writes it, for tests and fixtures:
/// `RIFF`/`WAVE`, the labelled `JUNK`, `fmt `, then `data`.
pub fn fixture(meta: LoopMeta, sample_rate: u32, samples: &[i16]) -> Vec<u8> {
    let data_bytes = u32::try_from(samples.len() * 2).unwrap_or(u32::MAX);
    let junk = (JUNK_LABEL.len() + META_VALUES * 4) as u32;
    let mut out = Vec::with_capacity(92 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(4 + 8 + junk + 8 + 16 + 8 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"JUNK");
    out.extend_from_slice(&junk.to_le_bytes());
    out.extend_from_slice(JUNK_LABEL);
    for value in [
        meta.version,
        meta.tempo_bpm,
        meta.beats_per_bar,
        meta.beat_unit,
        meta.bars,
        meta.partial,
    ] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first 92 bytes of the reference `loop0031.wav` (200 BPM, 7/8,
    /// 4 bars), as recorded in `ringdown::loopfile`'s own test.
    const LOOP0031: [u8; 92] = [
        0x52, 0x49, 0x46, 0x46, 0x54, 0x50, 0x0b, 0x00, 0x57, 0x41, 0x56, 0x45, 0x4a, 0x55, 0x4e,
        0x4b, 0x28, 0x00, 0x00, 0x00, 0x48, 0x79, 0x56, 0x69, 0x62, 0x65, 0x20, 0x6c, 0x6f, 0x6f,
        0x70, 0x20, 0x66, 0x69, 0x6c, 0x65, 0x01, 0x00, 0x00, 0x00, 0xc8, 0x00, 0x00, 0x00, 0x07,
        0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x66, 0x6d, 0x74, 0x20, 0x10, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x44, 0xac, 0x00,
        0x00, 0x88, 0x58, 0x01, 0x00, 0x02, 0x00, 0x10, 0x00, 0x64, 0x61, 0x74, 0x61, 0x00, 0x50,
        0x0b, 0x00,
    ];

    #[test]
    fn the_reference_header_reads_as_four_bars_of_seven_eighths_at_200() {
        let meta = parse(&LOOP0031).unwrap();
        assert_eq!(
            meta,
            LoopMeta {
                version: 1,
                tempo_bpm: 200,
                beats_per_bar: 7,
                beat_unit: 8,
                bars: 4,
                partial: 0,
            }
        );
        assert!(!meta.is_partial());
        // The fixture writer lays the header out the same way (the sizes
        // differ: it carries no audio).
        assert_eq!(fixture(meta, 44_100, &[])[8..88], LOOP0031[8..88]);
    }

    #[test]
    fn a_plain_wav_or_other_bytes_are_refused_by_name() {
        let mut plain = LOOP0031;
        plain[20] = b'X';
        assert!(parse(&plain).unwrap_err().contains("no loop header"));
        let mut other = LOOP0031;
        other[0] = b'X';
        assert_eq!(parse(&other).unwrap_err(), "not a RIFF/WAVE file");
        assert!(parse(&LOOP0031[..30]).is_err());
    }
}
