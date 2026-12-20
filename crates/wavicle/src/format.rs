pub const MAGIC: [u8; 4] = *b"wvpk";

pub const MIN_STREAM_VERS: u16 = 0x402;
pub const MAX_STREAM_VERS: u16 = 0x410;

pub const MAX_BLOCK_SIZE: u32 = 1 << 20;
pub const MAX_BLOCK_SAMPLES: u32 = 131072;

pub const SAMPLE_RATES: [u32; 15] = [
    6000, 8000, 9600, 11025, 12000, 16000, 22050, 24000, 32000, 44100, 48000, 64000, 88200, 96000,
    192000,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flags(pub u32);

impl Flags {
    pub const HYBRID: u32 = 1 << 3;
    pub const JOINT_STEREO: u32 = 1 << 4;
    pub const CROSS_DECORR: u32 = 1 << 5;
    pub const HYBRID_SHAPE: u32 = 1 << 6;
    pub const FLOAT_DATA: u32 = 1 << 7;
    pub const INT32_DATA: u32 = 1 << 8;
    pub const HYBRID_BITRATE: u32 = 1 << 9;
    pub const HYBRID_BALANCE: u32 = 1 << 10;
    pub const INITIAL_BLOCK: u32 = 1 << 11;
    pub const FINAL_BLOCK: u32 = 1 << 12;
    pub const HAS_CHECKSUM: u32 = 1 << 28;
    pub const NEW_SHAPING: u32 = 1 << 29;
    pub const FALSE_STEREO: u32 = 1 << 30;
    pub const DSD: u32 = 1 << 31;

    pub const ANY_HYBRID: u32 = Self::HYBRID
        | Self::HYBRID_SHAPE
        | Self::HYBRID_BITRATE
        | Self::HYBRID_BALANCE
        | Self::NEW_SHAPING;

    pub fn bytes_per_sample(self) -> u32 {
        (self.0 & 0x3) + 1
    }

    pub fn mono_stored(self) -> bool {
        self.0 & (1 << 2) != 0
    }

    pub fn output_channels(self) -> u32 {
        if self.0 & Self::FALSE_STEREO != 0 {
            2
        } else if self.mono_stored() {
            1
        } else {
            2
        }
    }

    pub fn is_float(self) -> bool {
        self.0 & Self::FLOAT_DATA != 0
    }

    pub fn is_hybrid(self) -> bool {
        self.0 & Self::ANY_HYBRID != 0
    }

    pub fn is_dsd(self) -> bool {
        self.0 & Self::DSD != 0
    }

    pub fn output_shift(self) -> u32 {
        (self.0 >> 13) & 0x1f
    }

    pub fn magnitude(self) -> u32 {
        (self.0 >> 18) & 0x1f
    }

    pub fn sample_rate_index(self) -> u32 {
        (self.0 >> 23) & 0xf
    }

    pub fn sample_rate(self) -> Option<u32> {
        SAMPLE_RATES.get(self.sample_rate_index() as usize).copied()
    }

    pub fn initial_block(self) -> bool {
        self.0 & Self::INITIAL_BLOCK != 0
    }

    pub fn final_block(self) -> bool {
        self.0 & Self::FINAL_BLOCK != 0
    }
}

pub mod meta {
    pub const ID_MASK: u8 = 0x3f;
    pub const OPTIONAL: u8 = 0x20;
    pub const ODD_SIZE: u8 = 0x40;
    pub const LARGE: u8 = 0x80;

    pub const DUMMY: u8 = 0x00;
    pub const ENCODER_INFO: u8 = 0x01;
    pub const DECORR_TERMS: u8 = 0x02;
    pub const DECORR_WEIGHTS: u8 = 0x03;
    pub const DECORR_SAMPLES: u8 = 0x04;
    pub const ENTROPY_VARS: u8 = 0x05;
    pub const HYBRID_PROFILE: u8 = 0x06;
    pub const SHAPING_WEIGHTS: u8 = 0x07;
    pub const FLOAT_INFO: u8 = 0x08;
    pub const INT32_INFO: u8 = 0x09;
    pub const WV_BITSTREAM: u8 = 0x0a;
    pub const WVC_BITSTREAM: u8 = 0x0b;
    pub const WVX_BITSTREAM: u8 = 0x0c;
    pub const CHANNEL_INFO: u8 = 0x0d;
    pub const DSD_BLOCK: u8 = 0x0e;

    pub const RIFF_HEADER: u8 = 0x21;
    pub const RIFF_TRAILER: u8 = 0x22;
    pub const ALT_HEADER: u8 = 0x23;
    pub const ALT_TRAILER: u8 = 0x24;
    pub const CONFIG_BLOCK: u8 = 0x25;
    pub const MD5_CHECKSUM: u8 = 0x26;
    pub const SAMPLE_RATE: u8 = 0x27;
    pub const ALT_EXTENSION: u8 = 0x28;
    pub const ALT_MD5_CHECKSUM: u8 = 0x29;
    pub const NEW_CONFIG_BLOCK: u8 = 0x2a;
    pub const CHANNEL_IDENTITIES: u8 = 0x2b;
    pub const WVX_NEW_BITSTREAM: u8 = 0x2c;
    pub const BLOCK_CHECKSUM: u8 = 0x2f;
}
