//! The bits of a frame and the arithmetic decoder that reads symbols from
//! them.

use crate::model::Model;

/// The bits of one frame, most significant bit of each byte first. Bits
/// past the end read as zero, and a frame that needs them is cut short: a
/// complete frame holds every bit the decoder reads, the 16 it reads ahead
/// of the encoder included.
pub(crate) struct Bits<'a> {
    data: &'a [u8],
    next: usize,
    byte: u8,
    left: u8,
    overrun: u32,
}

impl<'a> Bits<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            next: 0,
            byte: 0,
            left: 0,
            overrun: 0,
        }
    }

    pub(crate) fn bit(&mut self) -> u32 {
        if self.left == 0 {
            match self.data.get(self.next) {
                Some(&byte) => {
                    self.byte = byte;
                    self.next += 1;
                }
                None => {
                    self.byte = 0;
                    self.overrun += 8;
                }
            }
            self.left = 8;
        }
        self.left -= 1;
        u32::from(self.byte >> self.left) & 1
    }

    /// The next `count` bits, up to 32, as a number.
    pub(crate) fn bits(&mut self, count: u8) -> u32 {
        let mut value = 0;
        for _ in 0..count {
            value = (value << 1) | self.bit();
        }
        value
    }

    /// Whether the decoder read past the data.
    pub(crate) fn overran(&self) -> bool {
        self.overrun > 0
    }
}

/// The 16-bit arithmetic decoder: the range from `low` to `high`, and the
/// code value read so far.
pub(crate) struct Arithmetic {
    low: u32,
    high: u32,
    code: u32,
}

impl Arithmetic {
    /// Start a frame: the full range, and the first 16 bits as the code.
    pub(crate) fn new(bits: &mut Bits<'_>) -> Self {
        Self {
            low: 0,
            high: 0xffff,
            code: bits.bits(16),
        }
    }

    /// Read one symbol with `model`, and update the model.
    pub(crate) fn symbol(&mut self, model: &mut Model, bits: &mut Bits<'_>) -> u16 {
        let total = u32::from(model.total());
        let range = (self.high.wrapping_sub(self.low) & 0xffff) + 1;
        // Where the code falls in the model's total. A damaged frame can put
        // the code outside the range; the value is then only kept in 16
        // bits, and still selects one entry.
        let offset = (self.code.wrapping_sub(self.low) & 0xffff) + 1;
        let value = ((offset * total - 1) / range) & 0xffff;
        let index = model.find(value);
        let symbol = model.symbol(index);
        let upper = u32::from(model.cumulative(index));
        let lower = u32::from(model.cumulative(index + 1));
        // The range is at least a quarter of 2^16 after each symbol and a
        // total at most 3800, so each entry keeps a part of it; the
        // arithmetic only wraps if that were not so.
        self.high = self.low.wrapping_add(upper * range / total).wrapping_sub(1) & 0xffff;
        self.low = self.low.wrapping_add(lower * range / total) & 0xffff;
        self.normalize(bits);
        model.update(index);
        symbol
    }

    /// Widen the range again, shifting in a bit of the code for each bit the
    /// range's ends agree on, and for each underflow: the ends straddle the
    /// middle in the second and third quarters.
    fn normalize(&mut self, bits: &mut Bits<'_>) {
        loop {
            if (self.low ^ self.high) & 0x8000 != 0 {
                if self.low & 0x4000 != 0 && self.high & 0x4000 == 0 {
                    self.code ^= 0x4000;
                    self.low &= 0x3fff;
                    self.high |= 0x4000;
                } else {
                    return;
                }
            }
            self.low = (self.low << 1) & 0xffff;
            self.high = ((self.high << 1) | 1) & 0xffff;
            self.code = ((self.code << 1) | bits.bit()) & 0xffff;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_are_read_from_the_top_of_each_byte_and_zero_past_the_end() {
        let mut bits = Bits::new(&[0b1010_0000, 0xff]);
        assert_eq!(bits.bits(3), 0b101);
        assert_eq!(bits.bits(9), 0b0_0000_1111);
        assert_eq!(bits.bits(4), 0b1111);
        assert!(!bits.overran());
        assert_eq!(bits.bits(16), 0);
        assert!(bits.overran());
    }
}
