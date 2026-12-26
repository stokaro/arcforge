//! The bzip2 of NSIS installers (#1088). The blocks are coded as in bzip2,
//! and what frames them is not: no `BZh` signature, a mark of one byte
//! before each block and at the end, no checksums, and no bit for the
//! randomized blocks of old bzip2. A block starts at any bit and nothing
//! says where the next one does, so the headers that the bzip2 crate needs
//! cannot be put in before the data is decoded.
//!
//! The format is that of `Source/bzip2` in NSIS 3.11. The code is
//! ArcForge's own.

use std::io::{Read, Write};
use std::time::Instant;

use super::super::super::stream::{DecodeBudget, Decoded, StreamFailure};
use super::{read_failure, stop};

/// NSIS packs with the largest block of bzip2.
const BLOCK: usize = 900_000;
/// What a block of this size can use: one for each 50 symbols.
const SELECTORS: usize = 18_002;
const GROUP: u32 = 50;
const MAX_BITS: u32 = 20;
/// A code up to this length takes one lookup.
const FAST_BITS: u32 = 10;
/// Two symbols for runs, 255 positions of the list, and the end.
const SYMBOLS: usize = 258;
const CHUNK: usize = 64 * 1024;

const BLOCK_MARK: u32 = 0x31;
const END_MARK: u32 = 0x17;

/// The memory that a decoder holds: a block with its links, the tables and
/// the buffers.
pub(in super::super) const MEMORY: u64 = BLOCK as u64 * 4 + 512 * 1024;

fn damaged(detail: &str) -> StreamFailure {
    StreamFailure::Damaged {
        detail: format!("NSIS bzip2: {detail}"),
    }
}

/// The input as bits, the highest one of each byte first.
struct Bits<'a, 'b> {
    input: &'a mut dyn Read,
    budget: &'a DecodeBudget<'b>,
    buffer: Vec<u8>,
    at: usize,
    filled: usize,
    /// The next bits, at the top.
    bits: u64,
    count: u32,
    read: u64,
}

impl<'a, 'b> Bits<'a, 'b> {
    fn new(input: &'a mut dyn Read, budget: &'a DecodeBudget<'b>) -> Self {
        Self {
            input,
            budget,
            buffer: vec![0; CHUNK],
            at: 0,
            filled: 0,
            bits: 0,
            count: 0,
            read: 0,
        }
    }

    fn fetch(&mut self) -> Result<bool, StreamFailure> {
        stop(self.budget.cancel)?;
        let count = self.input.read(&mut self.buffer).map_err(read_failure)?;
        self.at = 0;
        self.filled = count;
        self.read += count as u64;
        if self.read > self.budget.max_input {
            return Err(StreamFailure::Limit {
                limit: self.budget.input_limit.to_owned(),
            });
        }
        Ok(count > 0)
    }

    /// Hold at least `MAX_BITS` bits, or all that are left.
    fn fill(&mut self) -> Result<(), StreamFailure> {
        while self.count <= 56 {
            if self.at == self.filled && !self.fetch()? {
                break;
            }
            self.bits |= u64::from(self.buffer[self.at]) << (56 - self.count);
            self.at += 1;
            self.count += 8;
        }
        Ok(())
    }

    fn drop_bits(&mut self, count: u32) -> Result<(), StreamFailure> {
        self.count = self
            .count
            .checked_sub(count)
            .ok_or(StreamFailure::Truncated)?;
        self.bits <<= count;
        Ok(())
    }

    /// The next 1 to 24 bits.
    fn take(&mut self, count: u32) -> Result<u32, StreamFailure> {
        if self.count < count {
            self.fill()?;
        }
        let value = (self.bits >> (64 - count)) as u32;
        self.drop_bits(count)?;
        Ok(value)
    }

    fn flag(&mut self) -> Result<bool, StreamFailure> {
        Ok(self.take(1)? == 1)
    }

    /// The bytes that the data took. The last one can have unused bits.
    fn position(&self) -> u64 {
        self.read - (self.filled - self.at) as u64 - u64::from(self.count / 8)
    }

    fn at_end(&mut self) -> Result<bool, StreamFailure> {
        Ok(self.count < 8 && self.at == self.filled && !self.fetch()?)
    }
}

