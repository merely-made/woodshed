use core::fmt;

pub const HEADER_PREFIX: usize = 92;

pub const JUNK_LABEL: &[u8] = b"HyVibe loop file";

pub const META_VALUES: usize = 6;

pub const BLOCK_SAMPLES: u32 = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopMeta {
    pub version: u32,
    pub tempo_bpm: u32,
    pub beats_per_bar: u32,
    pub beat_unit: u32,
    pub bars: u32,
    pub partial: u32,
}

impl LoopMeta {
    pub fn beats(&self) -> u32 {
        self.beats_per_bar.saturating_mul(self.bars)
    }

    pub fn is_partial(&self) -> bool {
        self.partial != 0
    }

    pub fn nominal_samples(&self, sample_rate: u32) -> Option<u64> {
        if self.tempo_bpm == 0 {
            return None;
        }
        Some(u64::from(self.beats()) * u64::from(sample_rate) * 60 / u64::from(self.tempo_bpm))
    }

    pub fn expected_samples(&self, sample_rate: u32) -> Option<u64> {
        let nominal = self.nominal_samples(sample_rate)?;
        let block = u64::from(BLOCK_SAMPLES);
        Some(nominal.div_ceil(block) * block)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub format_tag: u16,
    pub channels: u16,
    pub sample_rate: u32,
    pub bits_per_sample: u16,
}

impl Format {
    pub fn frame_bytes(&self) -> u32 {
        u32::from(self.channels) * u32::from(self.bits_per_sample).div_ceil(8)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoopHeader {
    pub format: Format,
    pub audio_bytes: u32,
    pub audio_offset: usize,
    pub file_bytes: u64,
    pub meta: Option<LoopMeta>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LengthCheck {
    OnGrid,
    PartialAsMarked {
        short_by: u64,
    },
    Disagrees {
        expected: u64,
        actual: u64,
    },
}

impl LoopHeader {
    pub fn samples(&self) -> u32 {
        let frame = self.format.frame_bytes();
        if frame == 0 {
            return 0;
        }
        self.audio_bytes / frame
    }

    pub fn seconds(&self) -> f64 {
        if self.format.sample_rate == 0 {
            return 0.0;
        }
        f64::from(self.samples()) / f64::from(self.format.sample_rate)
    }

    pub fn check_length(&self) -> Option<LengthCheck> {
        let meta = self.meta?;
        let rate = self.format.sample_rate;
        let actual = u64::from(self.samples());
        let nominal = meta.nominal_samples(rate)?;
        let expected = meta.expected_samples(rate)?;

        if meta.is_partial() {
            return Some(if actual < nominal {
                LengthCheck::PartialAsMarked {
                    short_by: nominal - actual,
                }
            } else {
                LengthCheck::Disagrees { expected, actual }
            });
        }
        Some(if actual == expected {
            LengthCheck::OnGrid
        } else {
            LengthCheck::Disagrees { expected, actual }
        })
    }

    pub fn length_agrees(&self) -> Option<bool> {
        Some(!matches!(
            self.check_length()?,
            LengthCheck::Disagrees { .. }
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopError {
    NotRiffWave,
    Truncated {
        got: usize,
    },
    NoFormat,
    NoData,
}

impl fmt::Display for LoopError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoopError::NotRiffWave => write!(f, "not a RIFF/WAVE file"),
            LoopError::Truncated { got } => write!(
                f,
                "header incomplete in {got} bytes; read at least {HEADER_PREFIX}"
            ),
            LoopError::NoFormat => write!(f, "no fmt chunk"),
            LoopError::NoData => write!(f, "no data chunk"),
        }
    }
}

impl core::error::Error for LoopError {}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*data.get(at)?, *data.get(at + 1)?]))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *data.get(at)?,
        *data.get(at + 1)?,
        *data.get(at + 2)?,
        *data.get(at + 3)?,
    ]))
}

