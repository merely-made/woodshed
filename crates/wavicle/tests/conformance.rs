use wavicle::{Error, Scope, StreamInfo};

struct Golden {
    bits: u32,
    is_float: bool,
    channels: u32,
    sample_rate: u32,
    duration: String,
    lossless: bool,
}

fn parse_golden(text: &str) -> Golden {
    let field = |name: &str| -> String {
        text.lines()
            .find(|l| l.starts_with(name))
            .unwrap_or_else(|| panic!("golden missing field {name}"))
            .split_once(':')
            .expect("field has a colon")
            .1
            .trim()
            .to_string()
    };
    let source = field("source");
    let bits: u32 = source
        .split('-')
        .next()
        .expect("bit depth prefix")
        .parse()
        .expect("numeric bit depth");
    let is_float = source.contains("float");
    let sample_rate: u32 = source
        .rsplit(" at ")
        .next()
        .expect("rate suffix")
        .trim_end_matches(" Hz")
        .parse()
        .expect("numeric rate");
    let channels: u32 = field("channels")
        .split_whitespace()
        .next()
        .expect("channel count")
        .parse()
        .expect("numeric channels");
    Golden {
        bits,
        is_float,
        channels,
        sample_rate,
        duration: field("duration"),
        lossless: field("modalities").starts_with("lossless"),
    }
}

fn render_duration(frames: u64, rate: u32) -> String {
    let rate = u64::from(rate);
    let cs = (frames * 100 + rate / 2) / rate;
    let (h, rem) = (cs / 360_000, cs % 360_000);
    let (m, rem) = (rem / 6_000, rem % 6_000);
    let (s, f) = (rem / 100, rem % 100);
    format!("{h}:{m:02}:{s:02}.{f:02}")
}

fn fixture(name: &str) -> (Vec<u8>, String) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let wv = std::fs::read(dir.join(format!("{name}.wv"))).expect("fixture .wv");
    let ss = std::fs::read_to_string(dir.join(format!("{name}.ss.txt"))).expect("golden .ss.txt");
    (wv, ss)
}

#[allow(dead_code)]
fn reference_tool(name: &str) -> std::path::PathBuf {
    let exe = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    let local = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testing/wavicle/tools")
        .join(&exe);
    if local.exists() {
        return local;
    }
    let finder = if cfg!(windows) { "where" } else { "which" };
    if let Ok(out) = std::process::Command::new(finder).arg(name).output()
        && out.status.success()
        && let Some(line) = String::from_utf8_lossy(&out.stdout).lines().next()
    {
        let p = std::path::PathBuf::from(line.trim());
        if p.exists() {
            return p;
        }
    }
    local
}

const LOSSLESS_FIXTURES: &[&str] = &[
    "int16_mono",
    "int16_stereo",
    "int24_stereo",
    "int32_stereo",
    "int32_shifted_mono",
    "f32_mono",
    "f32_stereo",
    "false_stereo",
    "silence_stereo",
    "multiblock_int16_mono",
];

#[test]
fn scan_reproduces_reference_ss_fields_for_every_lossless_fixture() {
    for name in LOSSLESS_FIXTURES {
        let (wv, ss) = fixture(name);
        let golden = parse_golden(&ss);
        let info = StreamInfo::scan(&wv).unwrap_or_else(|e| panic!("{name}: scan failed: {e}"));

        assert_eq!(info.bits_per_sample, golden.bits, "{name}: bits");
        assert_eq!(info.is_float, golden.is_float, "{name}: float");
        assert_eq!(info.channels, golden.channels, "{name}: channels");
        assert_eq!(info.sample_rate, golden.sample_rate, "{name}: rate");
        assert_eq!(info.lossless, golden.lossless, "{name}: modality");
        assert!(info.lossless, "{name}: all these fixtures are lossless");

        let total = info
            .total_samples
            .unwrap_or_else(|| panic!("{name}: first block should declare total samples"));
        assert_eq!(
            render_duration(total, info.sample_rate),
            golden.duration,
            "{name}: duration (total_samples {total})"
        );
        assert_eq!(info.version, 0x410, "{name}: reference stamps 0x410");
    }
}

#[test]
fn multiblock_stream_has_more_than_one_block() {
    let (wv, _) = fixture("multiblock_int16_mono");
    let info = StreamInfo::scan(&wv).expect("scan");
    assert!(
        info.block_count > 1,
        "expected multiple blocks, got {}",
        info.block_count
    );
    assert_eq!(info.total_samples, Some(20000));
}

#[test]
fn single_block_fixtures_scan_as_one_block() {
    let (wv, _) = fixture("int16_stereo");
    assert_eq!(StreamInfo::scan(&wv).expect("scan").block_count, 1);
}

