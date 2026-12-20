use core::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Truncated { need: usize, have: usize },
    BadMagic([u8; 4]),
    UnsupportedVersion(u16),
    OutOfScope(Scope),
    BadBlockSize(u32),
    BadSubBlock { id: u8 },
    UnknownRequiredId(u8),
    FormatChanged,
    NotYetImplemented(&'static str),
    CrcMismatch { stored: u32, computed: u32 },
    OverMagnitude,
    MissingSubBlock(&'static str),
    NonContiguousBlock { expected: u64, found: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Dsd,
    Hybrid,
    CorrectionFile,
    MoreThanTwoChannels,
    MultichannelSpanning,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated { need, have } => {
                write!(f, "truncated: need {need} bytes, have {have}")
            }
            Self::BadMagic(m) => write!(f, "not a WavPack block (magic {m:02x?})"),
            Self::UnsupportedVersion(v) => {
                write!(f, "stream version {v:#06x} outside supported 0x402..=0x410")
            }
            Self::OutOfScope(s) => write!(f, "valid WavPack, out of wavicle's scope: {s}"),
            Self::BadBlockSize(n) => write!(f, "implausible block size {n}"),
            Self::BadSubBlock { id } => write!(f, "malformed metadata sub-block (id {id:#04x})"),
            Self::UnknownRequiredId(id) => {
                write!(f, "unknown required metadata id {id:#04x}")
            }
            Self::FormatChanged => {
                f.write_str("audio format changed after the first block fixed it")
            }
            Self::NotYetImplemented(what) => write!(f, "not yet implemented: {what}"),
            Self::CrcMismatch { stored, computed } => {
                write!(
                    f,
                    "block CRC mismatch: stored {stored:#010x}, computed {computed:#010x}"
                )
            }
            Self::OverMagnitude => f.write_str("decoded sample exceeds stated magnitude"),
            Self::MissingSubBlock(what) => write!(f, "audio block missing {what}"),
            Self::NonContiguousBlock { expected, found } => {
                write!(
                    f,
                    "non-contiguous block: expected frame {expected}, found {found}"
                )
            }
        }
    }
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Dsd => "DSD audio",
            Self::Hybrid => "hybrid/lossy mode",
            Self::CorrectionFile => "correction-file (.wvc) content",
            Self::MoreThanTwoChannels => "more than two channels",
            Self::MultichannelSpanning => "multichannel block spanning",
        })
    }
}

impl std::error::Error for Error {}