pub fn parse(data: &[u8]) -> Result<LoopHeader, LoopError> {
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        if data.len() < 12 {
            return Err(LoopError::Truncated { got: data.len() });
        }
        return Err(LoopError::NotRiffWave);
    }
    let file_bytes =
        u64::from(u32_at(data, 4).ok_or(LoopError::Truncated { got: data.len() })?) + 8;

    let mut format = None;
    let mut audio = None;
    let mut meta = None;

    let mut at = 12usize;
    while at + 8 <= data.len() {
        let id = &data[at..at + 4];
        let size = u32_at(data, at + 4).ok_or(LoopError::Truncated { got: data.len() })? as usize;
        let body = at + 8;

        match id {
            b"fmt " => {
                if body + 16 > data.len() {
                    return Err(LoopError::Truncated { got: data.len() });
                }
                format = Some(Format {
                    format_tag: u16_at(data, body).unwrap(),
                    channels: u16_at(data, body + 2).unwrap(),
                    sample_rate: u32_at(data, body + 4).unwrap(),
                    bits_per_sample: u16_at(data, body + 14).unwrap(),
                });
            }
            b"data" => {
                audio = Some((size as u32, body));
                break;
            }
            b"JUNK" => {
                meta = parse_meta(data.get(body..body + size).unwrap_or(&[]));
            }
            _ => {}
        }

        at = body + size + (size & 1);
    }

    let format = format.ok_or(if data.len() < HEADER_PREFIX {
        LoopError::Truncated { got: data.len() }
    } else {
        LoopError::NoFormat
    })?;
    let (audio_bytes, audio_offset) = audio.ok_or(if data.len() < HEADER_PREFIX {
        LoopError::Truncated { got: data.len() }
    } else {
        LoopError::NoData
    })?;

    Ok(LoopHeader {
        format,
        audio_bytes,
        audio_offset,
        file_bytes,
        meta,
    })
}

