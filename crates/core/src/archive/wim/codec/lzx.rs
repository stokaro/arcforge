//! LZX, as a WIM file uses it.
//!
//! Adapted from burnout-wim 3.4.1 (MIT, Stiven Gjekaj);
//! `docs/burnout-wim-reuse.md` lists the changes.
//!
//! Each chunk of a resource is compressed alone, so each call here starts
//! with empty code lengths and the three recent offsets at 1. After the
//! chunk is decoded, the translation of x86 CALL targets is undone, with the
//! file size fixed at 12,000,000 as the WIM format fixes it.
//!
//! The description of the format is public: Microsoft documents LZX in
//! "LZX DELTA Compression and Decompression" and in the Cabinet SDK. This
//! code is new, and follows those descriptions. The encoder is ArcForge's
//! own, and is no part of burnout-wim.

use super::encode::{ChunkEncoder, Item, Search, code_lengths, codes, equal, is_long_enough};
use super::huffman::{Bits, Huffman};

const MIN_MATCH: usize = 2;
const NUM_CHARS: usize = 256;
const LEN_SYMBOLS: usize = 249;
const PRETREE_SYMBOLS: usize = 20;
const ALIGNED_SYMBOLS: usize = 8;
const MAX_OFFSET_SLOTS: usize = 50;
const DEFAULT_BLOCK: usize = 32768;
/// The file size that the WIM format gives the translation of CALL targets.
const E8_FILE_SIZE: i32 = 12_000_000;

const VERBATIM: u32 = 1;
const ALIGNED: u32 = 2;
const UNCOMPRESSED: u32 = 3;

/// The count of offset slots for a window of `1 << order` bytes.
fn offset_slots(order: u32) -> Option<usize> {
    Some(match order {
        15 => 30,
        16 => 32,
        17 => 34,
        18 => 36,
        19 => 38,
        20 => 42,
        21 => 50,
        _ => return None,
    })
}

/// The extra bits and the first offset of each slot.
fn slot_tables() -> ([u32; MAX_OFFSET_SLOTS], [u32; MAX_OFFSET_SLOTS]) {
    let mut extra = [0u32; MAX_OFFSET_SLOTS];
    let mut base = [0u32; MAX_OFFSET_SLOTS];
    for i in 0..MAX_OFFSET_SLOTS {
        extra[i] = if i < 4 {
            0
        } else {
            ((i as u32 - 2) / 2).min(17)
        };
        if i > 0 {
            base[i] = base[i - 1] + (1 << extra[i - 1]);
        }
    }
    (extra, base)
}

/// The window order for chunks of `chunk_bytes`: the smallest power of two
/// that holds a chunk, and at least 2^15.
pub fn window_order(chunk_bytes: u32) -> Option<u32> {
    let order = chunk_bytes
        .max(1)
        .next_power_of_two()
        .trailing_zeros()
        .max(15);
    offset_slots(order).map(|_| order)
}

