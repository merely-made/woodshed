use alloc::{string::String, vec::Vec};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum LltCode {
    Abort,
    Ok,
    Done,
    Timeout,
    Overload,
    Malformed,
    MissingChunk,
    WrongMid,
    WrongOid,
}

impl LltCode {
    pub fn is_continue(self) -> bool {
        matches!(self, LltCode::Ok)
    }

    pub fn is_terminal_success(self) -> bool {
        matches!(self, LltCode::Done)
    }
}

impl From<LltCode> for u8 {
    fn from(code: LltCode) -> u8 {
        match code {
            LltCode::Abort => 0,
            LltCode::Ok => 1,
            LltCode::Done => 2,
            LltCode::Timeout => 3,
            LltCode::Overload => 4,
            LltCode::Malformed => 5,
            LltCode::MissingChunk => 6,
            LltCode::WrongMid => 7,
            LltCode::WrongOid => 8,
        }
    }
}

impl TryFrom<u8> for LltCode {
    type Error = LltError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        Ok(match value {
            0 => LltCode::Abort,
            1 => LltCode::Ok,
            2 => LltCode::Done,
            3 => LltCode::Timeout,
            4 => LltCode::Overload,
            5 => LltCode::Malformed,
            6 => LltCode::MissingChunk,
            7 => LltCode::WrongMid,
            8 => LltCode::WrongOid,
            other => return Err(LltError::UnknownCode(other)),
        })
    }
}

#[derive(Debug, Clone, Serialize)]
struct Frame<'a> {
    #[serde(rename = "n", skip_serializing_if = "Option::is_none")]
    filename: Option<&'a str>,
    #[serde(rename = "oid")]
    object_id: i64,
    #[serde(rename = "mid")]
    message_id: u32,
    #[serde(rename = "s", skip_serializing_if = "Option::is_none")]
    size: Option<usize>,
    #[serde(rename = "d")]
    data: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Ack {
    #[serde(rename = "oid")]
    pub object_id: i64,
    #[serde(rename = "mid")]
    pub message_id: u32,
    #[serde(rename = "result")]
    pub code: LltCode,
}

