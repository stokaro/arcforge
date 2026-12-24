//! Method 15: blocks sorted by the Burrows-Wheeler transform, as ranks and
//! runs of the lowest rank, in an arithmetic code with adaptive models. The
//! data ends with its CRC-32.
use super::fork::{HighBits, Io, Stop};
use crate::archive::ArchiveError;

/// The range of the coder stays between 2^24, not included, and 2^25.
const TOP: u32 = 1 << 25;
const LOW_BITS: u32 = 24;
/// The largest block has 2^24 bytes.
const MAX_BLOCK: u64 = 1 << 24;
/// Symbols and bytes between two checks for a cancel.
const CHECK_MASK: u32 = 0xffff;

/// How far apart the bytes are whose lowest bit is flipped in a block that
/// says so. The list starts again after its end.
#[rustfmt::skip]
const FLIP_STEPS: [u16; 256] = [
    0x0EE, 0x056, 0x0F8, 0x0C3, 0x09D, 0x09F, 0x0AE, 0x02C,
    0x0AD, 0x0CD, 0x024, 0x09D, 0x0A6, 0x101, 0x018, 0x0B9,
    0x0A1, 0x082, 0x075, 0x0E9, 0x09F, 0x055, 0x066, 0x06A,
    0x086, 0x071, 0x0DC, 0x084, 0x056, 0x096, 0x056, 0x0A1,
    0x084, 0x078, 0x0B7, 0x032, 0x06A, 0x003, 0x0E3, 0x002,
    0x011, 0x101, 0x008, 0x044, 0x083, 0x100, 0x043, 0x0E3,
    0x01C, 0x0F0, 0x086, 0x06A, 0x06B, 0x00F, 0x003, 0x02D,
    0x086, 0x017, 0x07B, 0x010, 0x0F6, 0x080, 0x078, 0x07A,
    0x0A1, 0x0E1, 0x0EF, 0x08C, 0x0F6, 0x087, 0x04B, 0x0A7,
    0x0E2, 0x077, 0x0FA, 0x0B8, 0x081, 0x0EE, 0x077, 0x0C0,
    0x09D, 0x029, 0x020, 0x027, 0x071, 0x012, 0x0E0, 0x06B,
    0x0D1, 0x07C, 0x00A, 0x089, 0x07D, 0x087, 0x0C4, 0x101,
    0x0C1, 0x031, 0x0AF, 0x038, 0x003, 0x068, 0x01B, 0x076,
    0x079, 0x03F, 0x0DB, 0x0C7, 0x01B, 0x036, 0x07B, 0x0E2,
    0x063, 0x081, 0x0EE, 0x00C, 0x063, 0x08B, 0x078, 0x038,
    0x097, 0x09B, 0x0D7, 0x08F, 0x0DD, 0x0F2, 0x0A3, 0x077,
    0x08C, 0x0C3, 0x039, 0x020, 0x0B3, 0x012, 0x011, 0x00E,
    0x017, 0x042, 0x080, 0x02C, 0x0C4, 0x092, 0x059, 0x0C8,
    0x0DB, 0x040, 0x076, 0x064, 0x0B4, 0x055, 0x01A, 0x09E,
    0x0FE, 0x05F, 0x006, 0x03C, 0x041, 0x0EF, 0x0D4, 0x0AA,
    0x098, 0x029, 0x0CD, 0x01F, 0x002, 0x0A8, 0x087, 0x0D2,
    0x0A0, 0x093, 0x098, 0x0EF, 0x00C, 0x043, 0x0ED, 0x09D,
    0x0C2, 0x0EB, 0x081, 0x0E9, 0x064, 0x023, 0x068, 0x01E,
    0x025, 0x057, 0x0DE, 0x09A, 0x0CF, 0x07F, 0x0E5, 0x0BA,
    0x041, 0x0EA, 0x0EA, 0x036, 0x01A, 0x028, 0x079, 0x020,
    0x05E, 0x018, 0x04E, 0x07C, 0x08E, 0x058, 0x07A, 0x0EF,
    0x091, 0x002, 0x093, 0x0BB, 0x056, 0x0A1, 0x049, 0x01B,
    0x079, 0x092, 0x0F3, 0x058, 0x04F, 0x052, 0x09C, 0x002,
    0x077, 0x0AF, 0x02A, 0x08F, 0x049, 0x0D0, 0x099, 0x04D,
    0x098, 0x101, 0x060, 0x093, 0x100, 0x075, 0x031, 0x0CE,
    0x049, 0x020, 0x056, 0x057, 0x0E2, 0x0F5, 0x026, 0x02B,
    0x08A, 0x0BF, 0x0DE, 0x0D0, 0x083, 0x034, 0x0F4, 0x017,
];

/// The longest block that can still give `size` bytes: at most one byte in
/// five of it is a count and may give none.
fn longest_block(size: u64) -> u64 {
    size.saturating_add(size / 4).min(MAX_BLOCK)
}

