use crate::error::{Error, Scope};
use crate::format::meta;

#[derive(Clone, Copy, Debug)]
pub struct SubBlock<'a> {
    pub id: u8,
    pub data: &'a [u8],
}

impl SubBlock<'_> {
    pub fn optional(self) -> bool {
        self.id & meta::OPTIONAL != 0
    }
}

pub struct SubBlocks<'a> {
    rest: &'a [u8],
}

impl<'a> SubBlocks<'a> {
    pub fn new(metadata_region: &'a [u8]) -> Self {
        Self {
            rest: metadata_region,
        }
    }
}

impl<'a> Iterator for SubBlocks<'a> {
    type Item = Result<SubBlock<'a>, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            return None;
        }
        let raw_id = self.rest[0];
        let id = raw_id & meta::ID_MASK;
        let large = raw_id & meta::LARGE != 0;
        let header_len = if large { 4 } else { 2 };
        if self.rest.len() < header_len {
            self.rest = &[];
            return Some(Err(Error::BadSubBlock { id }));
        }
        let words = if large {
            u32::from(self.rest[1]) | u32::from(self.rest[2]) << 8 | u32::from(self.rest[3]) << 16
        } else {
            u32::from(self.rest[1])
        };
        let stored = (words as usize) * 2;
        let total = header_len + stored;
        if self.rest.len() < total {
            self.rest = &[];
            return Some(Err(Error::BadSubBlock { id }));
        }
        let mut data = &self.rest[header_len..total];
        if raw_id & meta::ODD_SIZE != 0 {
            if data.is_empty() {
                self.rest = &[];
                return Some(Err(Error::BadSubBlock { id }));
            }
            data = &data[..data.len() - 1];
        }
        self.rest = &self.rest[total..];
        Some(Ok(SubBlock { id, data }))
    }
}

pub fn check_scope(sub: SubBlock<'_>) -> Result<(), Error> {
    match sub.id {
        meta::WVC_BITSTREAM | meta::SHAPING_WEIGHTS | meta::HYBRID_PROFILE => {
            Err(Error::OutOfScope(Scope::Hybrid))
        }
        meta::DSD_BLOCK => Err(Error::OutOfScope(Scope::Dsd)),
        meta::CHANNEL_INFO => {
            match sub.data.first() {
                Some(&n) if n > 2 => Err(Error::OutOfScope(Scope::MoreThanTwoChannels)),
                Some(_) => Ok(()),
                None => Err(Error::BadSubBlock { id: sub.id }),
            }
        }
        id if id <= 0x1f && !known_required(id) => Err(Error::UnknownRequiredId(id)),
        _ => Ok(()),
    }
}

fn known_required(id: u8) -> bool {
    matches!(
        id,
        meta::DUMMY
            | meta::ENCODER_INFO
            | meta::DECORR_TERMS
            | meta::DECORR_WEIGHTS
            | meta::DECORR_SAMPLES
            | meta::ENTROPY_VARS
            | meta::HYBRID_PROFILE
            | meta::SHAPING_WEIGHTS
            | meta::FLOAT_INFO
            | meta::INT32_INFO
            | meta::WV_BITSTREAM
            | meta::WVC_BITSTREAM
            | meta::WVX_BITSTREAM
            | meta::CHANNEL_INFO
            | meta::DSD_BLOCK
    )
}