/// One Huffman code.
struct Table {
    /// By the next `FAST_BITS` bits: the symbol and its length, or 0.
    fast: Vec<u16>,
    /// By length: the first code after those of the length, at the top of
    /// `MAX_BITS` bits, and what to add to a code to find its symbol.
    limit: [u32; MAX_BITS as usize + 2],
    first: [i32; MAX_BITS as usize + 2],
    symbols: Vec<u16>,
}

impl Table {
    fn new(lengths: &[u8]) -> Self {
        let mut counts = [0_u32; MAX_BITS as usize + 2];
        for &length in lengths {
            counts[usize::from(length)] += 1;
        }
        let mut symbols = Vec::with_capacity(lengths.len());
        for length in 1..=MAX_BITS as u8 {
            let of_length = |(_, own): &(usize, &u8)| **own == length;
            let found = lengths.iter().enumerate().filter(of_length);
            symbols.extend(found.map(|(symbol, _)| symbol as u16));
        }
        let mut table = Self {
            fast: vec![0; 1 << FAST_BITS],
            limit: [0; MAX_BITS as usize + 2],
            first: [0; MAX_BITS as usize + 2],
            symbols,
        };
        let (mut code, mut index) = (0_u32, 0_u32);
        for length in 1..=MAX_BITS {
            let count = counts[length as usize];
            table.first[length as usize] = index as i32 - code as i32;
            if length <= FAST_BITS {
                for own in 0..count {
                    // A code that is too full has more codes than bits. What
                    // is outside is no code, and the rest is found below.
                    let start = ((code + own) << (FAST_BITS - length)) as usize;
                    let symbol = table.symbols[(index + own) as usize];
                    let end = start + (1 << (FAST_BITS - length));
                    if let Some(range) = table.fast.get_mut(start..end) {
                        range.fill(symbol << 5 | length as u16);
                    }
                }
            }
            code += count;
            index += count;
            table.limit[length as usize] = code.saturating_mul(1 << (MAX_BITS - length));
            code <<= 1;
        }
        table
    }

    fn symbol(&self, bits: &mut Bits<'_, '_>) -> Result<u16, StreamFailure> {
        if bits.count < MAX_BITS {
            bits.fill()?;
        }
        let fast = self.fast[(bits.bits >> (64 - FAST_BITS)) as usize];
        if fast != 0 {
            bits.drop_bits(u32::from(fast & 31))?;
            return Ok(fast >> 5);
        }
        let next = (bits.bits >> (64 - MAX_BITS)) as u32;
        for length in 1..=MAX_BITS {
            if next < self.limit[length as usize] {
                bits.drop_bits(length)?;
                let code = (next >> (MAX_BITS - length)) as i32;
                return usize::try_from(code + self.first[length as usize])
                    .ok()
                    .and_then(|index| self.symbols.get(index))
                    .copied()
                    .ok_or_else(|| damaged("a code that is not in its table"));
            }
        }
        Err(if bits.count < MAX_BITS {
            StreamFailure::Truncated
        } else {
            damaged("a code that is not in its table")
        })
    }
}

/// Take entry `index` of a list to its front.
fn to_front(list: &mut [u8], index: usize) -> u8 {
    let value = list[index];
    list.copy_within(..index, 1);
    list[0] = value;
    value
}