/// Decompress one chunk into `out`, which has the size of the chunk before
/// compression.
pub fn decompress(input: &[u8], out: &mut [u8], order: u32) -> Result<(), String> {
    let slots = offset_slots(order).ok_or_else(|| format!("an LZX window of 2^{order} bytes"))?;
    let main_symbols = NUM_CHARS + 8 * slots;
    let (extra_bits, slot_base) = slot_tables();
    let mut main_lens = [0u8; NUM_CHARS + 8 * MAX_OFFSET_SLOTS];
    let mut len_lens = [0u8; LEN_SYMBOLS];
    let mut recent = [1usize; 3];
    let mut bits = Bits::new(input);
    let mut pos = 0usize;

    while pos < out.len() {
        let kind = bits.read(3);
        let mut size = if bits.read(1) == 1 {
            DEFAULT_BLOCK
        } else {
            let mut size = bits.read(16) as usize;
            if order >= 16 {
                size = (size << 8) | bits.read(8) as usize;
            }
            size
        };
        if size == 0 {
            return Err("an LZX block of 0 bytes".to_string());
        }
        size = size.min(out.len() - pos);
        let end = pos + size;

        match kind {
            VERBATIM | ALIGNED => {
                let aligned = if kind == ALIGNED {
                    let mut lens = [0u8; ALIGNED_SYMBOLS];
                    for l in &mut lens {
                        *l = bits.read(3) as u8;
                    }
                    Some(Huffman::new(&lens)?)
                } else {
                    None
                };
                read_lengths(&mut bits, &mut main_lens[..NUM_CHARS])?;
                read_lengths(&mut bits, &mut main_lens[NUM_CHARS..main_symbols])?;
                let main = Huffman::new(&main_lens[..main_symbols])?;
                read_lengths(&mut bits, &mut len_lens)?;
                let lengths = Huffman::new(&len_lens)?;

                while pos < end {
                    let symbol = main.decode(&mut bits)? as usize;
                    if symbol < NUM_CHARS {
                        out[pos] = symbol as u8;
                        pos += 1;
                        continue;
                    }
                    let symbol = symbol - NUM_CHARS;
                    let header = symbol & 7;
                    let slot = symbol >> 3;
                    let mut length = header + MIN_MATCH;
                    if header == 7 {
                        length += lengths.decode(&mut bits)? as usize;
                    }
                    let offset = if slot < 3 {
                        recent.swap(0, slot);
                        recent[0]
                    } else {
                        let extra = extra_bits[slot];
                        let formatted = match &aligned {
                            Some(tree) if extra >= 3 => {
                                slot_base[slot]
                                    + (bits.read(extra - 3) << 3)
                                    + tree.decode(&mut bits)?
                            }
                            _ => slot_base[slot] + bits.read(extra),
                        };
                        let offset = formatted as usize - 2;
                        recent = [offset, recent[0], recent[1]];
                        offset
                    };
                    if offset == 0 || offset > pos {
                        return Err(format!(
                            "an LZX match reaches {offset} bytes back from byte {pos}"
                        ));
                    }
                    if length > end - pos {
                        return Err("an LZX match goes past the end of its block".to_string());
                    }
                    for i in pos..pos + length {
                        out[i] = out[i - offset];
                    }
                    pos += length;
                }
            }
            UNCOMPRESSED => {
                bits.align();
                let header = bits
                    .take_bytes(12)
                    .ok_or("an uncompressed LZX block ends in its header")?;
                for (i, r) in recent.iter_mut().enumerate() {
                    let value = u32::from_le_bytes(header[4 * i..4 * i + 4].try_into().unwrap());
                    if value == 0 {
                        return Err(
                            "an uncompressed LZX block gives a recent offset of 0".to_string()
                        );
                    }
                    *r = value as usize;
                }
                let bytes = bits
                    .take_bytes(size)
                    .ok_or("an uncompressed LZX block ends before its size")?;
                out[pos..end].copy_from_slice(bytes);
                pos = end;
                if size % 2 == 1 {
                    // The block keeps the stream on 16-bit words.
                    let _ = bits.take_bytes(1);
                }
            }
            other => return Err(format!("an LZX block of type {other}")),
        }
        if bits.overrun() {
            return Err("the LZX data ends before the chunk does".to_string());
        }
    }
    undo_e8(out);
    Ok(())
}

/// Read code lengths through a pretree. Each length is coded as its change
/// from the length that the previous block gave the same symbol.
fn read_lengths(bits: &mut Bits, lens: &mut [u8]) -> Result<(), String> {
    let mut pre = [0u8; PRETREE_SYMBOLS];
    for l in &mut pre {
        *l = bits.read(4) as u8;
    }
    let pretree = Huffman::new(&pre)?;
    let mut i = 0;
    while i < lens.len() {
        let symbol = pretree.decode(bits)?;
        match symbol {
            0..=16 => {
                lens[i] = ((lens[i] as u32 + 17 - symbol) % 17) as u8;
                i += 1;
            }
            17 | 18 => {
                let run = match symbol {
                    17 => 4 + bits.read(4),
                    _ => 20 + bits.read(5),
                } as usize;
                let stop = (i + run).min(lens.len());
                lens[i..stop].fill(0);
                i = stop;
            }
            _ => {
                let run = 4 + bits.read(1) as usize;
                let next = pretree.decode(bits)?;
                if next > 17 {
                    return Err(format!("a run of code lengths gives the symbol {next}"));
                }
                let value = ((lens[i] as u32 + 17 - next) % 17) as u8;
                let stop = (i + run).min(lens.len());
                lens[i..stop].fill(value);
                i = stop;
            }
        }
    }
    Ok(())
}

