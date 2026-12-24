//! LZGE, the LZ77 and Huffman codec of CreateInstall and the Gentee
//! launcher.
//!
//! Ported from gentee/c-gentee, commit
//! f231d698ef7ed54406888619427db7432dccec0e, `src/projects/gea/LZGE` and
//! `src/projects/gea/Huffman`. Copyright (c) 2006-2014 The Gentee Group, MIT
//! License. Changed: Rust, input that is read forward, output that is given
//! on as it is decoded, checked codes and distances, no shared tables. See
//! `docs/reference/gentee.md`.

use std::io::Read;

use super::{CREATEINSTALL_NAME, invalid};
use crate::archive::ArchiveError;
use crate::archive::members::CHUNK;

const LITERALS: usize = 256;
const LENGTHS: usize = 18;
/// The symbols that one table is for.
const BLOCK: usize = 10_000;
const PRE_CODES: usize = 20;
const MAX_CODE: u32 = 15;
/// Longer than any code of a table with fewer than 2,000 symbols in it.
const MAX_DEPTH: u32 = 1024;
const INPUT: usize = 16 * 1024;

const LENGTH_BITS: [u32; LENGTHS] = [0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6];
const OFFSET_BITS: [u32; 50] = [
    0, 0, 0, 1, 1, 2, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13, 14, 14, 15, 15, 16, 16, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17,
];

fn damaged() -> ArchiveError {
    invalid(CREATEINSTALL_NAME, "the LZGE data is damaged")
}

/// Bits from the highest of each byte down.
struct Bits<'a> {
    input: &'a mut dyn Read,
    held: Vec<u8>,
    at: usize,
    byte: u32,
    left: u32,
}

impl Bits<'_> {
    fn one(&mut self) -> Result<u32, ArchiveError> {
        if self.left == 0 {
            if self.at == self.held.len() {
                self.held.resize(INPUT, 0);
                let count = self.input.read(&mut self.held)?;
                self.held.truncate(count);
                self.at = 0;
                if count == 0 {
                    return Err(invalid(CREATEINSTALL_NAME, "the LZGE data ends early"));
                }
            }
            self.byte = u32::from(self.held[self.at]);
            self.at += 1;
            self.left = 8;
        }
        self.left -= 1;
        Ok(self.byte >> self.left & 1)
    }

    /// The first bit that is read is the lowest.
    fn number(&mut self, bits: u32) -> Result<u32, ArchiveError> {
        let mut value = 0;
        for shift in 0..bits {
            value |= self.one()? << shift;
        }
        Ok(value)
    }
}

/// A tree of codes: a node is a leaf, or two nodes.
struct Tree {
    children: Vec<[usize; 2]>,
    leaves: usize,
    root: usize,
    previous: Vec<u32>,
}

const NONE: usize = usize::MAX;

impl Tree {
    fn new(leaves: usize) -> Self {
        Self {
            children: Vec::new(),
            leaves,
            root: NONE,
            previous: vec![0; leaves],
        }
    }

    fn symbol(&self, bits: &mut Bits<'_>) -> Result<usize, ArchiveError> {
        let mut node = self.root;
        loop {
            let side = bits.one()? as usize;
            node = self.children[node - self.leaves][side];
            if node == NONE {
                return Err(damaged());
            }
            if node < self.leaves {
                return Ok(node);
            }
        }
    }

