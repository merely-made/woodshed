#![forbid(unsafe_code)]

pub mod block;
pub mod error;
pub mod format;
pub mod metadata;

#[cfg(any(feature = "decode", feature = "encode"))]
pub mod bitstream;
#[cfg(any(feature = "decode", feature = "encode"))]
pub mod entropy;

#[cfg(any(feature = "decode", feature = "encode"))]
pub mod decorr;

#[cfg(any(feature = "decode", feature = "encode"))]
pub mod float;

#[cfg(feature = "decode")]
pub mod decode;

#[cfg(feature = "encode")]
pub mod encode;

pub use block::{Block, BlockHeader, Blocks, StreamInfo};
#[cfg(feature = "decode")]
pub use decode::{DecodedStream, decode_stream};
#[cfg(feature = "encode")]
pub use encode::{EncodeParams, encode_float, encode_int};
pub use error::{Error, Scope};
