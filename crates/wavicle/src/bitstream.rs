pub struct BitReader<'a> {
    buf: &'a [u8],
    next: usize,
    sr: u32,
    bc: u32,
    error: bool,
}

impl<'a> BitReader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self {
            buf,
            next: 0,
            sr: 0,
            bc: 0,
            error: false,
        }
    }

    pub fn errored(&self) -> bool {
        self.error
    }

    fn load_byte(&mut self) -> u32 {
        match self.buf.get(self.next) {
            Some(&b) => {
                self.next += 1;
                u32::from(b)
            }
            None => {
                self.error = true;
                0
            }
        }
    }

    pub fn getbit(&mut self) -> u32 {
        if self.bc > 0 {
            self.bc -= 1;
        } else {
            self.sr = self.load_byte();
            self.bc = 7;
        }
        let bit = self.sr & 1;
        self.sr >>= 1;
        bit
    }

    pub fn getbits(&mut self, nbits: u32) -> u32 {
        let mut local_sr = u64::from(self.sr);
        while self.bc < nbits {
            local_sr |= u64::from(self.load_byte()) << self.bc;
            self.bc += 8;
        }
        let value = local_sr as u32;
        self.bc -= nbits;
        self.sr = (local_sr >> nbits) as u32;
        value
    }

    pub fn read_code(&mut self, maxcode: u32) -> u32 {
        if maxcode < 2 {
            return if maxcode != 0 { self.getbit() } else { 0 };
        }
        let bitcount = 32 - maxcode.leading_zeros();
        debug_assert!(bitcount <= 31, "maxcode is bounded by the masked range");
        let extras = ((1u64 << bitcount) - u64::from(maxcode) - 1) as u32;

        let mut local_sr = u64::from(self.sr);
        while self.bc < bitcount {
            local_sr |= u64::from(self.load_byte()) << self.bc;
            self.bc += 8;
        }

        let mut code = (local_sr as u32) & ((1u32 << (bitcount - 1)) - 1);
        let used = if code >= extras {
            code = (code << 1) - extras + ((local_sr >> (bitcount - 1)) as u32 & 1);
            bitcount
        } else {
            bitcount - 1
        };
        self.bc -= used;
        self.sr = (local_sr >> used) as u32;
        code
    }

    pub fn read_ones_count(&mut self, limit_ones: u32) -> Option<u32> {
        let mut ones_count = 0u32;
        let terminal = limit_ones.checked_add(1)?;
        while ones_count < terminal && self.getbit() != 0 {
            ones_count += 1;
        }
        if ones_count >= limit_ones {
            if ones_count == terminal {
                return None;
            }
            let decoded = self.read_egc_count()?;
            ones_count = decoded.checked_add(limit_ones)?;
        }
        Some(ones_count)
    }

    pub fn read_egc_count(&mut self) -> Option<u32> {
        let mut cbits = 0u32;
        while cbits < 33 && self.getbit() != 0 {
            cbits += 1;
        }
        if cbits == 33 {
            return None;
        }
        if cbits < 2 {
            return Some(cbits);
        }
        let mut mask = 1u32;
        let mut value = 0u32;
        let mut remaining = cbits;
        loop {
            remaining -= 1;
            if remaining == 0 {
                break;
            }
            if self.getbit() != 0 {
                value |= mask;
            }
            mask <<= 1;
        }
        Some(value | mask)
    }
}

#[cfg(feature = "encode")]
pub struct BitWriter {
    out: Vec<u8>,
    sr: u32,
    bc: u32,
}

#[cfg(feature = "encode")]
impl BitWriter {
    pub fn new() -> Self {
        Self {
            out: Vec::new(),
            sr: 0,
            bc: 0,
        }
    }

    #[inline]
    pub fn putbit(&mut self, bit: u32) {
        if bit & 1 != 0 {
            self.sr |= 1 << self.bc;
        }
        self.bc += 1;
        if self.bc == 8 {
            self.out.push(self.sr as u8);
            self.sr = 0;
            self.bc = 0;
        }
    }

    #[inline]
    pub fn putbits(&mut self, value: u32, nbits: u32) {
        for i in 0..nbits {
            self.putbit((value >> i) & 1);
        }
    }

    pub fn close(mut self) -> Vec<u8> {
        loop {
            while self.bc != 0 {
                self.putbit(1);
            }
            if self.out.len() & 1 == 1 {
                self.putbit(1);
            } else {
                break;
            }
        }
        self.out
    }
}

#[cfg(feature = "encode")]
impl Default for BitWriter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_come_lsb_first() {
        let mut r = BitReader::new(&[0b1010_0110]);
        let bits: Vec<u32> = (0..8).map(|_| r.getbit()).collect();
        assert_eq!(bits, [0, 1, 1, 0, 0, 1, 0, 1]);
        assert!(!r.errored());
        r.getbit();
        assert!(r.errored());
    }

    #[test]
    fn read_code_powers_of_two_are_fixed_width() {
        let mut r = BitReader::new(&[0b1110_0100]);
        assert_eq!(r.read_code(3), 0);
        assert_eq!(r.read_code(3), 2);
        assert_eq!(r.read_code(3), 1);
        assert_eq!(r.read_code(3), 3);
    }

    #[test]
    fn escaped_ones_count_overflow_is_refused_without_wrapping() {
        let escaped = |value: u32| {
            let mut bits = vec![1u8; 16];
            bits.push(0);
            bits.extend([1; 32]);
            bits.push(0);
            bits.extend((0..31).map(|i| ((value >> i) & 1) as u8));
            let mut bytes = vec![0u8; bits.len().div_ceil(8)];
            for (i, bit) in bits.into_iter().enumerate() {
                bytes[i / 8] |= bit << (i % 8);
            }
            bytes
        };
        assert_eq!(BitReader::new(&escaped(u32::MAX)).read_ones_count(16), None);
        assert_eq!(
            BitReader::new(&escaped(u32::MAX - 16)).read_ones_count(16),
            Some(u32::MAX)
        );
        assert_eq!(BitReader::new(&[]).read_ones_count(u32::MAX), None);
    }
}
