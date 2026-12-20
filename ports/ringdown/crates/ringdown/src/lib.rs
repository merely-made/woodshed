#![cfg_attr(doctest, doc = include_str!("../tests/doctests.md"))]
#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

extern crate alloc;

pub mod compress;
pub mod crc32;
pub mod effects;
pub mod handshake;
pub mod link;
pub mod llt;
pub mod llt2;
pub mod loopfile;
pub mod plan;
pub mod profile;
pub mod rpc;

pub const GUITAR_SERVICE: &str = "eb65b6c6-fec3-4ed1-a6fc-9eff755a4160";

pub const GUITAR_CHARACTERISTIC_REQUEST: &str = "eb65b6c6-fec3-4ed1-a6fc-9eff755a4161";

pub const GUITAR_CHARACTERISTIC_RESPONSE: &str = "eb65b6c6-fec3-4ed1-a6fc-9eff755a4162";

pub const MTU_REQUEST: u16 = 517;

pub const ATT_WRITE_OVERHEAD: u16 = 3;

pub const DEFAULT_WRITE_LEN: usize = 20;

pub fn write_len_for_mtu(mtu: u16) -> usize {
    mtu.saturating_sub(ATT_WRITE_OVERHEAD) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiated_mtu_yields_the_expected_write_length() {
        assert_eq!(write_len_for_mtu(MTU_REQUEST), 514);
    }

    #[test]
    fn the_minimum_ble_mtu_yields_the_documented_default() {
        assert_eq!(write_len_for_mtu(23), DEFAULT_WRITE_LEN);
    }

    #[test]
    fn a_nonsensical_mtu_does_not_underflow() {
        assert_eq!(write_len_for_mtu(0), 0);
    }
}
