const POLYNOMIAL: u32 = 0x04C1_1DB7;

const INIT: u32 = 0xFFFF_FFFF;

const TABLE: [u32; 256] = build_table();

const fn build_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut acc = (i as u32) << 24;
        let mut bit = 0;
        while bit < 8 {
            acc = if acc & 0x8000_0000 != 0 {
                (acc << 1) ^ POLYNOMIAL
            } else {
                acc << 1
            };
            bit += 1;
        }
        table[i] = acc;
        i += 1;
    }
    table
}

pub fn compute(data: &[u8]) -> u32 {
    let mut crc = Crc32::new();
    crc.update(data);
    crc.finish()
}

#[derive(Debug, Clone)]
pub struct Crc32 {
    state: u32,
}

impl Default for Crc32 {
    fn default() -> Self {
        Crc32::new()
    }
}

impl Crc32 {
    pub fn new() -> Crc32 {
        Crc32 { state: INIT }
    }

    pub fn update(&mut self, data: &[u8]) {
        for byte in data {
            let index = ((self.state >> 24) ^ u32::from(*byte)) & 0xff;
            self.state = TABLE[index as usize] ^ (self.state << 8);
        }
    }

    pub fn finish(&self) -> u32 {
        self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_published_check_value_matches() {
        assert_eq!(compute(b"123456789"), 0x0376_E6E7);
    }

    #[test]
    fn this_is_not_the_common_crc32() {
        assert_ne!(compute(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn an_empty_input_is_the_initial_value() {
        assert_eq!(compute(b""), INIT);
    }

    #[test]
    fn incremental_and_whole_buffer_agree() {
        let data: alloc::vec::Vec<u8> = (0u8..=255).cycle().take(1000).collect();
        let whole = compute(&data);

        for chunk in [1usize, 7, 200, 333, 999] {
            let mut crc = Crc32::new();
            for piece in data.chunks(chunk) {
                crc.update(piece);
            }
            assert_eq!(crc.finish(), whole, "chunked by {chunk} disagreed");
        }
    }

    #[test]
    fn the_table_is_generated_not_transcribed() {
        assert_eq!(TABLE[0], 0);
        assert_eq!(TABLE[1], 79_764_919);
        assert_eq!(TABLE[2], 159_529_838);
        assert_eq!(TABLE[3], 222_504_665);
        assert_eq!(TABLE[255], 2_985_771_188);
    }

    #[test]
    fn a_single_flipped_bit_changes_the_checksum() {
        let mut data = [0u8; 64];
        let clean = compute(&data);
        data[31] ^= 0x01;
        assert_ne!(compute(&data), clean);
    }
}
