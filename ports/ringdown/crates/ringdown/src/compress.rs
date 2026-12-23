use alloc::{string::String, vec::Vec};

pub const KEYWORDS: [&str; 163] = [
    "2.0",
    "ActivateSpkFilter",
    "AddBank",
    "AddEffect",
    "AuxIn",
    "AuxInDryWet",
    "AuxOut",
    "AuxOutDryWet",
    "BTcheck",
    "Boost",
    "BypassEffect",
    "Calibrate",
    "Chorus",
    "Decay",
    "Default",
    "Delay",
    "DelaySync",
    "DelayTime",
    "Disto",
    "Distortion",
    "DryWet",
    "DumpFile",
    "Echo",
    "Equalizer",
    "Feedback",
    "Frequency",
    "Gain",
    "GainBand1",
    "GainBand2",
    "GainBand3",
    "GainBand4",
    "GainBand5",
    "GainBand6",
    "GetAnalysis",
    "GetLastRecordingName",
    "GetLevels",
    "GetStatus",
    "GetVersion",
    "Highpass",
    "LFO",
    "LaunchCalibration",
    "Lowpass",
    "MoveBank",
    "MoveEffect",
    "None",
    "Notch",
    "OK",
    "Octaver",
    "Phaser",
    "Pitch",
    "PrintBank",
    "PullFbk",
    "Q",
    "ReadBank",
    "ReadConfig",
    "ReadMetronome",
    "RemoveBank",
    "RemoveEffect",
    "Reverb",
    "SaveConfig",
    "SetBankName",
    "SetConfig",
    "SetController",
    "SetEQBandGain",
    "SetEQGain",
    "SetGainBank",
    "SetGainPreamp",
    "SetPhaseInv",
    "SetSpeakerBiquads",
    "Shift",
    "Slider",
    "StartAnalysis",
    "StartMetronome",
    "StartRecording",
    "StartRendering",
    "StartTuner",
    "StopMetronome",
    "StopRecording",
    "StopRendering",
    "StopTuner",
    "SustainKiller",
    "SwitchBank",
    "Sync",
    "Tremolo",
    "UpdateEffect",
    "UpdateMetronome",
    "Volume",
    "afmax",
    "afmin",
    "afstep",
    "agmin",
    "amp",
    "aux_in_drywet",
    "aux_in_on",
    "aux_out_drywet",
    "aux_out_on",
    "band",
    "bank",
    "bank_num",
    "batt_left",
    "bpm",
    "bypass",
    "calibration_on",
    "code",
    "config",
    "control",
    "cpu_id",
    "data",
    "default",
    "den",
    "dst",
    "duration",
    "effect",
    "effect_dest",
    "effect_num",
    "effects",
    "error",
    "f0",
    "f1",
    "favorite_banks",
    "fbk_onoff",
    "fbk_params",
    "feedback",
    "file",
    "file_type",
    "free",
    "free_gb",
    "free_pct",
    "gain",
    "gain_master",
    "gain_preamp",
    "guitar",
    "id",
    "input_level",
    "jsonrpc",
    "key",
    "max",
    "message",
    "method",
    "metronome",
    "min",
    "name",
    "nb_bars",
    "nbbars",
    "nbreso",
    "num",
    "offset",
    "on",
    "output_level",
    "parameter",
    "params",
    "preset",
    "reset",
    "result",
    "size",
    "source",
    "src",
    "type",
    "value",
    "version",
    "version_esp",
    "version_stm",
    "wireless",
];

mod block {
    pub const START: u8 = 0;
    pub const LEFT_BRACE: u8 = 1;
    pub const RIGHT_BRACE: u8 = 2;
    pub const COMMA: u8 = 3;
    pub const COLON: u8 = 4;
    pub const LEFT_BRACKET: u8 = 5;
    pub const RIGHT_BRACKET: u8 = 6;
    pub const TRUE: u8 = 7;
    pub const FALSE: u8 = 8;
    pub const NULL: u8 = 9;
    pub const STRING_DICT: u8 = 10;
    pub const STRING_SHORT: u8 = 11;
    pub const STRING_LONG: u8 = 12;
    pub const NUMBER: u8 = 14;
    pub const END: u8 = 15;
}

pub const SHORT_STRING_MAX: usize = 15;

pub const LONG_STRING_MAX: usize = 4095;

pub const NUMBER_MAX_CHARS: usize = 15;

fn to_bcd(c: char) -> Option<u8> {
    Some(match c {
        '0'..='9' => c as u8 - b'0',
        '-' => 10,
        '.' => 11,
        '+' => 12,
        'e' => 13,
        'E' => 14,
        _ => return None,
    })
}

fn from_bcd(b: u8) -> Option<char> {
    Some(match b {
        0..=9 => (b + b'0') as char,
        10 => '-',
        11 => '.',
        12 => '+',
        13 => 'e',
        14 => 'E',
        _ => return None,
    })
}

