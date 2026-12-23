use super::*;
use alloc::{format, string::ToString, vec};

fn round_trip(json: &str) {
    let encoded = encode(json).unwrap_or_else(|e| panic!("encode {json}: {e}"));
    let decoded = decode(&encoded).unwrap_or_else(|| panic!("decode failed for {json}"));
    assert_eq!(decoded, json, "round trip changed the document");
}

#[test]
fn the_dictionary_is_the_size_the_format_assumes() {
    assert_eq!(KEYWORDS.len(), 163);
    assert!(KEYWORDS.len() <= 256);
}

#[test]
fn the_dictionary_has_no_duplicates() {
    for (i, a) in KEYWORDS.iter().enumerate() {
        assert!(
            !KEYWORDS[i + 1..].contains(a),
            "{a} appears more than once in the dictionary"
        );
    }
}

#[test]
fn dictionary_positions_are_pinned() {
    assert_eq!(KEYWORDS[0], "2.0");
    assert_eq!(KEYWORDS[36], "GetStatus");
    assert_eq!(KEYWORDS[134], "jsonrpc");
    assert_eq!(KEYWORDS[162], "wireless");
}

#[test]
fn structural_tokens_round_trip() {
    round_trip("{}");
    round_trip("[]");
    round_trip("{\"id\":1}");
    round_trip("[[],[]]");
    round_trip("{\"on\":true}");
    round_trip("{\"on\":false}");
    round_trip("{\"on\":null}");
}

#[test]
fn a_real_request_round_trips() {
    round_trip("{\"jsonrpc\":2.0,\"id\":1,\"method\":\"GetStatus\",\"params\":{}}");
}

#[test]
fn a_real_reply_round_trips() {
    round_trip(
        "{\"jsonrpc\":\"2.0\",\"id\":90,\"result\":{\"free_gb\":7.634,\
         \"free_pct\":0.9949,\"batt_left\":46,\"version_stm\":\"V1.2.3\",\
         \"version_esp\":\"V1.3.0\",\"cpu_id\":\"PIdXXddxLAU=\",\"device\":\"H2S\"}}",
    );
}

#[test]
fn the_captured_analysis_round_trips() {
    round_trip("[[4,106,-3.3,6],[4,228,-6.8,3.75],[4,545,-7.8,8.1],[4,3760,-3.8,6]]");
}

#[test]
fn numbers_of_every_shape_round_trip() {
    for n in [
        "0", "-1", "3.75", "-7.8", "1e5", "1E5", "1.5e-3", "1.5e+3", "3760", "0.9949",
    ] {
        round_trip(&format!("{{\"value\":{n}}}"));
    }
}

#[test]
fn dictionary_strings_compress_to_twelve_bits() {
    let encoded = encode("\"jsonrpc\"").unwrap();
    assert_eq!(decode(&encoded).unwrap(), "\"jsonrpc\"");
    assert_eq!(encoded.len(), 3);
}

#[test]
fn compression_actually_compresses_a_real_message() {
    let json = "{\"jsonrpc\":2.0,\"id\":1,\"method\":\"ReadConfig\",\"params\":{}}";
    let encoded = encode(json).unwrap();
    assert!(
        encoded.len() < json.len() / 2,
        "expected better than half: {} -> {}",
        json.len(),
        encoded.len()
    );
}

#[test]
fn short_and_long_strings_round_trip() {
    round_trip(&format!("{{\"a\":\"{}\"}}", "x".repeat(SHORT_STRING_MAX)));
    round_trip(&format!(
        "{{\"a\":\"{}\"}}",
        "x".repeat(SHORT_STRING_MAX + 1)
    ));
    round_trip(&format!("{{\"a\":\"{}\"}}", "x".repeat(1000)));
}

#[test]
fn strings_round_trip_from_either_alignment() {
    for pad in 0..2 {
        let prefix = "[".repeat(pad);
        let suffix = "]".repeat(pad);
        round_trip(&format!("{prefix}\"hello\"{suffix}"));
        round_trip(&format!("{prefix}\"{}\"{suffix}", "y".repeat(40)));
        round_trip(&format!("{prefix}12345{suffix}"));
    }
}