fn parse_meta(body: &[u8]) -> Option<LoopMeta> {
    if body.len() < JUNK_LABEL.len() + META_VALUES * 4 {
        return None;
    }
    if &body[..JUNK_LABEL.len()] != JUNK_LABEL {
        return None;
    }
    let v = |i: usize| u32_at(body, JUNK_LABEL.len() + i * 4);
    Some(LoopMeta {
        version: v(0)?,
        tempo_bpm: v(1)?,
        beats_per_bar: v(2)?,
        beat_unit: v(3)?,
        bars: v(4)?,
        partial: v(5)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOOP0031: [u8; 92] = [
        0x52, 0x49, 0x46, 0x46, 0x54, 0x50, 0x0b, 0x00,
        0x57, 0x41, 0x56, 0x45,
        0x4a, 0x55, 0x4e, 0x4b, 0x28, 0x00, 0x00, 0x00,
        0x48, 0x79, 0x56, 0x69, 0x62, 0x65, 0x20, 0x6c,
        0x6f, 0x6f, 0x70, 0x20, 0x66, 0x69, 0x6c, 0x65,
        0x01, 0x00, 0x00, 0x00,
        0xc8, 0x00, 0x00, 0x00,
        0x07, 0x00, 0x00, 0x00,
        0x08, 0x00, 0x00, 0x00,
        0x04, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00,
        0x66, 0x6d, 0x74, 0x20, 0x10, 0x00, 0x00, 0x00,
        0x01, 0x00,
        0x01, 0x00,
        0x44, 0xac, 0x00, 0x00,
        0x88, 0x58, 0x01, 0x00,
        0x02, 0x00,
        0x10, 0x00,
        0x64, 0x61, 0x74, 0x61, 0x00, 0x50, 0x0b, 0x00,
    ];

    const CORPUS: [(&str, u32, u32, u32, u32, u32, u32); 31] = [
        ("loop0001", 1_620_736, 160, 7, 8, 14, 0),
        ("loop0002", 1_389_312, 160, 7, 8, 12, 0),
        ("loop0003", 529_408, 160, 4, 8, 8, 0),
        ("loop0004", 509_952, 160, 4, 8, 8, 1),
        ("loop0005", 529_408, 160, 4, 8, 8, 0),
        ("loop0006", 155_648, 160, 4, 8, 8, 1),
        ("loop0007", 398_848, 160, 4, 8, 8, 1),
        ("loop0008", 370_432, 160, 4, 8, 8, 1),
        ("loop0009", 529_408, 160, 4, 8, 8, 0),
        ("loop0010", 529_408, 160, 4, 8, 8, 0),
        ("loop0011", 434_688, 160, 4, 8, 8, 1),
        ("loop0012", 264_192, 160, 4, 8, 8, 1),
        ("loop0013", 529_408, 160, 4, 8, 8, 0),
        ("loop0014", 529_408, 160, 4, 8, 8, 0),
        ("loop0015", 529_408, 160, 4, 8, 8, 0),
        ("loop0016", 264_704, 160, 4, 8, 4, 0),
        ("loop0017", 264_704, 160, 4, 8, 4, 0),
        ("loop0018", 264_704, 160, 4, 8, 4, 0),
        ("loop0019", 264_704, 160, 4, 8, 4, 0),
        ("loop0020", 264_704, 160, 4, 8, 4, 0),
        ("loop0021", 353_024, 120, 4, 8, 4, 0),
        ("loop0022", 705_792, 120, 4, 8, 8, 0),
        ("loop0023", 502_784, 120, 4, 8, 8, 1),
        ("loop0024", 705_792, 120, 4, 8, 8, 0),
        ("loop0025", 1_411_328, 60, 4, 4, 8, 0),
        ("loop0026", 1_411_328, 60, 4, 4, 8, 0),
        ("loop0027", 1_411_328, 60, 4, 4, 8, 0),
        ("loop0028", 470_528, 90, 4, 8, 4, 0),
        ("loop0029", 470_528, 90, 4, 8, 4, 0),
        ("loop0030", 470_528, 90, 4, 8, 4, 0),
        ("loop0031", 370_688, 200, 7, 8, 4, 0),
    ];

    const RATE: u32 = 44_100;

    fn meta_of(row: (&str, u32, u32, u32, u32, u32, u32)) -> LoopMeta {
        LoopMeta {
            version: 1,
            tempo_bpm: row.2,
            beats_per_bar: row.3,
            beat_unit: row.4,
            bars: row.5,
            partial: row.6,
        }
    }

    fn reference() -> LoopHeader {
        parse(&LOOP0031).expect("the reference header must parse")
    }

    #[test]
    fn the_reference_header_reads_as_the_file_it_came_from() {
        let h = reference();
        assert_eq!(h.format.format_tag, 1);
        assert_eq!(h.format.channels, 1);
        assert_eq!(h.format.sample_rate, RATE);
        assert_eq!(h.format.bits_per_sample, 16);
        assert_eq!(h.audio_bytes, 741_376);
        assert_eq!(h.audio_offset, HEADER_PREFIX);
        assert_eq!(h.samples(), 370_688);
    }

    #[test]
    fn the_riff_size_agrees_with_what_the_instrument_reported() {
        assert_eq!(reference().file_bytes, 741_468);
    }

    #[test]
    fn the_reference_metadata_reads_as_four_bars_of_seven() {
        let m = reference().meta.expect("the JUNK chunk is labelled");
        assert_eq!(m.version, 1);
        assert_eq!(m.tempo_bpm, 200);
        assert_eq!(m.beats_per_bar, 7);
        assert_eq!(m.beat_unit, 8);
        assert_eq!(m.bars, 4);
        assert!(!m.is_partial());
        assert_eq!(m.beats(), 28);
    }

    #[test]
    fn the_model_predicts_all_thirty_one_loops() {
        let mut complete = 0;
        let mut partial = 0;
        for row in CORPUS {
            let (name, samples, ..) = row;
            let m = meta_of(row);
            let nominal = m.nominal_samples(RATE).unwrap();
            if m.is_partial() {
                partial += 1;
                assert!(
                    u64::from(samples) < nominal,
                    "{name} is marked partial but is not short of its grid"
                );
            } else {
                complete += 1;
                assert_eq!(
                    u64::from(samples),
                    m.expected_samples(RATE).unwrap(),
                    "{name} does not land on its grid"
                );
            }
        }
        assert_eq!(complete, 24);
        assert_eq!(partial, 7);
    }

    #[test]
    fn two_hundred_and_fifty_six_is_the_block_and_512_is_not() {
        assert_eq!(BLOCK_SAMPLES, 256);
        for (name, samples, ..) in CORPUS {
            assert_eq!(samples % BLOCK_SAMPLES, 0, "{name} is not whole blocks");
        }
        assert!(
            CORPUS.iter().any(|(_, s, ..)| s % (BLOCK_SAMPLES * 2) != 0),
            "512 must fail on something, or 256 is not the real granularity"
        );
    }

    #[test]
    fn block_rounding_is_load_bearing() {
        let rounded = CORPUS
            .iter()
            .filter(|row| row.6 == 0)
            .filter(|row| {
                let m = meta_of(**row);
                !m.nominal_samples(RATE)
                    .unwrap()
                    .is_multiple_of(u64::from(BLOCK_SAMPLES))
            })
            .count();
        assert_eq!(rounded, 24, "every complete take needed rounding up");
    }

    #[test]
    fn the_bar_count_varies_and_the_meter_does_not() {
        let mut meters: alloc::vec::Vec<u32> = CORPUS.iter().map(|r| r.3).collect();
        meters.sort_unstable();
        meters.dedup();
        let mut bars: alloc::vec::Vec<u32> = CORPUS.iter().map(|r| r.5).collect();
        bars.sort_unstable();
        bars.dedup();

        assert_eq!(meters, [4, 7]);
        assert_eq!(bars, [4, 8, 12, 14]);
        assert!(
            bars.len() > meters.len(),
            "the bar count must be the field that moves"
        );
    }

    #[test]
    fn the_partial_flag_is_a_flag_and_it_varies() {
        assert!(CORPUS.iter().all(|r| r.6 <= 1));
        assert!(CORPUS.iter().any(|r| r.6 == 0));
        assert!(CORPUS.iter().any(|r| r.6 == 1));
    }

    #[test]
    fn the_length_check_reports_which_case_it_found() {
        assert_eq!(reference().check_length(), Some(LengthCheck::OnGrid));
        assert_eq!(reference().length_agrees(), Some(true));

        let partial = LoopMeta {
            partial: 1,
            ..reference().meta.unwrap()
        };
        let mut header = reference();
        header.meta = Some(partial);
        header.audio_bytes = 200_000;
        assert!(matches!(
            header.check_length(),
            Some(LengthCheck::PartialAsMarked { .. })
        ));

        let mut wrong = reference();
        wrong.audio_bytes = 12_345;
        assert!(matches!(
            wrong.check_length(),
            Some(LengthCheck::Disagrees { .. })
        ));
        assert_eq!(wrong.length_agrees(), Some(false));
    }

    #[test]
    fn a_wav_without_the_label_parses_but_carries_no_metadata() {
        let mut bytes = LOOP0031;
        bytes[20] = b'X';
        let h = parse(&bytes).unwrap();
        assert!(h.meta.is_none());
        assert_eq!(h.check_length(), None);
        assert_eq!(h.samples(), 370_688);
    }

    #[test]
    fn a_short_read_is_reported_as_truncation_not_as_a_bad_file() {
        for len in [0usize, 4, 11, 12, 40, 60, 80, 91] {
            let err = parse(&LOOP0031[..len]).unwrap_err();
            assert!(
                matches!(err, LoopError::Truncated { .. }),
                "{len} bytes gave {err:?}"
            );
        }
        assert!(parse(&LOOP0031).is_ok(), "the full prefix must suffice");
    }

    #[test]
    fn something_that_is_not_a_wav_is_refused() {
        let mut bytes = LOOP0031;
        bytes[0] = b'X';
        assert_eq!(parse(&bytes), Err(LoopError::NotRiffWave));
    }

    #[test]
    fn an_odd_length_chunk_is_padded_before_the_next_one() {
        let mut bytes = alloc::vec::Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&40u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"odd ");
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.extend_from_slice(&[1, 2, 3, 0]);
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&48_000u32.to_le_bytes());
        bytes.extend_from_slice(&192_000u32.to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&8u32.to_le_bytes());

        let h = parse(&bytes).unwrap();
        assert_eq!(h.format.sample_rate, 48_000);
        assert_eq!(h.format.channels, 2);
        assert_eq!(h.audio_bytes, 8);
        assert_eq!(h.samples(), 2);
    }

    #[test]
    fn a_zero_tempo_does_not_divide_by_zero() {
        let m = LoopMeta {
            version: 1,
            tempo_bpm: 0,
            beats_per_bar: 4,
            beat_unit: 8,
            bars: 4,
            partial: 0,
        };
        assert_eq!(m.nominal_samples(RATE), None);
        assert_eq!(m.expected_samples(RATE), None);
    }
}
