use crate::error::{Error, Scope};
use crate::format::{self, Flags, meta};
use crate::metadata::{SubBlocks, check_scope};

pub const HEADER_LEN: usize = 32;

#[derive(Clone, Copy, Debug)]
pub struct BlockHeader {
    pub ck_size: u32,
    pub version: u16,
    pub block_index: u64,
    pub total_samples: Option<u64>,
    pub block_samples: u32,
    pub flags: Flags,
    pub crc: u32,
}

impl BlockHeader {
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() < HEADER_LEN {
            return Err(Error::Truncated {
                need: HEADER_LEN,
                have: bytes.len(),
            });
        }
        let magic: [u8; 4] = bytes[0..4].try_into().expect("length checked");
        if magic != format::MAGIC {
            return Err(Error::BadMagic(magic));
        }
        let le32 = |o: usize| u32::from_le_bytes(bytes[o..o + 4].try_into().expect("in range"));
        let ck_size = le32(4);
        if ck_size
            .checked_add(8)
            .is_none_or(|size| size > format::MAX_BLOCK_SIZE)
            || ck_size < (HEADER_LEN as u32 - 8)
        {
            return Err(Error::BadBlockSize(ck_size));
        }
        let version = u16::from_le_bytes([bytes[8], bytes[9]]);
        if !(format::MIN_STREAM_VERS..=format::MAX_STREAM_VERS).contains(&version) {
            return Err(Error::UnsupportedVersion(version));
        }
        let block_index_u8 = bytes[10];
        let total_samples_u8 = bytes[11];
        let total_samples_low = le32(12);
        let block_index = u64::from(block_index_u8) << 32 | u64::from(le32(16));
        let block_samples = le32(20);
        if block_samples > format::MAX_BLOCK_SAMPLES {
            return Err(Error::BadBlockSize(block_samples));
        }
        let flags = Flags(le32(24));
        if flags.is_dsd() {
            return Err(Error::OutOfScope(Scope::Dsd));
        }
        if flags.is_hybrid() {
            return Err(Error::OutOfScope(Scope::Hybrid));
        }
        let total_samples = if total_samples_low == u32::MAX {
            None
        } else {
            Some(u64::from(total_samples_u8) << 32 | u64::from(total_samples_low))
        };
        Ok(Self {
            ck_size,
            version,
            block_index,
            total_samples,
            block_samples,
            flags,
            crc: le32(28),
        })
    }

    pub fn block_len(&self) -> usize {
        self.ck_size as usize + 8
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Block<'a> {
    pub header: BlockHeader,
    pub metadata: &'a [u8],
}

impl<'a> Block<'a> {
    pub fn sub_blocks(&self) -> SubBlocks<'a> {
        SubBlocks::new(self.metadata)
    }
}

pub struct Blocks<'a> {
    rest: &'a [u8],
}

impl<'a> Blocks<'a> {
    pub fn new(stream: &'a [u8]) -> Self {
        Self { rest: stream }
    }
}

impl<'a> Iterator for Blocks<'a> {
    type Item = Result<Block<'a>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            return None;
        }
        let header = match BlockHeader::parse(self.rest) {
            Ok(h) => h,
            Err(e) => {
                self.rest = &[];
                return Some(Err(e));
            }
        };
        let len = header.block_len();
        if self.rest.len() < len {
            let have = self.rest.len();
            self.rest = &[];
            return Some(Err(Error::Truncated { need: len, have }));
        }
        let metadata = &self.rest[HEADER_LEN..len];
        self.rest = &self.rest[len..];
        Some(Ok(Block { header, metadata }))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamInfo {
    pub version: u16,
    pub bits_per_sample: u32,
    pub is_float: bool,
    pub channels: u32,
    pub sample_rate: u32,
    pub total_samples: Option<u64>,
    pub lossless: bool,
    pub block_count: usize,
}

impl StreamInfo {
    pub fn scan(stream: &[u8]) -> Result<Self, Error> {
        let mut info: Option<StreamInfo> = None;
        let mut expected_index: u64 = 0;
        let mut custom_rate: Option<u32> = None;

        for block in Blocks::new(stream) {
            let block = block?;
            let h = &block.header;
            for sub in block.sub_blocks() {
                let sub = sub?;
                check_scope(sub)?;
                if sub.id == meta::SAMPLE_RATE && sub.data.len() >= 3 {
                    custom_rate = Some(
                        u32::from(sub.data[0])
                            | u32::from(sub.data[1]) << 8
                            | u32::from(sub.data[2]) << 16,
                    );
                }
            }
            if h.block_samples == 0 {
                continue;
            }
            if !(h.flags.initial_block() && h.flags.final_block()) {
                return Err(Error::OutOfScope(Scope::MultichannelSpanning));
            }
            if h.block_index != expected_index {
                return Err(Error::NonContiguousBlock {
                    expected: expected_index,
                    found: h.block_index,
                });
            }
            expected_index += u64::from(h.block_samples);

            let rate = h
                .flags
                .sample_rate()
                .or(custom_rate)
                .ok_or(Error::BadBlockSize(h.flags.sample_rate_index()))?;

            match &mut info {
                None => {
                    info = Some(StreamInfo {
                        version: h.version,
                        bits_per_sample: h.flags.bytes_per_sample() * 8,
                        is_float: h.flags.is_float(),
                        channels: h.flags.output_channels(),
                        sample_rate: rate,
                        total_samples: h.total_samples,
                        lossless: !h.flags.is_hybrid(),
                        block_count: 1,
                    });
                }
                Some(seen) => {
                    let same = seen.bits_per_sample == h.flags.bytes_per_sample() * 8
                        && seen.is_float == h.flags.is_float()
                        && seen.sample_rate == rate
                        && seen.version == h.version;
                    if !same {
                        return Err(Error::FormatChanged);
                    }
                    seen.block_count += 1;
                }
            }
        }

        info.ok_or(Error::Truncated { need: 32, have: 0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflowing_block_size_is_refused_before_iteration() {
        let mut bytes = [0u8; HEADER_LEN];
        bytes[..4].copy_from_slice(&format::MAGIC);
        bytes[8..10].copy_from_slice(&format::MAX_STREAM_VERS.to_le_bytes());
        for size in [u32::MAX, u32::MAX - 7, format::MAX_BLOCK_SIZE] {
            bytes[4..8].copy_from_slice(&size.to_le_bytes());
            assert_eq!(
                BlockHeader::parse(&bytes).unwrap_err(),
                Error::BadBlockSize(size)
            );
            assert_eq!(
                Blocks::new(&bytes).next().unwrap().unwrap_err(),
                Error::BadBlockSize(size)
            );
        }
    }
}