    /// Read the code lengths of the next table. They are stored as the
    /// differences from the table before, in codes of their own.
    fn read(&mut self, bits: &mut Bits<'_>) -> Result<(), ArchiveError> {
        let width = bits.number(if self.leaves < 32 { 2 } else { 3 })? + 1;
        let shortest = bits.number(width)?;
        bits.number(width)?;
        let mut lengths = Vec::with_capacity(self.leaves + 128);
        if self.leaves == PRE_CODES {
            for _ in 0..self.leaves {
                lengths.push(bits.number(width)?);
            }
        } else {
            let mut pre = Self::new(PRE_CODES);
            pre.read(bits)?;
            while lengths.len() < self.leaves {
                let zeros = match pre.symbol(bits)? as u32 {
                    16 => bits.number(2)? + 4,
                    17 => bits.number(4)? + 8,
                    18 => bits.number(6)? + 24,
                    19 => {
                        lengths.push(bits.number(width)?);
                        continue;
                    }
                    length => {
                        lengths.push(length);
                        continue;
                    }
                };
                lengths.resize(lengths.len() + zeros as usize, 0);
            }
            if lengths.len() > self.leaves {
                return Err(damaged());
            }
        }
        for (length, previous) in lengths.iter_mut().zip(&mut self.previous) {
            if *length <= MAX_CODE {
                *length = (*length + *previous) % (MAX_CODE + 1);
                *previous = *length;
            } else {
                *previous = 0;
            }
            if *length != 0 {
                *length = length.wrapping_add(shortest.wrapping_sub(1));
            }
        }
        self.build(lengths)
    }

    /// Pair the nodes of equal depth, from the leaves up, in their order.
    fn build(&mut self, mut depth: Vec<u32>) -> Result<(), ArchiveError> {
        self.children.clear();
        let deepest = depth.iter().copied().max().unwrap_or(0);
        if deepest == 0 || deepest > MAX_DEPTH {
            return Err(damaged());
        }
        let mut waiting = vec![NONE; deepest as usize + 1];
        let mut remaining = depth.iter().filter(|&&depth| depth > 0).count();
        if remaining == 1 {
            let only = depth.iter().position(|&depth| depth > 0).unwrap_or(0);
            self.children.push([only, NONE]);
            self.root = self.leaves;
            return Ok(());
        }
        loop {
            let mut progress = false;
            let mut node = 0;
            while node < depth.len() {
                let level = std::mem::take(&mut depth[node]) as usize;
                if level > 0 {
                    let left = std::mem::replace(&mut waiting[level], node);
                    if left != NONE {
                        waiting[level] = NONE;
                        progress = true;
                        remaining -= 1;
                        self.children.push([left, node]);
                        depth.push(level as u32 - 1);
                        if level == 1 {
                            self.root = depth.len() - 1;
                            return if remaining == 1 {
                                Ok(())
                            } else {
                                Err(damaged())
                            };
                        }
                    }
                }
                node += 1;
            }
            if !progress {
                return Err(damaged());
            }
        }
    }
}