/// Read the block after its mark into the low bytes of `block`, whose upper
/// bits then lead from each byte to the next. Returns the first link.
fn read_block(bits: &mut Bits<'_, '_>, block: &mut Vec<u32>) -> Result<u32, StreamFailure> {
    let origin = bits.take(24)? as usize;
    let ranges = bits.take(16)?;
    let mut used = Vec::with_capacity(256);
    for range in 0..16_u32 {
        if ranges & 0x8000 >> range != 0 {
            let values = bits.take(16)?;
            let present = (0..16).filter(|value| values & 0x8000 >> value != 0);
            used.extend(present.map(|value| (range * 16 + value) as u8));
        }
    }
    if used.is_empty() {
        return Err(damaged("a block without byte values"));
    }
    let end = used.len() as u16 + 1;
    let groups = bits.take(3)? as usize;
    let count = bits.take(15)? as usize;
    if !(2..=6).contains(&groups) || count == 0 {
        return Err(damaged("an impossible number of code tables"));
    }
    let mut selectors = Vec::with_capacity(count.min(SELECTORS));
    let mut order = [0, 1, 2, 3, 4, 5];
    for _ in 0..count {
        let mut index = 0;
        while bits.flag()? {
            index += 1;
            if index == groups {
                return Err(damaged("a code table that does not exist"));
            }
        }
        // Some writers of bzip2 have selectors that no block can use.
        if selectors.len() < SELECTORS {
            selectors.push(to_front(&mut order, index));
        }
    }
    let mut tables = Vec::with_capacity(groups);
    for _ in 0..groups {
        let mut lengths = [0; SYMBOLS];
        let lengths = &mut lengths[..usize::from(end) + 1];
        let mut length = bits.take(5)?;
        for own in &mut *lengths {
            loop {
                if !(1..=MAX_BITS).contains(&length) {
                    return Err(damaged("an impossible code length"));
                }
                if !bits.flag()? {
                    break;
                }
                if bits.flag()? {
                    length -= 1;
                } else {
                    length += 1;
                }
            }
            *own = length as u8;
        }
        tables.push(Table::new(lengths));
    }

    block.clear();
    let mut counts = [0_u32; 256];
    let mut list = [0; 256];
    list[..used.len()].copy_from_slice(&used);
    let mut selectors = selectors.into_iter();
    let mut table = &tables[0];
    let mut left = 0;
    // The length of a run is a number with the digits 1 and 2.
    let (mut run, mut digit) = (0_usize, 1_usize);
    loop {
        if left == 0 {
            let selector = selectors
                .next()
                .ok_or_else(|| damaged("more data than code tables for it"))?;
            table = &tables[usize::from(selector)];
            left = GROUP;
        }
        left -= 1;
        let symbol = table.symbol(bits)?;
        if symbol <= 1 {
            if digit > BLOCK {
                return Err(damaged("a run that is longer than a block"));
            }
            run += digit << symbol;
            digit <<= 1;
            continue;
        }
        if run > 0 {
            if run > BLOCK - block.len() {
                return Err(damaged("a block that is too long"));
            }
            counts[usize::from(list[0])] += run as u32;
            block.resize(block.len() + run, u32::from(list[0]));
            (run, digit) = (0, 1);
        }
        if symbol == end {
            break;
        }
        if block.len() == BLOCK {
            return Err(damaged("a block that is too long"));
        }
        let value = to_front(&mut list, usize::from(symbol) - 1);
        counts[usize::from(value)] += 1;
        block.push(u32::from(value));
    }
    if origin >= block.len() {
        return Err(damaged("a block that starts outside its data"));
    }

    let mut next = [0_u32; 256];
    let mut sum = 0;
    for (next, count) in next.iter_mut().zip(counts) {
        *next = sum;
        sum += count;
    }
    for index in 0..block.len() {
        let next = &mut next[(block[index] & 0xff) as usize];
        block[*next as usize] |= (index as u32) << 8;
        *next += 1;
    }
    Ok(block[origin] >> 8)
}

/// Decoded data on its way to the sink.
struct Output<'a, 'b> {
    sink: &'a mut dyn Write,
    budget: &'a DecodeBudget<'b>,
    buffer: Vec<u8>,
    written: u64,
}