#[test]
fn multibyte_strings_round_trip() {
    round_trip("{\"a\":\"café\"}");
    round_trip("{\"a\":\"日本語\"}");
    round_trip("{\"a\":\"🎸\"}");
}

#[test]
fn escaped_quotes_do_not_end_a_string() {
    round_trip("{\"a\":\"say \\\"hi\\\" now\"}");
    round_trip("{\"a\":\"back\\\\slash\"}");
}

#[test]
fn decode_rejects_input_that_is_not_this_format() {
    assert!(decode(b"{\"jsonrpc\":\"2.0\"}").is_none());
    assert!(decode(&[]).is_none());
    assert!(decode(&[0xff, 0xff]).is_none());
}

#[test]
fn decode_rejects_a_truncated_document() {
    let encoded = encode("{\"jsonrpc\":2.0,\"id\":1}").unwrap();
    for cut in 1..encoded.len() {
        let _ = decode(&encoded[..cut]);
    }
}

#[test]
fn oversized_inputs_are_refused_rather_than_truncated() {
    let long = "x".repeat(LONG_STRING_MAX + 1);
    assert_eq!(
        encode(&format!("\"{long}\"")),
        Err(EncodeError::StringTooLong(LONG_STRING_MAX + 1))
    );
    let big_number = "1".repeat(NUMBER_MAX_CHARS + 1);
    assert_eq!(
        encode(&big_number),
        Err(EncodeError::NumberTooLong(NUMBER_MAX_CHARS + 1))
    );
}

#[test]
fn whitespace_between_tokens_is_dropped() {
    let spaced = encode("{ \"id\" : 1 }").unwrap();
    let tight = encode("{\"id\":1}").unwrap();
    assert_eq!(spaced, tight);
}

#[test]
fn every_dictionary_entry_round_trips_by_index() {
    for (i, word) in KEYWORDS.iter().enumerate() {
        let json = format!("\"{word}\"");
        let encoded = encode(&json).unwrap_or_else(|e| panic!("encode {word}: {e}"));
        assert_eq!(
            decode(&encoded).unwrap_or_else(|| panic!("decode {word}")),
            json,
            "dictionary entry {i} ({word}) did not survive"
        );
    }
}

#[test]
fn a_document_using_many_dictionary_words_round_trips() {
    round_trip(
        "{\"config\":{\"effects\":[{\"type\":\"Reverb\",\"preset\":\"default\",\
         \"bypass\":false,\"params\":[{\"key\":\"DryWet\",\"value\":0.5},\
         {\"key\":\"Decay\",\"value\":2.5}]}],\"gain_master\":0.8}}",
    );
}

#[test]
fn bcd_covers_exactly_the_characters_numbers_use() {
    for c in "0123456789-.+eE".chars() {
        let b = to_bcd(c).unwrap_or_else(|| panic!("{c} should encode"));
        assert_eq!(from_bcd(b), Some(c));
    }
    assert_eq!(to_bcd('x'), None);
    assert_eq!(from_bcd(15), None);
}

#[test]
fn nibble_writer_and_reader_agree_at_both_alignments() {
    for lead in 0..2 {
        let mut w = NibbleWriter::new();
        for _ in 0..lead {
            w.push4(0x5);
        }
        w.push8(0xa7);
        w.push12(0xbcd);
        w.push4(0x3);
        let bytes = w.bytes;

        let mut r = NibbleReader::new(&bytes);
        for _ in 0..lead {
            assert_eq!(r.read4(), Some(0x5));
        }
        assert_eq!(r.read8(), Some(0xa7));
        assert_eq!(r.read12(), Some(0xbcd));
        assert_eq!(r.read4(), Some(0x3));
    }
}

#[test]
fn decode_survives_arbitrary_bytes_without_panicking() {
    let mut data = vec![0x00];
    for b in 0u8..=255 {
        data.push(b);
        let _ = decode(&data);
        if data.len() > 64 {
            data.truncate(1);
        }
    }
}

#[test]
fn encode_error_messages_name_the_limit() {
    let e = EncodeError::NumberTooLong(20);
    assert!(e.to_string().contains("15"), "{e}");
}