/// Decode until `window` has `size` bytes, and give the new ones to `take`
/// in parts of [`CHUNK`]. What `window` has before is what the data can
/// refer to.
pub(super) fn decode(
    input: &mut dyn Read,
    window: &mut Vec<u8>,
    size: usize,
    take: &mut dyn FnMut(&[u8]) -> Result<(), ArchiveError>,
) -> Result<(), ArchiveError> {
    let bit_length = |value: usize| usize::BITS - value.leading_zeros();
    let farthest = (1_usize << bit_length(size).clamp(1, 21)) - 1;
    let wide = bit_length(farthest);
    let mut offsets = vec![0_usize; 3];
    let mut next = 2;
    loop {
        offsets.push(next);
        next += 1 << OFFSET_BITS[offsets.len() - 1];
        if next > farthest || offsets.len() == OFFSET_BITS.len() {
            break;
        }
    }
    let mut lengths = [0_usize; LENGTHS + 1];
    let mut base = 2;
    for (slot, bits) in lengths.iter_mut().zip(LENGTH_BITS.iter().chain([&0])) {
        *slot = base;
        base += 1 << bits;
    }
    let escape = LENGTHS * offsets.len();

    let mut recent = [3_usize, 4, 5];
    let mut tree = Tree::new(LITERALS + escape + 1);
    let mut bits = Bits {
        input,
        held: Vec::new(),
        at: 0,
        byte: 0,
        left: 0,
    };
    let mut sent = window.len();
    while window.len() < size {
        tree.read(&mut bits)?;
        for _ in 0..BLOCK {
            if window.len() >= size {
                break;
            }
            let symbol = tree.symbol(&mut bits)?;
            if symbol < LITERALS {
                window.push(symbol as u8);
            } else {
                let symbol = symbol - LITERALS;
                let (length, offset);
                if symbol == escape {
                    length = bits.number(wide)? as usize + lengths[LENGTHS];
                    offset = bits.number(wide)? as usize;
                } else {
                    let (slot, far) = (symbol % LENGTHS, symbol / LENGTHS);
                    length = bits.number(LENGTH_BITS[slot])? as usize + lengths[slot];
                    let extra = bits.number(OFFSET_BITS[far])? as usize;
                    offset = match far {
                        0..=2 => recent[far],
                        _ => extra + offsets[far],
                    };
                    // The last offset comes first. A new one takes the place
                    // of the oldest.
                    recent[..=far.min(2)].rotate_right(1);
                    recent[0] = offset;
                }
                if offset == 0 || offset > window.len() || length > size - window.len() {
                    return Err(damaged());
                }
                let from = window.len() - offset;
                if offset >= length {
                    window.extend_from_within(from..from + length);
                } else {
                    for at in from..from + length {
                        window.push(window[at]);
                    }
                }
            }
            while window.len() - sent >= CHUNK {
                take(&window[sent..sent + CHUNK])?;
                sent += CHUNK;
            }
        }
    }
    if sent < window.len() {
        take(&window[sent..])?;
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// What an encoder writes.
    #[derive(Clone, Copy, Debug)]
    pub(in crate::archive::installers) enum Token {
        Byte(u8),
        /// `length` bytes from `offset` bytes back.
        Copy {
            offset: usize,
            length: usize,
        },
    }

    #[derive(Default)]
    struct Writer {
        bytes: Vec<u8>,
        left: u32,
    }

    impl Writer {
        fn one(&mut self, bit: usize) {
            if self.left == 0 {
                self.bytes.push(0);
                self.left = 8;
            }
            self.left -= 1;
            *self.bytes.last_mut().unwrap() |= (bit as u8 & 1) << self.left;
        }

        fn number(&mut self, value: usize, bits: u32) {
            assert!(value >> bits == 0);
            for shift in 0..bits {
                self.one(value >> shift);
            }
        }
    }

    /// Code lengths for `used` that make a whole tree, and their codes.
    fn codes(leaves: usize, used: &[usize]) -> (Vec<u32>, Vec<Vec<usize>>) {
        let bits = usize::BITS - (used.len() - 1).leading_zeros();
        let short = (1 << bits) - used.len();
        let mut lengths = vec![0; leaves];
        for (count, &symbol) in used.iter().enumerate() {
            lengths[symbol] = if count < short { bits - 1 } else { bits };
        }
        let mut tree = Tree::new(leaves);
        tree.build(lengths.clone()).unwrap();
        let mut codes = vec![Vec::new(); leaves];
        let mut open = vec![(tree.root, Vec::new())];
        while let Some((node, code)) = open.pop() {
            if node < leaves {
                codes[node] = code;
                continue;
            }
            for (side, &child) in tree.children[node - leaves].iter().enumerate() {
                let mut code: Vec<usize> = code.clone();
                code.push(side);
                open.push((child, code));
            }
        }
        (lengths, codes)
    }

    fn table(writer: &mut Writer, lengths: &[u32], previous: &mut [u32]) {
        // Lengths of 4 bits, the shortest of which is 1.
        let head = |writer: &mut Writer, field: u32| {
            writer.number(3, field);
            writer.number(1, 4);
            writer.number(0, 4);
        };
        head(writer, 3);
        head(writer, 2);
        let all: Vec<usize> = (0..PRE_CODES).collect();
        let (pre, codes) = codes(PRE_CODES, &all);
        for length in pre {
            writer.number(length as usize, 4);
        }
        for (&length, previous) in lengths.iter().zip(previous) {
            let change = (length + 16 - *previous) % 16;
            *previous = length;
            for &bit in &codes[change as usize] {
                writer.one(bit);
            }
        }
    }

    /// Pack `tokens` for a window that has `size` bytes at the end. Copies
    /// use the symbol for any length and offset.
    pub(in crate::archive::installers) fn encode(tokens: &[Token], size: usize) -> Vec<u8> {
        let bit_length = |value: usize| usize::BITS - value.leading_zeros();
        let farthest = (1_usize << bit_length(size).clamp(1, 21)) - 1;
        let (mut count, mut next) = (3, 2);
        loop {
            count += 1;
            next += 1 << OFFSET_BITS[count - 1];
            if next > farthest || count == OFFSET_BITS.len() {
                break;
            }
        }
        let escape = LITERALS + LENGTHS * count;
        let shortest = 2 + LENGTH_BITS.iter().map(|bits| 1 << bits).sum::<usize>();
        let mut writer = Writer::default();
        let mut previous = vec![0; escape + 1];
        for part in tokens.chunks(BLOCK) {
            let symbol = |token: &Token| match token {
                Token::Byte(byte) => usize::from(*byte),
                Token::Copy { .. } => escape,
            };
            let used: std::collections::BTreeSet<usize> =
                part.iter().map(symbol).chain([0, 1]).collect();
            let used: Vec<usize> = used.into_iter().collect();
            let (lengths, codes) = codes(escape + 1, &used);
            table(&mut writer, &lengths, &mut previous);
            for token in part {
                for &bit in &codes[symbol(token)] {
                    writer.one(bit);
                }
                if let Token::Copy { offset, length } = token {
                    writer.number(length - shortest, bit_length(farthest));
                    writer.number(*offset, bit_length(farthest));
                }
            }
        }
        writer.bytes
    }

    fn unpack(packed: &[u8], window: &mut Vec<u8>, size: usize) -> Result<Vec<u8>, ArchiveError> {
        let mut output = Vec::new();
        decode(&mut &*packed, window, size, &mut |bytes| {
            assert!(bytes.len() <= CHUNK);
            output.extend_from_slice(bytes);
            Ok(())
        })?;
        Ok(output)
    }

    #[test]
    fn tables_change_and_copies_reach_into_the_window() {
        let noise = |n: usize| ((n * n) >> 3) as u8 ^ (n >> 7) as u8;
        let mut tokens: Vec<Token> = (0..25_000).map(|n| Token::Byte(noise(n))).collect();
        tokens.push(Token::Copy {
            offset: 25_003,
            length: 300,
        });
        tokens.push(Token::Copy {
            offset: 1,
            length: 100_000,
        });
        let size = 3 + 25_000 + 300 + 100_000;
        let packed = encode(&tokens, size);
        let mut window = b"abc".to_vec();
        let output = unpack(&packed, &mut window, size).unwrap();
        assert_eq!(output, window[3..]);
        assert_eq!(output.len(), size - 3);
        let whole: Vec<u8> = b"abc"
            .iter()
            .copied()
            .chain((0..25_000).map(noise))
            .collect();
        assert_eq!(window[..25_003], whole);
        assert_eq!(window[25_003..25_303], whole[..300]);
        assert!(window[25_303..].iter().all(|&byte| byte == whole[299]));
    }

    #[test]
    fn copies_from_before_the_window_and_past_the_size_are_refused() {
        for (offset, length) in [(4, 300), (0, 300), (3, 1_000)] {
            let tokens = (*b"abc").map(Token::Byte).into_iter();
            let tokens: Vec<_> = tokens.chain([Token::Copy { offset, length }]).collect();
            let packed = encode(&tokens, 1_000);
            let error = unpack(&packed, &mut Vec::new(), 1_000);
            assert!(
                matches!(error, Err(ArchiveError::InvalidArchive(_))),
                "{error:?}"
            );
        }
        let packed = encode(&[Token::Byte(1); 600], 600);
        let error = unpack(&packed[..packed.len() - 9], &mut Vec::new(), 600);
        assert!(
            matches!(error, Err(ArchiveError::InvalidArchive(_))),
            "{error:?}"
        );
    }

    /// Any bytes are refused or decoded, and never past the size.
    #[test]
    fn other_data_does_not_panic() {
        let mut state = 1_u32;
        for _ in 0..3_000 {
            let packed: Vec<u8> = (0..400)
                .map(|_| {
                    state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                    (state >> 16) as u8
                })
                .collect();
            let mut window = Vec::new();
            let _ = unpack(&packed, &mut window, 5_000);
            assert!(window.len() <= 5_000);
        }
    }
}