/// Undo the translation of the targets of x86 CALL instructions.
fn undo_e8(data: &mut [u8]) {
    if data.len() <= 10 {
        return;
    }
    let tail = data.len() - 10;
    let mut i = 0;
    while i < tail {
        if data[i] != 0xE8 {
            i += 1;
            continue;
        }
        let at = i as i32;
        let target = i32::from_le_bytes(data[i + 1..i + 5].try_into().unwrap());
        let relative = if target >= 0 {
            (target < E8_FILE_SIZE).then(|| target - at)
        } else {
            (target >= -at).then(|| target + E8_FILE_SIZE)
        };
        if let Some(r) = relative {
            data[i + 1..i + 5].copy_from_slice(&r.to_le_bytes());
        }
        i += 5;
    }
}

/// A block ends after this many bytes, so its codes fit what it holds.
const BLOCK_TARGET: usize = 1 << 16;
const MAX_MATCH: usize = 257;
/// The length of a short match that its main symbol holds.
const LENGTHS_IN_MAIN: usize = 7;
const MAX_CODE: usize = 16;
const MAX_PRETREE_CODE: usize = 15;

/// Compress one chunk into `output`, in verbatim blocks. `input` is at most a
/// window of `1 << order` bytes.
pub(super) fn compress(encoder: &mut ChunkEncoder, input: &[u8], order: u32, output: &mut Vec<u8>) {
    let Some(slots) = offset_slots(order) else {
        output.extend_from_slice(input);
        return;
    };
    let ChunkEncoder {
        search,
        items,
        translated,
    } = encoder;
    translated.clear();
    translated.extend_from_slice(input);
    apply_e8(translated);
    let data = translated.as_slice();
    search.start(data.len());
    // The format keeps three values of the distance for the recent ones.
    let farthest = (1 << order) - 3;
    let mut recent = [1_usize; 3];
    let mut lengths = Lengths::new(slots);
    let mut words = Words::new(output);
    let mut at = 0;
    while at < data.len() {
        let start = at;
        let target = data.len().min(start + BLOCK_TARGET);
        items.clear();
        while at < target {
            let (length, distance) = choose(search, data, at, target, farthest, &recent);
            if length == 0 {
                items.push(Item {
                    length: 0,
                    value: data[at].into(),
                });
                at += 1;
                continue;
            }
            let slot = recent.iter().position(|&known| known == distance);
            // Values 0 to 2 name a recent distance, and the others are the
            // distance and 2 more.
            let value = match slot {
                Some(slot) => {
                    recent.swap(0, slot);
                    slot
                }
                None => {
                    recent = [distance, recent[0], recent[1]];
                    distance + 2
                }
            };
            items.push(Item {
                length: length as u32,
                value: value as u32,
            });
            at += length;
        }
        write_block(&mut words, items, at - start, order, &mut lengths);
    }
    words.finish();
}

/// The match to take at `at`, or a length of 0 for a literal.
fn choose(
    search: &mut Search,
    data: &[u8],
    at: usize,
    end: usize,
    farthest: usize,
    recent: &[usize; 3],
) -> (usize, usize) {
    let found = best_match(search, data, at, end, farthest, recent);
    if found.0 == 0 || is_long_enough(found.0) || at + 1 >= end {
        return found;
    }
    // A longer match that starts at the next byte is worth a literal.
    let next = best_match(search, data, at + 1, end, farthest, recent);
    if next.0 > found.0 { (0, 0) } else { found }
}

fn best_match(
    search: &mut Search,
    data: &[u8],
    at: usize,
    end: usize,
    farthest: usize,
    recent: &[usize; 3],
) -> (usize, usize) {
    let longest = MAX_MATCH.min(end - at);
    let mut again = (0, 0);
    for &distance in recent {
        if distance <= at {
            let length = equal(data, at - distance, at, longest);
            if length >= MIN_MATCH && length > again.0 {
                again = (length, distance);
            }
        }
    }
    if is_long_enough(again.0) {
        return again;
    }
    let (length, distance) = search.find(data, at, longest, farthest);
    // The distance of a match costs about the bits of its value, and a recent
    // distance costs none.
    let far = length == 3 && distance > 1 << 12;
    if length == 0 || far || again.0 + 1 >= length {
        again
    } else {
        (length, distance)
    }
}

/// The slot of a distance value: the one whose first value is at most it.
fn slot_of(value: u32, base: &[u32; MAX_OFFSET_SLOTS]) -> usize {
    base.partition_point(|&first| first <= value) - 1
}

/// The code lengths of the block before, which the next ones are written as
/// changes of.
struct Lengths {
    main: Vec<u8>,
    length: [u8; LEN_SYMBOLS],
    extra: [u32; MAX_OFFSET_SLOTS],
    base: [u32; MAX_OFFSET_SLOTS],
}