#[test]
fn decode_matches_reference_raw_output_for_every_int_fixture() {
    let cases: &[(&str, usize)] = &[
        ("int16_mono", 2),
        ("int16_stereo", 2),
        ("false_stereo", 2),
        ("silence_stereo", 2),
        ("multiblock_int16_mono", 2),
        ("int24_stereo", 3),
        ("int32_stereo", 4),
        ("int32_shifted_mono", 4),
    ];
    for &(name, bytes) in cases {
        let (wv, _) = fixture(name);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let golden_bytes =
            std::fs::read(dir.join(format!("{name}.decoded.raw"))).expect("decode golden");
        let golden: Vec<i32> = match bytes {
            2 => golden_bytes
                .chunks_exact(2)
                .map(|b| i32::from(i16::from_le_bytes([b[0], b[1]])))
                .collect(),
            3 => golden_bytes
                .chunks_exact(3)
                .map(|b| i32::from_le_bytes([b[0], b[1], b[2], 0]) << 8 >> 8)
                .collect(),
            4 => golden_bytes
                .chunks_exact(4)
                .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect(),
            _ => unreachable!(),
        };

        let decoded =
            wavicle::decode_stream(&wv).unwrap_or_else(|e| panic!("{name}: decode failed: {e}"));

        assert_eq!(
            decoded.samples.len(),
            golden.len(),
            "{name}: sample count (ours {} vs reference {})",
            decoded.samples.len(),
            golden.len()
        );
        if let Some((i, (ours, theirs))) = decoded
            .samples
            .iter()
            .zip(golden.iter())
            .enumerate()
            .find(|(_, (a, b))| a != b)
        {
            panic!("{name}: first mismatch at sample {i}: ours {ours}, reference {theirs}");
        }
    }
}

#[test]
fn float_decode_is_bit_exact_and_blake3_stable() {
    for name in ["f32_mono", "f32_stereo", "f32_specials_mono"] {
        let (wv, _) = fixture(name);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let golden = std::fs::read(dir.join(format!("{name}.decoded.raw"))).expect("golden");

        let decoded =
            wavicle::decode_stream(&wv).unwrap_or_else(|e| panic!("{name}: decode failed: {e}"));
        assert!(decoded.is_float, "{name}: should report float");
        assert_eq!(decoded.bits_per_sample, 32, "{name}: 32-bit");

        let ours: Vec<u8> = decoded
            .samples
            .iter()
            .flat_map(|s| (*s as u32).to_le_bytes())
            .collect();
        assert_eq!(ours.len(), golden.len(), "{name}: byte length");

        for (i, (a, b)) in ours.chunks_exact(4).zip(golden.chunks_exact(4)).enumerate() {
            if a != b {
                let ab = u32::from_le_bytes(a.try_into().unwrap());
                let bb = u32::from_le_bytes(b.try_into().unwrap());
                panic!("{name}: sample {i} bits differ: ours {ab:#010x}, reference {bb:#010x}");
            }
        }

        assert_eq!(
            blake3::hash(&ours),
            blake3::hash(&golden),
            "{name}: BLAKE3 identity must survive the round trip"
        );
    }
}

#[test]
fn decode_never_panics_on_arbitrary_or_mutated_bytes() {
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    };

    for _ in 0..2000 {
        let len = (next() % 400) as usize;
        let buf: Vec<u8> = (0..len).map(|_| (next() & 0xff) as u8).collect();
        let _ = wavicle::decode_stream(&buf);
        let _ = wavicle::StreamInfo::scan(&buf);
    }

    for _ in 0..2000 {
        let len = 32 + (next() % 400) as usize;
        let mut buf: Vec<u8> = (0..len).map(|_| (next() & 0xff) as u8).collect();
        buf[0..4].copy_from_slice(b"wvpk");
        let _ = wavicle::decode_stream(&buf);
        let _ = wavicle::StreamInfo::scan(&buf);
    }

    let (valid, _) = fixture("f32_stereo");
    for _ in 0..4000 {
        let mut buf = valid.clone();
        let i = (next() as usize) % buf.len();
        buf[i] ^= (next() & 0xff) as u8;
        let j = (next() as usize) % buf.len();
        buf[j] = buf[j].wrapping_add(1);
        let _ = wavicle::decode_stream(&buf);
    }

    for len in 0..valid.len().min(2000) {
        let _ = wavicle::decode_stream(&valid[..len]);
        let _ = wavicle::StreamInfo::scan(&valid[..len]);
    }
}

#[test]
fn corrupt_audio_fails_the_crc_hard() {
    let (mut wv, _) = fixture("int16_stereo");
    let target = wv.len() / 2;
    wv[target] ^= 0x10;
    match wavicle::decode_stream(&wv) {
        Err(_) => {}
        Ok(_) => panic!("corrupted stream decoded without error"),
    }
}

#[test]
fn hybrid_stream_is_rejected_as_out_of_scope() {
    let (wv, ss) = fixture("hybrid_lossy_int16_stereo");
    assert!(
        !parse_golden(&ss).lossless,
        "golden confirms the fixture really is hybrid"
    );
    match StreamInfo::scan(&wv) {
        Err(Error::OutOfScope(Scope::Hybrid)) => {}
        other => panic!("expected OutOfScope(Hybrid), got {other:?}"),
    }
}

#[test]
fn synthetic_headers_reject_bad_version_and_dsd() {
    let (wv, _) = fixture("int16_mono");

    let mut old = wv.clone();
    old[8..10].copy_from_slice(&0x310u16.to_le_bytes());
    match StreamInfo::scan(&old) {
        Err(Error::UnsupportedVersion(0x310)) => {}
        other => panic!("expected UnsupportedVersion, got {other:?}"),
    }

    let mut dsd = wv.clone();
    dsd[27] |= 0x80;
    match StreamInfo::scan(&dsd) {
        Err(Error::OutOfScope(Scope::Dsd)) => {}
        other => panic!("expected OutOfScope(Dsd), got {other:?}"),
    }

    let mut junk = wv;
    junk[0] = b'x';
    assert!(matches!(StreamInfo::scan(&junk), Err(Error::BadMagic(_))));
}

#[cfg(feature = "encode")]
#[path = "conformance/encoding.rs"]
mod encoding;