impl Output<'_, '_> {
    fn push(&mut self, value: u8, count: usize) -> Result<(), StreamFailure> {
        self.buffer.resize(self.buffer.len() + count, value);
        if self.buffer.len() >= CHUNK {
            self.flush()?;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<(), StreamFailure> {
        stop(self.budget.cancel)?;
        let limit = |limit: &str| StreamFailure::Limit {
            limit: limit.to_owned(),
        };
        if (self.budget.deadline).is_some_and(|deadline| Instant::now() >= deadline) {
            return Err(limit(self.budget.time_limit));
        }
        self.written += self.buffer.len() as u64;
        if self.written > self.budget.max_output {
            return Err(limit(self.budget.output_limit));
        }
        self.sink.write_all(&self.buffer).map_err(read_failure)?;
        self.buffer.clear();
        Ok(())
    }
}

pub(super) fn decode(
    input: &mut dyn Read,
    sink: &mut dyn Write,
    budget: &DecodeBudget<'_>,
) -> Result<Decoded, StreamFailure> {
    if let Some(limit) = budget.memory.limit_for(MEMORY) {
        return Err(StreamFailure::Memory {
            needed: MEMORY,
            limit,
        });
    }
    let mut bits = Bits::new(input, budget);
    let mut output = Output {
        sink,
        budget,
        buffer: Vec::with_capacity(CHUNK + 256),
        written: 0,
    };
    let mut block = Vec::new();
    loop {
        match bits.take(8)? {
            BLOCK_MARK => {}
            END_MARK => break,
            _ => return Err(damaged("neither a block nor the end of the data")),
        }
        let mut link = read_block(&mut bits, &mut block)?;
        // Four equal bytes are followed by the number of further ones.
        let (mut last, mut equal) = (0, 0);
        for _ in 0..block.len() {
            let entry = block[link as usize];
            let value = entry as u8;
            link = entry >> 8;
            if equal == 4 {
                output.push(last, usize::from(value))?;
                equal = 0;
            } else {
                equal = if equal > 0 && value == last {
                    equal + 1
                } else {
                    1
                };
                last = value;
                output.push(value, 1)?;
            }
        }
        output.flush()?;
    }
    output.flush()?;
    let input_bytes = bits.position();
    if !bits.at_end()? {
        return Err(StreamFailure::TrailingData {
            offset: Some(input_bytes),
        });
    }
    Ok(Decoded {
        bytes: output.written,
        input_bytes,
        members: 1,
        checked: false,
        skipped: 0,
        trailing: None,
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use bzip2::Compression;
    use bzip2::write::BzEncoder;

    use super::super::super::super::{CancellationToken, DecoderMemory};
    use super::*;

    struct Writer {
        bytes: Vec<u8>,
        free: u32,
    }

    impl Writer {
        fn put(&mut self, bit: bool) {
            if self.free == 0 {
                self.bytes.push(0);
                self.free = 8;
            }
            self.free -= 1;
            *self.bytes.last_mut().unwrap() |= u8::from(bit) << self.free;
        }

        fn mark(&mut self, mark: u32) {
            for bit in (0..8).rev() {
                self.put(mark >> bit & 1 == 1);
            }
        }
    }

    /// What the bzip2 crate writes, with the framing of NSIS: the marks of
    /// 48 bits become one byte, and the checksums and the bit of the
    /// randomized blocks go.
    fn packed(data: &[u8], level: u32) -> Vec<u8> {
        let mut encoder = BzEncoder::new(Vec::new(), Compression::new(level));
        encoder.write_all(data).unwrap();
        let standard = encoder.finish().unwrap();
        let bit = |at: usize| standard[at / 8] >> (7 - at % 8) & 1 == 1;
        let mut out = Writer {
            bytes: Vec::new(),
            free: 0,
        };
        let (mut at, mut last) = (32, 0_u64);
        loop {
            // Each block, and the end, is found by its mark.
            let mark = (at..at + 48).fold(0, |mark, at| mark << 1 | u64::from(bit(at)));
            match mark {
                0x3141_5926_5359 => {
                    out.mark(BLOCK_MARK);
                    at += 48 + 32 + 1;
                    last = 1;
                }
                0x1772_4538_5090 => {
                    out.mark(END_MARK);
                    return out.bytes;
                }
                _ => {
                    assert_eq!(last, 1, "data before the first block");
                    out.put(bit(at));
                    at += 1;
                }
            }
        }
    }

    fn unpacked_with(
        data: &[u8],
        change: impl FnOnce(&mut DecodeBudget<'_>),
    ) -> Result<(Vec<u8>, Decoded), StreamFailure> {
        let cancel = CancellationToken::new();
        let mut budget = DecodeBudget {
            max_output: u64::MAX,
            output_limit: "output bytes",
            max_input: u64::MAX,
            input_limit: "input bytes",
            deadline: None,
            time_limit: "time",
            cancel: &cancel,
            memory: DecoderMemory::Allowed(MEMORY),
            recorded_size: None,
        };
        change(&mut budget);
        let mut out = Vec::new();
        let decoded = decode(&mut &*data, &mut out, &budget)?;
        Ok((out, decoded))
    }

    fn unpacked(data: &[u8]) -> Result<Vec<u8>, StreamFailure> {
        unpacked_with(data, |_| {}).map(|(bytes, _)| bytes)
    }

    fn noise(count: usize, values: u32) -> Vec<u8> {
        let mut state = 0x2545_f491_u32;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 8) % values
        };
        (0..count).map(|_| next() as u8).collect()
    }

    #[test]
    fn data_of_the_bzip2_crate_is_the_same_without_its_framing() {
        let text = b"Paper, ink and a long afternoon.\n".repeat(9000);
        let every: Vec<u8> = (0..=255).collect();
        let mut runs = Vec::new();
        for length in 1..700 {
            runs.resize(runs.len() + length, length as u8);
        }
        for data in [
            b"a".to_vec(),
            b"aaaa".to_vec(),
            vec![0; 2_500_000],
            every,
            runs,
            text,
            noise(1_000_000, 256),
            noise(1_900_001, 3),
        ] {
            for level in [1, 9] {
                let packed = packed(&data, level);
                let (bytes, decoded) = unpacked_with(&packed, |_| {}).unwrap();
                assert!(bytes == data, "{} bytes, level {level}", data.len());
                assert_eq!(decoded.bytes, data.len() as u64);
                assert_eq!(decoded.input_bytes, packed.len() as u64);
                assert!(!decoded.checked);
            }
        }
        assert_eq!(unpacked(&[END_MARK as u8]).unwrap(), b"");
    }

    #[test]
    fn each_limit_and_cancel_stop_the_decoder() {
        let data = noise(300_000, 200);
        let packed = packed(&data, 9);
        let limit = |change: fn(&mut DecodeBudget<'_>), name: &str| {
            let error = unpacked_with(&packed, change).unwrap_err();
            assert_eq!(error, StreamFailure::Limit { limit: name.into() });
        };
        limit(|budget| budget.max_output = 299_999, "output bytes");
        limit(|budget| budget.max_input = 1000, "input bytes");
        limit(|budget| budget.deadline = Some(Instant::now()), "time");
        let stopped = CancellationToken::new();
        stopped.cancel();
        let error = unpacked_with(&packed, |budget| {
            budget.memory = DecoderMemory::Allowed(MEMORY - 1);
        })
        .unwrap_err();
        assert!(matches!(
            error,
            StreamFailure::Memory { needed: MEMORY, .. }
        ));
        let mut out = Vec::new();
        let budget = DecodeBudget {
            max_output: u64::MAX,
            output_limit: "",
            max_input: u64::MAX,
            input_limit: "",
            deadline: None,
            time_limit: "",
            cancel: &stopped,
            memory: DecoderMemory::Allowed(MEMORY),
            recorded_size: None,
        };
        let error = decode(&mut &*packed, &mut out, &budget).unwrap_err();
        assert_eq!(error, StreamFailure::Cancelled);
        assert!(out.is_empty());
    }

    #[test]
    fn cut_and_changed_data_is_never_a_panic_and_never_complete() {
        let data = b"Paper and ink\n".repeat(90);
        let whole = packed(&data, 9);
        for length in 0..whole.len() {
            assert_eq!(
                unpacked(&whole[..length]).unwrap_err(),
                StreamFailure::Truncated,
                "{length} bytes"
            );
        }
        let mut longer = whole.clone();
        longer.push(0);
        assert!(matches!(
            unpacked(&longer),
            Err(StreamFailure::TrailingData { offset: Some(at) }) if at == whole.len() as u64
        ));
        for at in 0..whole.len() * 8 {
            let mut changed = whole.clone();
            changed[at / 8] ^= 1 << (at % 8);
            // Without checksums some changes give other data.
            let _ = unpacked(&changed);
        }
        for seed in 0..200 {
            let mut random = noise(2000 + seed, 256);
            random[0] = BLOCK_MARK as u8;
            let _ = unpacked(&random);
        }
    }
}