struct NibbleWriter {
    bytes: Vec<u8>,
    aligned: bool,
}

impl NibbleWriter {
    fn new() -> Self {
        NibbleWriter {
            bytes: Vec::new(),
            aligned: true,
        }
    }

    fn push4(&mut self, v: u8) {
        if self.aligned {
            self.bytes.push((v & 0x0f) << 4);
        } else {
            let last = self.bytes.len() - 1;
            self.bytes[last] = (self.bytes[last] & 0xf0) | (v & 0x0f);
        }
        self.aligned = !self.aligned;
    }

    fn push8(&mut self, v: u8) {
        if self.aligned {
            self.bytes.push(v);
        } else {
            let last = self.bytes.len() - 1;
            self.bytes[last] = (self.bytes[last] & 0xf0) | (v >> 4);
            self.bytes.push((v & 0x0f) << 4);
        }
    }

    fn push12(&mut self, v: u16) {
        if self.aligned {
            self.bytes.push(((v & 0x0ff0) >> 4) as u8);
            self.bytes.push(((v & 0x000f) << 4) as u8);
        } else {
            let last = self.bytes.len() - 1;
            self.bytes[last] = (self.bytes[last] & 0xf0) | ((v & 0x0f00) >> 8) as u8;
            self.bytes.push((v & 0x00ff) as u8);
        }
        self.aligned = !self.aligned;
    }
}

struct NibbleReader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> NibbleReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        NibbleReader { bytes, at: 0 }
    }

    fn peek4(&self, at: usize) -> Option<u8> {
        let byte = *self.bytes.get(at / 2)?;
        Some(if at.is_multiple_of(2) {
            byte >> 4
        } else {
            byte & 0x0f
        })
    }

    fn read4(&mut self) -> Option<u8> {
        let v = self.peek4(self.at)?;
        self.at += 1;
        Some(v)
    }

    fn read8(&mut self) -> Option<u8> {
        let hi = self.peek4(self.at)?;
        let lo = self.peek4(self.at + 1)?;
        self.at += 2;
        Some((hi << 4) | lo)
    }

    fn read12(&mut self) -> Option<u16> {
        let a = self.peek4(self.at)? as u16;
        let b = self.peek4(self.at + 1)? as u16;
        let c = self.peek4(self.at + 2)? as u16;
        self.at += 3;
        Some((a << 8) | (b << 4) | c)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EncodeError {
    StringTooLong(usize),
    NumberTooLong(usize),
    Unexpected {
        at: usize,
        found: char,
    },
    UnterminatedString,
}

impl core::fmt::Display for EncodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            EncodeError::StringTooLong(n) => write!(
                f,
                "string of {n} bytes exceeds the {LONG_STRING_MAX}-byte limit"
            ),
            EncodeError::NumberTooLong(n) => write!(
                f,
                "number of {n} characters exceeds the {NUMBER_MAX_CHARS}-character limit"
            ),
            EncodeError::Unexpected { at, found } => write!(f, "unexpected {found:?} at {at}"),
            EncodeError::UnterminatedString => write!(f, "unterminated string"),
        }
    }
}

impl core::error::Error for EncodeError {}

pub fn encode(json: &str) -> Result<Vec<u8>, EncodeError> {
    let src: Vec<char> = json.chars().collect();
    let mut w = NibbleWriter::new();
    w.push4(block::START);

    let mut i = 0usize;
    while i < src.len() {
        match src[i] {
            ' ' | '\t' | '\n' | '\r' => i += 1,
            '{' => {
                w.push4(block::LEFT_BRACE);
                i += 1;
            }
            '}' => {
                w.push4(block::RIGHT_BRACE);
                i += 1;
            }
            '[' => {
                w.push4(block::LEFT_BRACKET);
                i += 1;
            }
            ']' => {
                w.push4(block::RIGHT_BRACKET);
                i += 1;
            }
            ',' => {
                w.push4(block::COMMA);
                i += 1;
            }
            ':' => {
                w.push4(block::COLON);
                i += 1;
            }
            't' => {
                w.push4(block::TRUE);
                i += 4;
            }
            'f' => {
                w.push4(block::FALSE);
                i += 5;
            }
            'n' => {
                w.push4(block::NULL);
                i += 4;
            }
            '"' => {
                let (text, next) = scan_string(&src, i)?;
                encode_string(&mut w, &text)?;
                i = next;
            }
            '-' | '+' | '0'..='9' => {
                let (text, next) = scan_number(&src, i);
                if text.chars().count() > NUMBER_MAX_CHARS {
                    return Err(EncodeError::NumberTooLong(text.chars().count()));
                }
                w.push4(block::NUMBER);
                w.push4(text.chars().count() as u8);
                for ch in text.chars() {
                    w.push4(to_bcd(ch).unwrap_or(0));
                }
                i = next;
            }
            other => {
                return Err(EncodeError::Unexpected {
                    at: i,
                    found: other,
                });
            }
        }
    }

    w.push4(block::END);
    Ok(w.bytes)
}