/// A block takes a byte and a 32-bit link for each of its bytes.
pub(super) fn workspace(size: u64) -> u64 {
    5 * longest_block(size) + 8 * 1024
}

/// How often each of `N` symbols came up, for the arithmetic coder.
struct Model<const N: usize> {
    counts: [u32; N],
    total: u32,
    /// The value of the first symbol.
    base: u32,
    step: u32,
    limit: u32,
}

impl<const N: usize> Model<N> {
    fn new(base: u32, step: u32, limit: u32) -> Self {
        Self {
            counts: [step; N],
            total: step * N as u32,
            base,
            step,
            limit,
        }
    }
    fn reset(&mut self) {
        *self = Self::new(self.base, self.step, self.limit);
    }
    fn count(&mut self, index: usize) {
        self.counts[index] += self.step;
        self.total += self.step;
        if self.total > self.limit {
            // Halves are rounded up, so no count gets to zero.
            for count in &mut self.counts {
                *count = count.div_ceil(2);
            }
            self.total = self.counts.iter().sum();
        }
    }
}

struct Coder {
    bits: HighBits,
    range: u32,
    code: u32,
    symbols: u32,
}

impl Coder {
    fn new(io: &mut Io<'_, '_>) -> Result<Self, Stop> {
        let mut bits = HighBits::default();
        let code = bits.read(io, 26)?;
        if code >= TOP {
            return Err(Stop::Damaged("it is not Arsenic data"));
        }
        Ok(Self {
            bits,
            range: TOP,
            code,
            symbols: 0,
        })
    }

    /// The next symbol. `code` stays below `range`, and `range` above 2^24.
    /// A model counts to 1024 at most, so `unit` is never below 2^14.
    fn symbol<const N: usize>(
        &mut self,
        io: &mut Io<'_, '_>,
        model: &mut Model<N>,
    ) -> Result<u32, Stop> {
        // Many symbols can come from few bits.
        self.symbols = self.symbols.wrapping_add(1);
        if self.symbols & CHECK_MASK == 0 {
            io.check()?;
        }
        let unit = self.range / model.total;
        let target = self.code / unit;
        let (mut index, mut below) = (0, 0);
        while index + 1 < N && below + model.counts[index] <= target {
            below += model.counts[index];
            index += 1;
        }
        self.code -= unit * below;
        // The last symbol also gets what the division left over.
        self.range = if index + 1 < N {
            unit * model.counts[index]
        } else {
            self.range - unit * below
        };
        let missing = LOW_BITS - (self.range - 1).ilog2();
        if missing > 0 {
            self.range <<= missing;
            self.code = self.code << missing | self.bits.read(io, missing)?;
        }
        model.count(index);
        Ok(model.base + index as u32)
    }
}

/// The order of the bytes in one block.
struct Block {
    flipped: bool,
    origin: usize,
}

struct Reader {
    coder: Coder,
    primary: Model<2>,
    class: Model<11>,
    ranks: Ranks,
    /// The bits of a place in a block.
    place_bits: u32,
}

/// One model for each class of ranks. The class says how large a rank is.
struct Ranks(
    Model<2>,
    Model<4>,
    Model<8>,
    Model<16>,
    Model<32>,
    Model<64>,
    Model<128>,
);

impl Ranks {
    fn new() -> Self {
        Self(
            Model::new(2, 8, 1024),
            Model::new(4, 4, 1024),
            Model::new(8, 4, 1024),
            Model::new(16, 4, 1024),
            Model::new(32, 2, 1024),
            Model::new(64, 2, 1024),
            Model::new(128, 1, 1024),
        )
    }
    /// A rank from 2 to 255, by its class from 3 to 9.
    fn read(&mut self, io: &mut Io<'_, '_>, coder: &mut Coder, class: u32) -> Result<u32, Stop> {
        match class {
            3 => coder.symbol(io, &mut self.0),
            4 => coder.symbol(io, &mut self.1),
            5 => coder.symbol(io, &mut self.2),
            6 => coder.symbol(io, &mut self.3),
            7 => coder.symbol(io, &mut self.4),
            8 => coder.symbol(io, &mut self.5),
            _ => coder.symbol(io, &mut self.6),
        }
    }
}

impl Reader {
    fn new(io: &mut Io<'_, '_>) -> Result<Self, Stop> {
        let mut reader = Self {
            coder: Coder::new(io)?,
            primary: Model::new(0, 1, 256),
            class: Model::new(0, 8, 1024),
            ranks: Ranks::new(),
            place_bits: 0,
        };
        for expected in *b"As" {
            if reader.number(io, 8)? != u32::from(expected) {
                return Err(Stop::Damaged("it is not Arsenic data"));
            }
        }
        reader.place_bits = reader.number(io, 4)? + 9;
        Ok(reader)
    }

