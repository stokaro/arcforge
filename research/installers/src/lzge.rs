//! LZGE, the LZ77 and Huffman codec of CreateInstall and the Gentee launcher.
//!
//! Ported from gentee/c-gentee commit f231d698ef7ed54406888619427db7432dccec0e,
//! src/projects/gea/LZGE and src/projects/gea/Huffman.
//! Copyright (c) 2006-2014 The Gentee Group, MIT License.
//! Changed: Rust, checked reads and distances, no shared tables.

use crate::{Result, damaged};

const LITERALS: usize = 256;
const LENGTHS: usize = 18;
const BLOCK: usize = 10_000;
const PRE_CODES: usize = 20;
const MAX_CODE: u32 = 15;

const LENGTH_BITS: [u32; LENGTHS] = [0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6];
const OFFSET_BITS: [u32; 50] = [
    0, 0, 0, 1, 1, 2, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13, 14, 14, 15, 15, 16, 16, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17, 17,
];

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u32,
}

impl Bits<'_> {
    fn one(&mut self) -> Result<u32> {
        let Some(byte) = self.data.get(self.pos) else {
            return damaged("LZGE data ends early");
        };
        let value = u32::from(*byte) >> self.bit & 1;
        if self.bit == 0 {
            self.bit = 7;
            self.pos += 1;
        } else {
            self.bit -= 1;
        }
        Ok(value)
    }

    /// The first bit read is the lowest.
    fn number(&mut self, bits: u32) -> Result<u32> {
        let mut value = 0;
        for shift in 0..bits {
            value |= self.one()? << shift;
        }
        Ok(value)
    }
}

/// A code tree: a node is a leaf, or a pair of children.
struct Tree {
    children: Vec<[usize; 2]>,
    leaves: usize,
    root: usize,
    previous: Vec<u32>,
}

const NONE: usize = usize::MAX;

impl Tree {
    fn new(leaves: usize) -> Tree {
        Tree {
            children: Vec::new(),
            leaves,
            root: NONE,
            previous: vec![0; leaves],
        }
    }

    fn symbol(&self, bits: &mut Bits) -> Result<usize> {
        let mut node = self.root;
        loop {
            let side = bits.one()? as usize;
            node = self.children[node - self.leaves][side];
            if node == NONE {
                return damaged("an unused LZGE code");
            }
            if node < self.leaves {
                return Ok(node);
            }
        }
    }

    /// Read the code lengths of the next block. They are stored as differences
    /// from the block before, themselves coded with a small fixed tree.
    fn read(&mut self, bits: &mut Bits) -> Result<()> {
        let width = bits.number(if self.leaves < 32 { 2 } else { 3 })? + 1;
        let shortest = bits.number(width)?;
        bits.number(width)?;
        let mut lengths = Vec::with_capacity(self.leaves);
        if self.leaves == PRE_CODES {
            for _ in 0..self.leaves {
                lengths.push(bits.number(width)?);
            }
        } else {
            let mut pre = Tree::new(PRE_CODES);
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
                lengths.extend(std::iter::repeat_n(0, zeros as usize));
            }
            if lengths.len() > self.leaves {
                return damaged("too many LZGE code lengths");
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

    /// Pair nodes of equal depth, from the leaves up, in their stored order.
    fn build(&mut self, mut depth: Vec<u32>) -> Result<()> {
        self.children.clear();
        let deepest = depth.iter().copied().max().unwrap_or(0);
        if deepest == 0 || deepest > 1024 {
            return damaged("LZGE code lengths");
        }
        let mut waiting = vec![NONE; deepest as usize + 1];
        let mut remaining = depth.iter().filter(|&&d| d > 0).count();
        if remaining == 1 {
            let only = depth.iter().position(|&d| d > 0).unwrap_or(0);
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
                    match std::mem::replace(&mut waiting[level], node) {
                        NONE => {}
                        left => {
                            waiting[level] = NONE;
                            progress = true;
                            remaining -= 1;
                            self.children.push([left, node]);
                            depth.push(level as u32 - 1);
                            if level == 1 {
                                self.root = depth.len() - 1;
                                return match remaining {
                                    1 => Ok(()),
                                    _ => damaged("an incomplete LZGE code"),
                                };
                            }
                        }
                    }
                }
                node += 1;
            }
            if !progress {
                return damaged("an incomplete LZGE code");
            }
        }
    }
}

/// Decode until `out` holds `size` bytes. What `out` holds already is the
/// dictionary of a solid block.
pub fn decode(packed: &[u8], out: &mut Vec<u8>, size: usize) -> Result<()> {
    let bit_length = |n: usize| usize::BITS - n.leading_zeros();
    let farthest = (1usize << bit_length(size).clamp(1, 21)) - 1;
    let wide = bit_length(farthest);
    let mut offsets = vec![0usize; 3];
    let mut next = 2;
    loop {
        offsets.push(next);
        next += 1 << OFFSET_BITS[offsets.len() - 1];
        if next > farthest || offsets.len() == OFFSET_BITS.len() {
            break;
        }
    }
    let mut lengths = [0usize; LENGTHS + 1];
    let mut base = 2;
    for (slot, bits) in lengths.iter_mut().zip(LENGTH_BITS.iter().chain([&0])) {
        *slot = base;
        base += 1 << bits;
    }
    let escape = LENGTHS * offsets.len();

    let mut recent = [3usize, 4, 5];
    let mut tree = Tree::new(LITERALS + escape + 1);
    let mut bits = Bits {
        data: packed,
        pos: 0,
        bit: 7,
    };
    while out.len() < size {
        tree.read(&mut bits)?;
        for _ in 0..BLOCK {
            if out.len() >= size {
                break;
            }
            let symbol = tree.symbol(&mut bits)?;
            if symbol < LITERALS {
                out.push(symbol as u8);
                continue;
            }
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
                // Move to the front; a new offset pushes the oldest out.
                recent[..=far.min(2)].rotate_right(1);
                recent[0] = offset;
            }
            if offset == 0 || offset > out.len() || length > size - out.len() {
                return damaged("an LZGE match outside the data");
            }
            let from = out.len() - offset;
            for at in from..from + length {
                out.push(out[at]);
            }
        }
    }
    Ok(())
}