fn scan_string(src: &[char], start: usize) -> Result<(String, usize), EncodeError> {
    let mut out = String::new();
    let mut i = start + 1;
    while i < src.len() {
        match src[i] {
            '"' => return Ok((out, i + 1)),
            '\\' => {
                out.push('\\');
                if let Some(next) = src.get(i + 1) {
                    out.push(*next);
                }
                i += 2;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    Err(EncodeError::UnterminatedString)
}

fn scan_number(src: &[char], start: usize) -> (String, usize) {
    let mut out = String::new();
    let mut i = start;
    while i < src.len() && to_bcd(src[i]).is_some() {
        out.push(src[i]);
        i += 1;
    }
    (out, i)
}

fn encode_string(w: &mut NibbleWriter, text: &str) -> Result<(), EncodeError> {
    if let Some(index) = KEYWORDS.iter().position(|k| *k == text) {
        w.push4(block::STRING_DICT);
        w.push8(index as u8);
        return Ok(());
    }
    let bytes = text.as_bytes();
    if bytes.len() <= SHORT_STRING_MAX {
        w.push4(block::STRING_SHORT);
        w.push4(bytes.len() as u8);
    } else if bytes.len() <= LONG_STRING_MAX {
        w.push4(block::STRING_LONG);
        w.push12(bytes.len() as u16);
    } else {
        return Err(EncodeError::StringTooLong(bytes.len()));
    }
    for b in bytes {
        w.push8(*b);
    }
    Ok(())
}

pub fn decode(bytes: &[u8]) -> Option<String> {
    let mut r = NibbleReader::new(bytes);
    if r.read4()? != block::START {
        return None;
    }

    let mut out = String::new();
    loop {
        match r.read4()? {
            block::END => return Some(out),
            block::START => {}
            block::LEFT_BRACE => out.push('{'),
            block::RIGHT_BRACE => out.push('}'),
            block::LEFT_BRACKET => out.push('['),
            block::RIGHT_BRACKET => out.push(']'),
            block::COMMA => out.push(','),
            block::COLON => out.push(':'),
            block::TRUE => out.push_str("true"),
            block::FALSE => out.push_str("false"),
            block::NULL => out.push_str("null"),
            block::STRING_DICT => {
                let index = r.read8()? as usize;
                out.push('"');
                out.push_str(KEYWORDS.get(index)?);
                out.push('"');
            }
            block::STRING_SHORT => {
                let len = r.read4()? as usize;
                read_string(&mut r, len, &mut out)?;
            }
            block::STRING_LONG => {
                let len = r.read12()? as usize;
                read_string(&mut r, len, &mut out)?;
            }
            block::NUMBER => {
                let len = r.read4()? as usize;
                for _ in 0..len {
                    out.push(from_bcd(r.read4()?)?);
                }
            }
            _ => return None,
        }
    }
}

fn read_string(r: &mut NibbleReader<'_>, len: usize, out: &mut String) -> Option<()> {
    let mut bytes = Vec::with_capacity(len);
    for _ in 0..len {
        bytes.push(r.read8()?);
    }
    out.push('"');
    out.push_str(core::str::from_utf8(&bytes).ok()?);
    out.push('"');
    Some(())
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod captured_replies {
    const READBANK_REPLY: [u8; 30] = [
        0x01, 0xb7, 0x6a, 0x73, 0x6f, 0x6e, 0x72, 0x70, 0x63, 0x4b, 0x33, 0x22, 0xe3, 0x03, 0xb2,
        0x69, 0x64, 0x4e, 0x14, 0x3b, 0x67, 0x26, 0x57, 0x37, 0x56, 0xc7, 0x44, 0xb0, 0x02, 0xf0,
    ];

    #[test]
    fn a_real_readbank_reply_decodes() {
        assert_eq!(
            super::decode(&READBANK_REPLY).expect("must decode"),
            r#"{"jsonrpc":"2.0","id":4,"result":""}"#
        );
    }
}

#[cfg(test)]
mod nested_params {
    #[test]
    fn an_effect_with_parameters_round_trips() {
        let json = concat!(
            r#"{"jsonrpc":2.0,"id":2,"method":"AddEffect","params":{"bank_num":0,"#,
            r#""effect":{"preset":"Default","type":"Tremolo","bypass":false,"#,
            r#""params":[{"key":"DryWet","value":0.5}]}}}"#
        );
        let encoded = super::encode(json).expect("encode must not fail");
        assert_eq!(super::decode(&encoded).expect("decode"), json);
    }
}
