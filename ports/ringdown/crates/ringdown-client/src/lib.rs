use std::time::Duration;

use ringdown::{
    effects::{BankSpec, Effect, ParamError},
    handshake::Banner,
    link::Link,
    llt::{self, Ack, LltCode},
    llt2,
    plan::{self, Call, Edit},
    profile::{Profile, ProfileError},
    rpc::{self, Method, RequestIds, Response, Status},
};
use serde_json::Value;
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

const ACK_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum TransportError {
    #[error("link error: {0}")]
    Link(String),

    #[error("no bluetooth adapter found")]
    NoAdapter,

    #[error("no guitar found while scanning for {0:?}")]
    NotFound(Duration),

    #[error("connected device is missing the {0} characteristic")]
    MissingCharacteristic(&'static str),

    #[error("{}", timeout_message(.waited, .heard))]
    Timeout {
        waited: Duration,
        heard: Vec<String>,
    },

    #[error("device rejected frame {frame} of a split message: {code:?}")]
    ChunkRejected {
        frame: u32,
        code: LltCode,
    },

    #[error("framing failed: {0}")]
    Framing(#[from] llt::LltError),

    #[error("LLT2 framing failed: {0}")]
    Framing2(#[from] llt2::Llt2Error),

    #[error("rpc failed: {0}")]
    Rpc(#[from] rpc::RpcError),

    #[error(
        "{method} refused: it wedges the instrument's RPC handler until the guitar is \
         power-cycled (H18); Guitar::allow_wedging_calls sends it anyway"
    )]
    Refused {
        method: String,
    },

    #[error("refused before the wire: {0}")]
    Param(#[from] ParamError),

    #[error("refused by the shadow profile: {0}")]
    Profile(#[from] ProfileError),

    #[error("refused: the owner is listening, and a write now would void the comparison")]
    Listening,

    #[error("device sent an unrecognised version banner: {0:?}")]
    BadBanner(String),

    #[error("{0}")]
    Shape(String),

    #[error("file failed its checksum: device said {expected:#010x}, got {actual:#010x}")]
    ChecksumMismatch {
        expected: u32,
        actual: u32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileInfo {
    pub size: u64,
    pub crc32: u32,
}

pub const MAX_FILE_CHUNK: usize = 200;

const _: () = assert!(MAX_FILE_CHUNK * 2 < ASSUMED_WRITE_LEN);

fn split_numbered(path: &str) -> Option<(&str, u32, &str)> {
    let dot = path.rfind('.').unwrap_or(path.len());
    let (body, ext) = path.split_at(dot);
    let digits_start = body
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_ascii_digit())
        .last()
        .map(|(i, _)| i)?;
    let number = body[digits_start..].parse().ok()?;
    Some((&body[..digits_start], number, ext))
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

pub const WEDGING_METHODS: &[&str] = &["ReadConfig"];

#[derive(Debug, Clone, PartialEq)]
pub struct Sent {
    pub id: i64,
    pub reply: Value,
}

impl Sent {
    pub fn parsed(&self) -> bool {
        self.reply == Value::Bool(true)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Restored {
    pub drained: usize,
    pub expected: usize,
    pub pushed: usize,
}

pub const MAX_DRAIN: usize = 128;

pub struct Guitar<L: Link> {
    link: L,
    ids: RequestIds,
    write_len: usize,
    request_timeout: Duration,
    trace: bool,
    transport: Transport,
    allow_wedging: bool,
    listening: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Llt,
    Llt2,
}

impl<L: Link> Guitar<L>
where
    L::Error: std::fmt::Display,
{
    pub fn over(link: L, transport: Transport) -> Guitar<L> {
        let write_len = link.write_len_hint().unwrap_or(ASSUMED_WRITE_LEN);
        Guitar {
            link,
            ids: RequestIds::new(),
            write_len,
            request_timeout: REQUEST_TIMEOUT,
            trace: false,
            transport,
            allow_wedging: false,
            listening: false,
        }
    }

    fn link_err(e: L::Error) -> TransportError {
        TransportError::Link(e.to_string())
    }

    pub fn write_len(&self) -> usize {
        self.write_len
    }

    pub fn set_trace(&mut self, on: bool) {
        self.trace = on;
    }

    pub fn allow_wedging_calls(&mut self) {
        self.allow_wedging = true;
    }

    pub fn set_listening(&mut self, on: bool) {
        self.listening = on;
    }

    pub fn link(&self) -> &L {
        &self.link
    }

    pub async fn listen(&mut self, duration: Duration) -> Vec<String> {
        let deadline = tokio::time::Instant::now() + duration;
        let mut heard = Vec::new();
        while let Some(bytes) = self.next_notification(deadline).await {
            heard.push(render(&bytes));
        }
        heard
    }

    pub async fn write_raw(&self, bytes: &[u8], with_response: bool) -> Result<(), TransportError> {
        self.link
            .write(bytes, with_response)
            .await
            .map_err(Self::link_err)
    }

    pub fn set_request_timeout(&mut self, timeout: Duration) {
        self.request_timeout = timeout;
    }

    pub fn transport(&self) -> Transport {
        self.transport
    }

    pub fn set_transport(&mut self, transport: Transport) {
        self.transport = transport;
    }

    pub fn set_write_len(&mut self, len: usize) {
        self.write_len = len;
    }

    pub async fn banner(&self) -> Result<Banner, TransportError> {
        let raw = self.link.read_response().await.map_err(Self::link_err)?;
        let text = String::from_utf8_lossy(&raw).into_owned();
        Banner::parse(&text).ok_or(TransportError::BadBanner(text))
    }

    pub async fn call(&mut self, method: Method, params: Value) -> Result<Value, TransportError> {
        self.call_named(method.wire_name(), params).await
    }

    pub async fn call_named(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<Value, TransportError> {
        Ok(self.call_raw(method, params).await?.1)
    }

    async fn call_raw(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<(i64, Value), TransportError> {
        if !self.allow_wedging
            && WEDGING_METHODS
                .iter()
                .any(|m| m.eq_ignore_ascii_case(method))
        {
            return Err(TransportError::Refused {
                method: method.to_string(),
            });
        }
        let id = self.ids.next_id();
        let encoded = serde_json::to_string(&serde_json::json!({
            "jsonrpc": ringdown::rpc::JSONRPC_VERSION,
            "id": id,
            "method": method,
            "params": params,
        }))
        .map_err(|e| rpc::RpcError::Encode(e.to_string()))?;

        match self.transport {
            Transport::Llt => self.send_llt(&encoded, id).await?,
            Transport::Llt2 => self.send_llt2(&encoded, id).await?,
        }

        let response = self.await_response(id).await?;
        Ok((id, response.into_result()?))
    }

    async fn send_llt(&mut self, encoded: &str, id: i64) -> Result<(), TransportError> {
        let outbound = llt::frame_message(encoded, id, self.write_len)?;
        let chunked = outbound.is_chunked();
        let frames: Vec<Vec<u8>> = outbound
            .frames()
            .iter()
            .map(|f| f.as_bytes().to_vec())
            .collect();

        for (index, frame) in frames.iter().enumerate() {
            self.write_frame(frame).await?;
            if chunked {
                let frame_no = (index + 1) as u32;
                let ack = self.await_llt_ack(id, frame_no).await?;
                if !ack.code.is_continue() && !ack.code.is_terminal_success() {
                    return Err(TransportError::ChunkRejected {
                        frame: frame_no,
                        code: ack.code,
                    });
                }
            }
        }
        Ok(())
    }

    async fn send_llt2(&mut self, encoded: &str, id: i64) -> Result<(), TransportError> {
        let object_id = id as u8;
        let outbound = llt2::prepare(encoded, object_id, self.write_len)?;
        let framed = outbound.is_framed();
        let frames = outbound.frames().to_vec();

        for (index, frame) in frames.iter().enumerate() {
            self.write_frame(frame).await?;
            if framed {
                let frame_no = (index + 1) as u16;
                let ack = self.await_llt2_ack(object_id, frame_no).await?;
                if !ack.code.is_continue() && !ack.code.is_terminal_success() {
                    return Err(TransportError::ChunkRejected {
                        frame: u32::from(frame_no),
                        code: ack.code,
                    });
                }
            }
        }
        Ok(())
    }

    async fn write_frame(&self, bytes: &[u8]) -> Result<(), TransportError> {
        if self.trace {
            eprintln!("      -> {} bytes", bytes.len());
        }
        self.link.write(bytes, true).await.map_err(Self::link_err)?;
        Ok(())
    }

    pub async fn drain(&mut self, window: Duration) -> Vec<String> {
        self.listen(window).await
    }

    pub async fn status(&mut self) -> Result<Status, TransportError> {
        let value = self.call(Method::GetStatus, rpc::params::none()).await?;
        Ok(serde_json::from_value(value).map_err(|e| rpc::RpcError::Decode(e.to_string()))?)
    }

    pub async fn send(&mut self, call: Call) -> Result<Sent, TransportError> {
        if self.listening {
            return Err(TransportError::Listening);
        }
        let (id, reply) = self.call_raw(call.method.wire_name(), call.params).await?;
        Ok(Sent { id, reply })
    }

    pub async fn add_effect(&mut self, slot: i64, effect: &Effect) -> Result<Sent, TransportError> {
        self.send(plan::add_effect(slot, effect)).await
    }

    pub async fn update_effect(
        &mut self,
        slot: i64,
        index: i64,
        effect: &Effect,
    ) -> Result<Sent, TransportError> {
        self.send(plan::update_effect(slot, index, effect)).await
    }

    pub async fn remove_effect(&mut self, slot: i64, index: i64) -> Result<Sent, TransportError> {
        self.send(plan::remove_effect(slot, index)).await
    }

    pub async fn move_effect(
        &mut self,
        slot: i64,
        from: i64,
        to: i64,
    ) -> Result<Sent, TransportError> {
        self.send(plan::move_effect(slot, from, to)).await
    }

    pub async fn switch_bank(&mut self, slot: i64) -> Result<Sent, TransportError> {
        self.send(plan::switch_bank(slot)).await
    }

    pub async fn set_bank_name(&mut self, slot: i64, name: &str) -> Result<Sent, TransportError> {
        self.send(plan::set_bank_name(slot, name)).await
    }

    pub async fn set_gain_bank(&mut self, slot: i64, gain_db: f32) -> Result<Sent, TransportError> {
        self.send(plan::set_gain_bank(slot, gain_db)).await
    }

    pub async fn sustain_killer(
        &mut self,
        slot: i64,
        killed: Option<bool>,
        reset: Option<bool>,
    ) -> Result<Sent, TransportError> {
        self.send(plan::sustain_killer(slot, killed, reset)).await
    }

    pub async fn move_bank(&mut self, from: i64, to: i64) -> Result<Sent, TransportError> {
        self.send(plan::move_bank(from, to)).await
    }

    pub async fn remove_bank(&mut self, slot: i64) -> Result<Sent, TransportError> {
        self.send(plan::remove_bank(slot)).await
    }

    pub async fn add_bank(&mut self, slot: i64, bank: &BankSpec) -> Result<Sent, TransportError> {
        self.send(plan::add_bank(slot, bank)).await
    }

    pub async fn start_metronome(
        &mut self,
        bpm: Option<i64>,
        num: Option<i64>,
        den: Option<i64>,
        bars: Option<i64>,
    ) -> Result<Sent, TransportError> {
        self.send(plan::start_metronome(bpm, num, den, bars)?).await
    }

    pub async fn update_metronome(
        &mut self,
        bpm: Option<i64>,
        num: Option<i64>,
        den: Option<i64>,
        bars: Option<i64>,
    ) -> Result<Sent, TransportError> {
        self.send(plan::update_metronome(bpm, num, den, bars)?)
            .await
    }

    pub async fn stop_metronome(&mut self) -> Result<Sent, TransportError> {
        self.send(plan::stop_metronome()).await
    }

    pub async fn edit(
        &mut self,
        profile: &mut Profile,
        edit: &Edit,
    ) -> Result<Sent, TransportError> {
        profile.check(edit)?;
        let sent = self.send(edit.call()).await?;
        if sent.parsed() {
            profile.apply(edit)?;
        }
        Ok(sent)
    }

    pub async fn drain_chain(&mut self, slot: i64) -> Result<usize, TransportError> {
        let mut count = 0;
        loop {
            if !self.send(plan::remove_effect(slot, 0)).await?.parsed() {
                return Ok(count);
            }
            count += 1;
            if count >= MAX_DRAIN {
                return Err(TransportError::Shape(format!(
                    "the chain in slot {slot} did not drain after {MAX_DRAIN} removals"
                )));
            }
        }
    }

    pub async fn push_bank(
        &mut self,
        slot: i64,
        bank: &BankSpec,
    ) -> Result<Vec<Sent>, TransportError> {
        let mut sent = Vec::new();
        for effect in &bank.chain {
            sent.push(self.send(plan::add_effect(slot, effect)).await?);
        }
        sent.push(self.send(plan::set_bank_name(slot, &bank.name)).await?);
        sent.push(self.send(plan::set_gain_bank(slot, bank.gain_db)).await?);
        if let Some(killed) = bank.sustain_killed {
            sent.push(
                self.send(plan::sustain_killer(slot, Some(killed), None))
                    .await?,
            );
        }
        Ok(sent)
    }

    pub async fn restore_bank(
        &mut self,
        slot: i64,
        bank: &BankSpec,
    ) -> Result<Restored, TransportError> {
        let drained = self.drain_chain(slot).await?;
        let pushed = self.push_bank(slot, bank).await?.len();
        Ok(Restored {
            drained,
            expected: bank.chain.len(),
            pushed,
        })
    }

    pub async fn file_info(&mut self, name: &str) -> Result<FileInfo, TransportError> {
        let reply = self
            .call_named("GetFileInfo", serde_json::json!({ "name": name }))
            .await?;
        let field = |key: &str| -> Result<u64, TransportError> {
            reply
                .get(key)
                .and_then(Value::as_u64)
                .ok_or_else(|| TransportError::Shape(format!("missing {key} in {reply}")))
        };
        Ok(FileInfo {
            size: field("size")?,
            crc32: field("crc32")? as u32,
        })
    }

    pub async fn next_recording_name(&mut self) -> Result<String, TransportError> {
        let reply = self
            .call_named("GetLastRecordingName", rpc::params::none())
            .await?;
        reply
            .as_str()
            .map(String::from)
            .ok_or_else(|| TransportError::Shape(format!("expected a path, got {reply}")))
    }

    pub async fn latest_recording_name(&mut self) -> Result<Option<String>, TransportError> {
        let next = self.next_recording_name().await?;
        let Some((stem, number, ext)) = split_numbered(&next) else {
            return Ok(None);
        };
        if number == 0 {
            return Ok(None);
        }
        let candidate = format!("{stem}{:04}{ext}", number - 1);
        match self.file_info(&candidate).await {
            Ok(_) => Ok(Some(candidate)),
            Err(TransportError::Rpc(rpc::RpcError::Device(_))) => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub async fn read_file_range(
        &mut self,
        name: &str,
        offset: u64,
        len: usize,
    ) -> Result<Vec<u8>, TransportError> {
        let reply = self
            .call_named(
                "DumpFile",
                serde_json::json!({ "name": name, "offset": offset, "size": len }),
            )
            .await?;
        let hex = reply
            .as_str()
            .ok_or_else(|| TransportError::Shape(format!("expected hex, got {reply}")))?;
        decode_hex(hex).ok_or_else(|| {
            TransportError::Shape(format!("reply was not hex ({} chars)", hex.len()))
        })
    }

    pub async fn read_file(
        &mut self,
        name: &str,
        chunk: usize,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<Vec<u8>, TransportError> {
        let info = self.file_info(name).await?;
        let chunk = chunk.clamp(1, MAX_FILE_CHUNK);
        let mut out = Vec::with_capacity(info.size as usize);

        while (out.len() as u64) < info.size {
            let remaining = info.size - out.len() as u64;
            let want = core::cmp::min(remaining, chunk as u64) as usize;
            let piece = self.read_file_range(name, out.len() as u64, want).await?;
            if piece.is_empty() {
                return Err(TransportError::Shape(format!(
                    "device returned nothing at offset {} of {}",
                    out.len(),
                    info.size
                )));
            }
            out.extend_from_slice(&piece);
            progress(out.len() as u64, info.size);
        }

        let actual = ringdown::crc32::compute(&out);
        if actual != info.crc32 {
            return Err(TransportError::ChecksumMismatch {
                expected: info.crc32,
                actual,
            });
        }
        Ok(out)
    }

    pub async fn disconnect(self) -> Result<(), TransportError> {
        self.link.disconnect().await.map_err(Self::link_err)
    }

    async fn await_llt_ack(&mut self, object_id: i64, frame: u32) -> Result<Ack, TransportError> {
        let deadline = tokio::time::Instant::now() + ACK_TIMEOUT;
        let mut heard = Vec::new();
        loop {
            let Some(bytes) = self.next_notification(deadline).await else {
                return Err(TransportError::Timeout {
                    waited: ACK_TIMEOUT,
                    heard,
                });
            };
            let text = String::from_utf8_lossy(&bytes).into_owned();
            if let Some(ack) = Ack::parse(&text) {
                if ack.object_id == object_id && ack.message_id == frame {
                    return Ok(ack);
                }
            }
            heard.push(render(&bytes));
        }
    }

    async fn await_llt2_ack(
        &mut self,
        object_id: u8,
        frame: u16,
    ) -> Result<llt2::Ack2, TransportError> {
        let deadline = tokio::time::Instant::now() + ACK_TIMEOUT;
        let mut heard = Vec::new();
        loop {
            let Some(bytes) = self.next_notification(deadline).await else {
                return Err(TransportError::Timeout {
                    waited: ACK_TIMEOUT,
                    heard,
                });
            };
            if let Some(ack) = llt2::Ack2::parse(&bytes)
                && ack.answers(object_id, frame)
            {
                return Ok(ack);
            }
            heard.push(render(&bytes));
        }
    }

    async fn await_response(&mut self, id: i64) -> Result<Response, TransportError> {
        let deadline = tokio::time::Instant::now() + self.request_timeout;
        let mut heard = Vec::new();
        loop {
            let Some(bytes) = self.next_notification(deadline).await else {
                return Err(TransportError::Timeout {
                    waited: self.request_timeout,
                    heard,
                });
            };

            let candidate = match ringdown::compress::decode(&bytes) {
                Some(json) => Some(json),
                None => core::str::from_utf8(&bytes).ok().map(String::from),
            };

            if let Some(text) = candidate {
                if Ack::parse(&text).is_none()
                    && let Ok(response) = Response::decode(&text)
                    && response.answers(id)
                {
                    return Ok(response);
                }
            }
            heard.push(render(&bytes));
        }
    }

    async fn next_notification(&mut self, deadline: tokio::time::Instant) -> Option<Vec<u8>> {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let bytes = self.link.next_notification(remaining).await?;
        if self.trace {
            eprintln!("      <- {} bytes: {}", bytes.len(), render(&bytes));
        }
        Some(bytes)
    }
}

fn render(bytes: &[u8]) -> String {
    if let Some(json) = ringdown::compress::decode(bytes) {
        return format!("[compressed] {json}");
    }
    match core::str::from_utf8(bytes) {
        Ok(text) => format!("{text:?}"),
        Err(_) => {
            let hex: Vec<String> = bytes.iter().take(32).map(|b| format!("{b:02x}")).collect();
            format!(
                "[binary] {}{}",
                hex.join(" "),
                if bytes.len() > 32 { " ..." } else { "" }
            )
        },
    }
}

fn timeout_message(waited: &Duration, heard: &[String]) -> String {
    if heard.is_empty() {
        format!("timed out after {waited:?}; the device sent nothing at all")
    } else {
        format!(
            "timed out after {waited:?}; the device sent {} message(s), none of which was the              expected reply: {heard:?}",
            heard.len()
        )
    }
}

pub const ASSUMED_WRITE_LEN: usize = 497;

#[cfg(any(test, feature = "test-support"))]
pub mod testing;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_numbered_recording_splits_for_stepping_back() {
        let (stem, n, ext) = split_numbered("/Loops/loop0032.wav").unwrap();
        assert_eq!(stem, "/Loops/loop");
        assert_eq!(n, 32);
        assert_eq!(ext, ".wav");
        assert_eq!(format!("{stem}{:04}{ext}", n - 1), "/Loops/loop0031.wav");
    }

    #[test]
    fn an_unnumbered_name_declines_rather_than_guessing() {
        assert!(split_numbered("/Loops/take.wav").is_none());
        assert!(split_numbered("/Loops/").is_none());
    }

    #[test]
    fn hex_replies_decode_and_bad_ones_are_refused() {
        assert_eq!(decode_hex("52494646").unwrap(), b"RIFF");
        assert_eq!(decode_hex("").unwrap(), Vec::<u8>::new());
        assert!(decode_hex("52494").is_none(), "odd length is not hex");
        assert!(decode_hex("52ZZ4646").is_none(), "non-hex digits");
    }

    use crate::testing::ScriptedLink;
    use ringdown::effects::EffectKind;

    fn guitar(results: impl IntoIterator<Item = Value>) -> Guitar<ScriptedLink> {
        Guitar::over(ScriptedLink::answering(results), Transport::Llt)
    }

    #[tokio::test]
    async fn read_config_is_refused_before_anything_is_written() {
        let mut g = guitar([Value::Bool(true)]);

        let err = g
            .call(Method::ReadConfig, rpc::params::none())
            .await
            .unwrap_err();
        assert!(
            matches!(err, TransportError::Refused { ref method } if method == "ReadConfig"),
            "{err}"
        );
        assert!(g.link().written().is_empty(), "nothing may reach the link");

        let err = g
            .call_named("readconfig", rpc::params::none())
            .await
            .unwrap_err();
        assert!(matches!(err, TransportError::Refused { .. }));
        assert!(format!("{err}").contains("allow_wedging_calls"), "{err}");

        g.allow_wedging_calls();
        let reply = g
            .call(Method::ReadConfig, rpc::params::none())
            .await
            .unwrap();
        assert_eq!(reply, Value::Bool(true));
        assert_eq!(g.link().written().len(), 1);
    }

    #[tokio::test]
    async fn a_typed_write_sends_the_planned_bytes_and_carries_the_reply() {
        let mut g = guitar([Value::Bool(true), Value::Bool(false)]);
        let octave = Effect::new(EffectKind::Pitch).with("Shift", -12.0).unwrap();

        let sent = g.add_effect(4, &octave).await.unwrap();
        assert_eq!(sent.id, 1);
        assert!(sent.parsed());
        assert_eq!(
            g.link().written()[0],
            r#"{"jsonrpc":2.0,"id":1,"method":"AddEffect","params":{"bank_num":4,"effect":{"preset":"default","type":"Pitch","bypass":false,"params":[{"key":"Shift","value":-12.0}]}}}"#
        );

        let sent = g.remove_effect(4, 0).await.unwrap();
        assert_eq!(sent.id, 2);
        assert!(!sent.parsed());
        assert_eq!(sent.reply, Value::Bool(false));
    }

    #[tokio::test]
    async fn a_refused_den_never_reaches_the_link() {
        let mut g = guitar([Value::Bool(true)]);
        let err = g
            .update_metronome(None, None, Some(8), None)
            .await
            .unwrap_err();
        assert!(
            matches!(err, TransportError::Param(ParamError::DenNotAccepted(8))),
            "{err}"
        );
        assert!(g.link().written().is_empty());

        let sent = g
            .update_metronome(Some(96), Some(6), Some(4), None)
            .await
            .unwrap();
        assert!(sent.parsed());
        assert!(g.link().written()[0].ends_with(r#""params":{"bpm":96,"num":6,"den":4}}"#));
    }

    #[tokio::test]
    async fn bank_methods_send_their_documented_params() {
        let mut g = guitar([Value::Bool(true), Value::Bool(true), Value::Bool(true)]);
        g.switch_bank(3).await.unwrap();
        g.set_bank_name(8, "ringdown").await.unwrap();
        g.add_bank(4, &BankSpec::new("octave")).await.unwrap();
        let w = g.link().written();
        assert!(
            w[0].ends_with(r#""method":"SwitchBank","params":{"bank_num":3}}"#),
            "{}",
            w[0]
        );
        assert!(
            w[1].ends_with(r#""method":"SetBankName","params":{"bank_num":8,"name":"ringdown"}}"#),
            "{}",
            w[1]
        );
        assert!(
            w[2].ends_with(r#""method":"AddBank","params":{"bank_num":4,"bank":{"name":"octave","gain":20.0,"effects":[],"fbk_onoff":true,"fbk_params":[]}}}"#),
            "{}",
            w[2]
        );
    }

    fn tremolo_slot() -> Profile {
        let mut p = Profile::empty();
        p.set_slot(4, Some(BankSpec::new("Tremolo"))).unwrap();
        p
    }

    #[tokio::test]
    async fn edit_applies_to_the_shadow_only_when_the_reply_parsed() {
        let mut g = guitar([Value::Bool(true), Value::Bool(false)]);
        let mut p = tremolo_slot();
        let octave = Effect::new(EffectKind::Pitch).with("Shift", -12.0).unwrap();
        let add = Edit::AddEffect {
            slot: 4,
            effect: octave.clone(),
        };

        assert!(g.edit(&mut p, &add).await.unwrap().parsed());
        assert_eq!(p.slot(4).unwrap().chain.len(), 1);

        assert!(!g.edit(&mut p, &add).await.unwrap().parsed());
        assert_eq!(
            p.slot(4).unwrap().chain.len(),
            1,
            "a refusal is not recorded"
        );

        let err = g
            .edit(
                &mut p,
                &Edit::AddEffect {
                    slot: 8,
                    effect: octave,
                },
            )
            .await
            .unwrap_err();
        assert!(
            matches!(err, TransportError::Profile(ProfileError::EmptySlot(8))),
            "{err}"
        );
        assert_eq!(
            g.link().written().len(),
            2,
            "the refused edit never reached the link"
        );
    }

    #[tokio::test]
    async fn restore_bank_drains_to_false_then_pushes_in_h33_order() {
        let mut g = guitar([
            Value::Bool(true),
            Value::Bool(true),
            Value::Bool(false),
            Value::Bool(true),
            Value::Bool(true),
            Value::Bool(true),
        ]);
        let bank = BankSpec::new("trem")
            .gain_db(-5.0)
            .with_effect(Effect::new(EffectKind::Pitch).with("Shift", -12.0).unwrap());

        let restored = g.restore_bank(4, &bank).await.unwrap();
        assert_eq!(
            restored,
            Restored {
                drained: 2,
                expected: 1,
                pushed: 3
            }
        );

        let methods: Vec<String> = g
            .link()
            .written()
            .iter()
            .map(|w| {
                let v: Value = serde_json::from_str(w).unwrap();
                v["method"].as_str().unwrap().to_string()
            })
            .collect();
        assert_eq!(
            methods,
            [
                "RemoveEffect",
                "RemoveEffect",
                "RemoveEffect",
                "AddEffect",
                "SetBankName",
                "SetGainBank"
            ]
        );
        assert!(g.link().written()[0].contains(r#""params":{"bank_num":4,"effect_num":0}"#));
    }

    #[tokio::test]
    async fn listening_refuses_writes_but_not_reads() {
        let mut g = guitar([serde_json::json!({ "batt_left": 46.0 })]);
        g.set_listening(true);

        assert!(matches!(
            g.switch_bank(3).await.unwrap_err(),
            TransportError::Listening
        ));
        assert!(matches!(
            g.drain_chain(4).await.unwrap_err(),
            TransportError::Listening
        ));
        assert!(g.link().written().is_empty());

        let status = g.status().await.unwrap();
        assert_eq!(status.battery_percent, 46.0);

        g.set_listening(false);
        assert!(
            g.switch_bank(3).await.is_err(),
            "no scripted reply: a timeout, not a refusal"
        );
    }
}