impl Lengths {
    fn new(slots: usize) -> Self {
        let (extra, base) = slot_tables();
        Self {
            main: vec![0; NUM_CHARS + 8 * slots],
            length: [0; LEN_SYMBOLS],
            extra,
            base,
        }
    }
}

/// The main symbol of an item, and the length symbol of a long match.
fn symbols(item: Item, base: &[u32; MAX_OFFSET_SLOTS]) -> (usize, Option<usize>) {
    if item.length == 0 {
        return (item.value as usize, None);
    }
    let length = item.length as usize - MIN_MATCH;
    let header = length.min(LENGTHS_IN_MAIN);
    let main = NUM_CHARS + 8 * slot_of(item.value, base) + header;
    let more = (header == LENGTHS_IN_MAIN).then(|| length - LENGTHS_IN_MAIN);
    (main, more)
}

fn write_block(
    words: &mut Words<'_>,
    items: &[Item],
    size: usize,
    order: u32,
    before: &mut Lengths,
) {
    let mut main_counts = vec![0_u32; before.main.len()];
    let mut length_counts = [0_u32; LEN_SYMBOLS];
    for &item in items {
        let (main, length) = symbols(item, &before.base);
        main_counts[main] += 1;
        if let Some(length) = length {
            length_counts[length] += 1;
        }
    }
    let mut main = vec![0; main_counts.len()];
    let mut length = [0; LEN_SYMBOLS];
    code_lengths(&main_counts, MAX_CODE, &mut main);
    code_lengths(&length_counts, MAX_CODE, &mut length);

    words.put(VERBATIM, 3);
    if size == DEFAULT_BLOCK {
        words.put(1, 1);
    } else {
        words.put(0, 1);
        if order >= 16 {
            words.put((size >> 8) as u32, 16);
            words.put((size & 0xff) as u32, 8);
        } else {
            words.put(size as u32, 16);
        }
    }
    write_lengths(words, &before.main[..NUM_CHARS], &main[..NUM_CHARS]);
    write_lengths(words, &before.main[NUM_CHARS..], &main[NUM_CHARS..]);
    write_lengths(words, &before.length, &length);

    let main_codes = codes(&main);
    let length_codes = codes(&length);
    for &item in items {
        let (symbol, more) = symbols(item, &before.base);
        words.put(main_codes[symbol], main[symbol].into());
        if let Some(more) = more {
            words.put(length_codes[more], length[more].into());
        }
        if item.length != 0 {
            let slot = slot_of(item.value, &before.base);
            words.put(item.value - before.base[slot], before.extra[slot]);
        }
    }
    before.main = main;
    before.length = length;
}

/// Write code lengths through a pretree, each as its change from the one that
/// the block before gave the symbol.
fn write_lengths(words: &mut Words<'_>, before: &[u8], lengths: &[u8]) {
    // A pretree symbol, and the bits that follow it.
    let mut steps: Vec<(usize, u32, u32)> = Vec::new();
    let change = |at: usize| usize::from((before[at] + 17 - lengths[at]) % 17);
    let mut at = 0;
    while at < lengths.len() {
        let same = lengths[at..]
            .iter()
            .take_while(|&&length| length == lengths[at])
            .count();
        let run = if lengths[at] == 0 && same >= 20 {
            let run = same.min(51);
            steps.push((18, run as u32 - 20, 5));
            run
        } else if lengths[at] == 0 && same >= 4 {
            let run = same.min(19);
            steps.push((17, run as u32 - 4, 4));
            run
        } else if same >= 4 {
            let run = same.min(5);
            steps.push((19, run as u32 - 4, 1));
            steps.push((change(at), 0, 0));
            run
        } else {
            steps.push((change(at), 0, 0));
            1
        };
        at += run;
    }
    let mut counts = [0_u32; PRETREE_SYMBOLS];
    for &(symbol, _, _) in &steps {
        counts[symbol] += 1;
    }
    let mut pretree = [0; PRETREE_SYMBOLS];
    code_lengths(&counts, MAX_PRETREE_CODE, &mut pretree);
    for &length in &pretree {
        words.put(length.into(), 4);
    }
    let pretree_codes = codes(&pretree);
    for (symbol, value, bits) in steps {
        words.put(pretree_codes[symbol], pretree[symbol].into());
        words.put(value, bits);
    }
}

/// Writes bits into 16-bit words, the high bit of a word first.
struct Words<'a> {
    output: &'a mut Vec<u8>,
    held: u64,
    count: u32,
}