    /// A number with its lowest bit first.
    fn number(&mut self, io: &mut Io<'_, '_>, bits: u32) -> Result<u32, Stop> {
        let mut value = 0;
        for shift in 0..bits {
            value |= self.coder.symbol(io, &mut self.primary)? << shift;
        }
        Ok(value)
    }

    /// The next block in its sorted order, or `None` after the last one.
    fn block(&mut self, io: &mut Io<'_, '_>, sorted: &mut Vec<u8>) -> Result<Option<Block>, Stop> {
        if self.number(io, 1)? == 1 {
            return Ok(None);
        }
        let flipped = self.number(io, 1)? == 1;
        let origin = self.number(io, self.place_bits)? as usize;
        // A longer block is damaged. A few symbols can ask for 2^24 bytes, so
        // the size of the fork bounds the memory and the work.
        let most = longest_block(io.left()).min(1 << self.place_bits) as usize;
        let too_long = Stop::Damaged("it unpacks to more than its size");
        let mut order: [u8; 256] = std::array::from_fn(|value| value as u8);
        sorted.clear();
        loop {
            let mut class = self.coder.symbol(io, &mut self.class)?;
            if class < 2 {
                // The digits 1 and 2 of a number to the base 2, lowest first.
                let (mut run, mut weight) = (0, 1);
                while class < 2 {
                    run += (class as usize + 1) * weight;
                    weight *= 2;
                    if run > most - sorted.len() {
                        return Err(too_long);
                    }
                    class = self.coder.symbol(io, &mut self.class)?;
                }
                sorted.resize(sorted.len() + run, order[0]);
            }
            let rank = match class {
                2 => 1,
                3..=9 => self.ranks.read(io, &mut self.coder, class)? as usize,
                _ => break,
            };
            if sorted.len() == most {
                return Err(too_long);
            }
            let byte = order[rank];
            order.copy_within(0..rank, 1);
            order[0] = byte;
            sorted.push(byte);
        }
        self.class.reset();
        self.ranks = Ranks::new();
        Ok(Some(Block { flipped, origin }))
    }
}

/// Pass the bytes of a block to `give` in the order they had before it was
/// sorted.
fn unsort(
    block: &Block,
    sorted: &[u8],
    links: &mut Vec<u32>,
    mut give: impl FnMut(u8) -> Result<(), Stop>,
) -> Result<(), Stop> {
    if block.origin >= sorted.len() {
        return Err(Stop::Damaged("a block starts outside of itself"));
    }
    let mut next = [0_u32; 256];
    for &byte in sorted {
        next[usize::from(byte)] += 1;
    }
    let mut start = 0;
    for slot in &mut next {
        start += std::mem::replace(slot, start);
    }
    links.clear();
    links.resize(sorted.len(), 0);
    for (at, &byte) in sorted.iter().enumerate() {
        let slot = &mut next[usize::from(byte)];
        links[*slot as usize] = at as u32;
        *slot += 1;
    }
    let mut at = block.origin;
    let mut steps = FLIP_STEPS.iter().cycle().map(|&step| usize::from(step));
    let mut flip = steps.next().filter(|_| block.flipped);
    for number in 0..sorted.len() {
        at = links[at] as usize;
        let mut byte = sorted[at];
        if flip == Some(number) {
            byte ^= 1;
            flip = steps.next().map(|step| number + step);
        }
        give(byte)?;
    }
    Ok(())
}

/// Four equal bytes are followed by the number of further ones. Each block
/// starts anew.
#[derive(Default)]
struct Runs {
    last: u8,
    equal: u8,
}

impl Runs {
    fn give(&mut self, io: &mut Io<'_, '_>, byte: u8) -> Result<(), Stop> {
        if self.equal == 4 {
            self.equal = 0;
            return io.run(self.last, byte.into());
        }
        self.equal = if self.equal > 0 && byte == self.last {
            self.equal + 1
        } else {
            1
        };
        self.last = byte;
        io.put(byte)
    }
}

pub(super) fn decode(io: &mut Io<'_, '_>) -> Result<(), Stop> {
    let mut reader = Reader::new(io)?;
    // Both tables get their full size at once, as growing would take more
    // memory for a moment than was asked for.
    let most = longest_block(io.size()).min(1 << reader.place_bits) as usize;
    let mut sorted = Vec::new();
    let mut links = Vec::new();
    if sorted.try_reserve_exact(most).is_err() || links.try_reserve_exact(most).is_err() {
        return Err(ArchiveError::LimitExceeded("StuffIt block memory".into()).into());
    }
    while let Some(block) = reader.block(io, &mut sorted)? {
        let mut runs = Runs::default();
        unsort(&block, &sorted, &mut links, |byte| runs.give(io, byte))?;
    }
    let expected = reader.number(io, 32)?;
    if io.left() > 0 {
        return Err(Stop::Damaged("it unpacks to less than its size"));
    }
    if io.crc32()? != expected {
        return Err(Stop::Damaged("it does not match its checksum"));
    }
    Ok(())
}