impl Ack {
    pub fn parse(text: &str) -> Option<Ack> {
        serde_json::from_str(text.trim()).ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outbound {
    Direct(String),
    Chunked(Vec<String>),
}

impl Outbound {
    pub fn frames(&self) -> &[String] {
        match self {
            Outbound::Direct(s) => core::slice::from_ref(s),
            Outbound::Chunked(v) => v.as_slice(),
        }
    }

    pub fn is_chunked(&self) -> bool {
        matches!(self, Outbound::Chunked(_))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LltError {
    WriteLenTooSmall {
        needed: usize,
        got: usize,
    },
    UnknownCode(u8),
    Serialize,
}

impl core::fmt::Display for LltError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            LltError::WriteLenTooSmall { needed, got } => write!(
                f,
                "max write length {got} is too small for an LLT frame; need at least {needed}"
            ),
            LltError::UnknownCode(c) => write!(f, "unknown LLT status code {c}"),
            LltError::Serialize => write!(f, "failed to serialize an LLT frame"),
        }
    }
}

impl core::error::Error for LltError {}

pub fn frame_message(
    message: &str,
    object_id: i64,
    max_write_len: usize,
) -> Result<Outbound, LltError> {
    if message.len() <= max_write_len {
        return Ok(Outbound::Direct(String::from(message)));
    }

    let overhead = frame_overhead(object_id, message.len())?;
    let needed = overhead + 6;
    if max_write_len < needed {
        return Err(LltError::WriteLenTooSmall {
            needed,
            got: max_write_len,
        });
    }

    let budget = max_write_len - overhead;
    let total = message.len();
    let mut frames = Vec::new();
    let mut rest = message;
    let mut message_id: u32 = 1;

    while !rest.is_empty() {
        let mut take = rest
            .char_indices()
            .nth(budget)
            .map_or(rest.len(), |(i, _)| i);

        let (encoded, consumed) = loop {
            let slice = &rest[..take];
            let frame = Frame {
                filename: None,
                object_id,
                message_id,
                size: Some(total),
                data: slice,
            };
            let mut encoded = serde_json::to_string(&frame).map_err(|_| LltError::Serialize)?;
            encoded.push('\n');

            if encoded.len() <= max_write_len {
                break (encoded, take);
            }

            take = match rest[..take].char_indices().next_back() {
                Some((i, _)) => i,
                None => {
                    return Err(LltError::WriteLenTooSmall {
                        needed: encoded.len(),
                        got: max_write_len,
                    });
                }
            };
        };

        frames.push(encoded);
        rest = &rest[consumed..];
        message_id += 1;
    }

    Ok(Outbound::Chunked(frames))
}

fn frame_overhead(object_id: i64, total: usize) -> Result<usize, LltError> {
    let probe = Frame {
        filename: None,
        object_id,
        message_id: u32::MAX,
        size: Some(total),
        data: "",
    };
    let encoded = serde_json::to_string(&probe).map_err(|_| LltError::Serialize)?;
    Ok(encoded.len() + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    fn reassemble(frames: &[String]) -> String {
        let mut out = String::new();
        for (i, frame) in frames.iter().enumerate() {
            let v: serde_json::Value = serde_json::from_str(frame.trim_end()).unwrap();
            assert_eq!(
                v["mid"].as_u64().unwrap(),
                (i + 1) as u64,
                "frame sequence must be 1-based and contiguous"
            );
            out.push_str(v["d"].as_str().unwrap());
        }
        out
    }

    #[test]
    fn short_messages_skip_llt_entirely() {
        let msg = r#"{"jsonrpc":"2.0","id":1,"method":"GetStatus"}"#;
        let out = frame_message(msg, 1, 514).unwrap();
        assert_eq!(out, Outbound::Direct(msg.to_string()));
        assert!(!out.is_chunked());
        assert_eq!(out.frames().len(), 1);
    }

    #[test]
    fn a_message_exactly_at_the_limit_is_not_chunked() {
        let msg = "x".repeat(64);
        assert!(!frame_message(&msg, 1, 64).unwrap().is_chunked());
        assert!(frame_message(&msg, 1, 63).unwrap().is_chunked());
    }

    #[test]
    fn chunks_reassemble_to_the_original() {
        let msg = "y".repeat(4000);
        let out = frame_message(&msg, 7, 514).unwrap();
        assert!(out.is_chunked());
        assert_eq!(reassemble(out.frames()), msg);
    }

    #[test]
    fn escaping_heavy_payloads_still_fit_every_frame() {
        let msg = r#"{"a":"\"\\\"","b":"\\\\","c":"quoted \"thing\" and \\slash\\"}"#.repeat(80);
        let max = 200;
        let out = frame_message(&msg, 3, max).unwrap();

        assert!(out.is_chunked());
        for frame in out.frames() {
            assert!(
                frame.len() <= max,
                "frame of {} bytes exceeds the {max}-byte write length: {frame}",
                frame.len()
            );
        }
        assert_eq!(reassemble(out.frames()), msg);
    }

    #[test]
    fn control_characters_still_fit_every_frame() {
        let msg = "\u{1}\u{2}\u{1f}".repeat(300);
        let max = 120;
        let out = frame_message(&msg, 4, max).unwrap();
        for frame in out.frames() {
            assert!(frame.len() <= max, "frame exceeded write length: {frame}");
        }
        assert_eq!(reassemble(out.frames()), msg);
    }

    #[test]
    fn multibyte_characters_are_never_split() {
        let msg = "é日🎸".repeat(400);
        let out = frame_message(&msg, 5, 150).unwrap();
        for frame in out.frames() {
            assert!(frame.len() <= 150);
            let _: serde_json::Value = serde_json::from_str(frame.trim_end()).unwrap();
        }
        assert_eq!(reassemble(out.frames()), msg);
    }

    #[test]
    fn every_frame_carries_the_total_size() {
        let msg = "z".repeat(2000);
        let out = frame_message(&msg, 9, 300).unwrap();
        for frame in out.frames() {
            let v: serde_json::Value = serde_json::from_str(frame.trim_end()).unwrap();
            assert_eq!(v["s"].as_u64().unwrap(), 2000);
            assert_eq!(v["oid"].as_i64().unwrap(), 9);
        }
    }

    #[test]
    fn frames_end_with_a_newline() {
        let out = frame_message(&"q".repeat(1000), 1, 200).unwrap();
        for frame in out.frames() {
            assert!(frame.ends_with('\n'), "frame is not newline-terminated");
        }
    }

    #[test]
    fn refuses_a_write_length_that_could_never_fit() {
        let err = frame_message(&"a".repeat(500), 1, 20).unwrap_err();
        assert!(matches!(err, LltError::WriteLenTooSmall { .. }));
    }

    #[test]
    fn status_codes_round_trip() {
        for raw in 0u8..=8 {
            let code = LltCode::try_from(raw).unwrap();
            assert_eq!(u8::from(code), raw);
        }
        assert_eq!(LltCode::try_from(9), Err(LltError::UnknownCode(9)));
    }

    #[test]
    fn only_ok_continues_a_transfer() {
        assert!(LltCode::Ok.is_continue());
        assert!(!LltCode::Done.is_continue());
        assert!(LltCode::Done.is_terminal_success());
        for code in [
            LltCode::Abort,
            LltCode::Timeout,
            LltCode::Overload,
            LltCode::Malformed,
            LltCode::MissingChunk,
            LltCode::WrongMid,
            LltCode::WrongOid,
        ] {
            assert!(!code.is_continue());
            assert!(!code.is_terminal_success());
        }
    }

    #[test]
    fn acks_parse_and_non_acks_are_declined() {
        let ack = Ack::parse(r#"{"oid":7,"mid":2,"result":1}"#).unwrap();
        assert_eq!(
            ack,
            Ack {
                object_id: 7,
                message_id: 2,
                code: LltCode::Ok
            }
        );

        assert!(Ack::parse(r#"{"jsonrpc":"2.0","id":7,"result":{"battLeft":0.9}}"#).is_none());
        assert!(Ack::parse(r#"{"oid":7,"mid":2,"result":42}"#).is_none());
        assert!(Ack::parse("not json at all").is_none());
    }
}