impl<'a> Words<'a> {
    fn new(output: &'a mut Vec<u8>) -> Self {
        Self {
            output,
            held: 0,
            count: 0,
        }
    }

    fn put(&mut self, value: u32, bits: u32) {
        self.held = self.held << bits | u64::from(value);
        self.count += bits;
        while self.count >= 16 {
            self.count -= 16;
            let word = (self.held >> self.count) as u16;
            self.output.extend_from_slice(&word.to_le_bytes());
        }
    }

    fn finish(mut self) {
        if self.count > 0 {
            self.put(0, 16 - self.count);
        }
    }
}

/// Make the targets of x86 CALL instructions absolute, so calls of one
/// function have equal bytes. [`undo_e8`] is the way back.
fn apply_e8(data: &mut [u8]) {
    if data.len() <= 10 {
        return;
    }
    let tail = data.len() - 10;
    let mut i = 0;
    while i < tail {
        if data[i] != 0xE8 {
            i += 1;
            continue;
        }
        let at = i as i32;
        let relative = i32::from_le_bytes(data[i + 1..i + 5].try_into().unwrap());
        if (-at..E8_FILE_SIZE).contains(&relative) {
            let target = if relative < E8_FILE_SIZE - at {
                relative + at
            } else {
                relative - E8_FILE_SIZE
            };
            data[i + 1..i + 5].copy_from_slice(&target.to_le_bytes());
        }
        i += 5;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slots_give_their_extra_bits_and_offsets() {
        let (extra, base) = slot_tables();
        assert_eq!(&extra[..10], &[0, 0, 0, 0, 1, 1, 2, 2, 3, 3]);
        assert_eq!(&base[..10], &[0, 1, 2, 3, 4, 6, 8, 12, 16, 24]);
        assert_eq!((extra[29], base[29]), (13, 24576));
        assert_eq!((extra[36], base[36]), (17, 262144));
        assert_eq!((extra[37], base[37]), (17, 393216));
    }

    #[test]
    fn a_chunk_size_gives_its_window() {
        assert_eq!(window_order(32768), Some(15));
        assert_eq!(window_order(4096), Some(15));
        assert_eq!(window_order(65536), Some(16));
        assert_eq!(window_order(2 * 1024 * 1024), Some(21));
        assert_eq!(window_order(4 * 1024 * 1024), None);
    }

    #[test]
    fn an_uncompressed_block_copies_its_bytes() {
        // Type 3, the default size bit 0, a size of 5 in 16 bits, then the
        // word boundary, three recent offsets, the bytes and one pad byte.
        let mut input = Vec::new();
        let header: u32 = (3 << 29) | (5 << 12);
        input.extend_from_slice(&((header >> 16) as u16).to_le_bytes());
        input.extend_from_slice(&((header & 0xFFFF) as u16).to_le_bytes());
        for r in [1u32, 2, 3] {
            input.extend_from_slice(&r.to_le_bytes());
        }
        input.extend_from_slice(b"hello\0");
        let mut out = [0u8; 5];
        decompress(&input, &mut out, 15).unwrap();
        assert_eq!(&out, b"hello");
    }

    #[test]
    fn a_block_of_an_unknown_type_is_refused() {
        let mut out = [0u8; 4];
        // Type 0, and the bit of the default size.
        let e = decompress(&[0x00, 0x10, 0, 0], &mut out, 15).unwrap_err();
        assert!(e.contains("type 0"), "{e}");
    }

    #[test]
    fn the_translation_of_call_targets_is_undone() {
        let mut data = vec![0u8; 32];
        data[0] = 0xE8;
        data[1..5].copy_from_slice(&105i32.to_le_bytes());
        data[10] = 0xE8;
        data[11..15].copy_from_slice(&(-3i32).to_le_bytes());
        data[20] = 0xE8;
        data[21..25].copy_from_slice(&(E8_FILE_SIZE).to_le_bytes());
        // An E8 in the last 10 bytes stays as it is.
        data[25] = 0xE8;
        data[26..30].copy_from_slice(&7i32.to_le_bytes());
        let mut want = data.clone();
        want[1..5].copy_from_slice(&105i32.to_le_bytes());
        want[11..15].copy_from_slice(&(E8_FILE_SIZE - 3).to_le_bytes());
        undo_e8(&mut data);
        assert_eq!(data, want);

        let mut short = [0xE8, 1, 0, 0, 0, 0, 0, 0, 0, 0];
        undo_e8(&mut short);
        assert_eq!(short[1], 1);
    }
}
