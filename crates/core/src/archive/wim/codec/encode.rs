//! What the two encoders share: a search for repeated bytes and the codes
//! that shorten the result.
//!
//! The encoders are ArcForge's own and follow the published descriptions of
//! the formats that their decoders name. Each call compresses one chunk and
//! keeps nothing from the one before it but the memory of its tables.

use super::{lzx, xpress};
use crate::archive::wim::codec::Codec;

/// The positions of three equal bytes that the search keeps at hand.
const HASH_BITS: u32 = 15;
/// The positions compared for one match, the newest first.
const SEARCH_DEPTH: usize = 32;
/// A match this long ends the search, and no better one is looked for at the
/// next byte.
const LONG_ENOUGH: usize = 64;
const NO_POSITION: u32 = u32::MAX;

/// A literal byte, or a match when `length` is not 0.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Item {
    pub length: u32,
    /// The distance of a match, or the literal.
    pub value: u32,
}

/// Compresses chunks, keeping its tables between them.
#[derive(Default)]
pub(in crate::archive::wim) struct ChunkEncoder {
    pub(super) search: Search,
    pub(super) items: Vec<Item>,
    pub(super) translated: Vec<u8>,
}

impl ChunkEncoder {
    /// Compress `input`, at most one chunk of `chunk` bytes, into `output`.
    /// `false` when that does not make it smaller: the chunk is then stored
    /// as it is.
    pub(in crate::archive::wim) fn encode(
        &mut self,
        codec: Codec,
        chunk: u32,
        input: &[u8],
        output: &mut Vec<u8>,
    ) -> bool {
        output.clear();
        match codec {
            Codec::Xpress => xpress::compress(self, input, output),
            Codec::Lzx => match lzx::window_order(chunk) {
                Some(order) => lzx::compress(self, input, order, output),
                None => return false,
            },
            // ArcForge writes no LZMS.
            Codec::Stored | Codec::Lzms => return false,
        }
        output.len() < input.len()
    }
}

/// Finds earlier bytes equal to the ones at a position.
#[derive(Default)]
pub(super) struct Search {
    heads: Vec<u32>,
    /// For each position, the one before it with the same hash.
    earlier: Vec<u32>,
    /// The first position that is not in the tables yet.
    next: usize,
}

impl Search {
    pub(super) fn start(&mut self, length: usize) {
        self.heads.clear();
        self.heads.resize(1 << HASH_BITS, NO_POSITION);
        self.earlier.clear();
        self.earlier.resize(length, NO_POSITION);
        self.next = 0;
    }

    fn hash(data: &[u8], at: usize) -> usize {
        let three = u32::from_le_bytes([data[at], data[at + 1], data[at + 2], 0]);
        (three.wrapping_mul(0x9E37_79B1) >> (32 - HASH_BITS)) as usize
    }

    /// Add every position before `end` to the tables.
    fn add_until(&mut self, data: &[u8], end: usize) {
        while self.next < end && self.next + 3 <= data.len() {
            let slot = Self::hash(data, self.next);
            self.earlier[self.next] = self.heads[slot];
            self.heads[slot] = self.next as u32;
            self.next += 1;
        }
    }

    /// The longest match of the bytes at `at`, as its length and distance, or
    /// a length of 0. The nearest of equal ones is taken.
    pub(super) fn find(
        &mut self,
        data: &[u8],
        at: usize,
        longest: usize,
        farthest: usize,
    ) -> (usize, usize) {
        self.add_until(data, at);
        let longest = longest.min(data.len() - at);
        if longest < 3 {
            return (0, 0);
        }
        let mut best = (0, 0);
        let mut candidate = self.heads[Self::hash(data, at)];
        for _ in 0..SEARCH_DEPTH {
            let from = candidate as usize;
            if candidate == NO_POSITION || at - from > farthest {
                break;
            }
            let length = equal(data, from, at, longest);
            if length >= 3 && length > best.0 {
                best = (length, at - from);
                if length >= longest.min(LONG_ENOUGH) {
                    break;
                }
            }
            candidate = self.earlier[from];
        }
        best
    }
}

/// How many bytes at `from` and `at` are equal, up to `most`.
pub(super) fn equal(data: &[u8], from: usize, at: usize, most: usize) -> usize {
    data[from..from + most]
        .iter()
        .zip(&data[at..at + most])
        .take_while(|(left, right)| left == right)
        .count()
}

pub(super) fn is_long_enough(length: usize) -> bool {
    length >= LONG_ENOUGH
}

/// The lengths of a prefix code for symbols with these counts, none longer
/// than `limit`. A code for one symbol gets a second one, because a decoder
/// can refuse a code that leaves bits without a meaning.
pub(super) fn code_lengths(counts: &[u32], limit: usize, lengths: &mut [u8]) {
    lengths.fill(0);
    let mut symbols: Vec<usize> = (0..counts.len()).filter(|&i| counts[i] > 0).collect();
    match symbols[..] {
        [] => return,
        [only] => {
            lengths[only] = 1;
            lengths[usize::from(only == 0)] = 1;
            return;
        }
        _ => {}
    }
    symbols.sort_by_key(|&symbol| (counts[symbol], symbol));
    let weights: Vec<u64> = symbols.iter().map(|&i| u64::from(counts[i])).collect();
    let mut depths = huffman_depths(&weights);
    if depths.iter().any(|&depth| depth > limit) {
        depths = limited_depths(&weights, limit);
    }
    for (symbol, depth) in symbols.into_iter().zip(depths) {
        lengths[symbol] = depth as u8;
    }
}

/// Huffman's code for at least two `weights` in rising order.
fn huffman_depths(weights: &[u64]) -> Vec<usize> {
    let count = weights.len();
    let total = 2 * count - 1;
    let mut weight = weights.to_vec();
    let mut parent = vec![0; total];
    let (mut leaf, mut node) = (0, count);
    for new in count..total {
        let mut sum = 0;
        for _ in 0..2 {
            let smallest = if leaf < count && (node >= new || weight[leaf] <= weight[node]) {
                leaf += 1;
                leaf - 1
            } else {
                node += 1;
                node - 1
            };
            sum += weight[smallest];
            parent[smallest] = new;
        }
        weight.push(sum);
    }
    let mut depths = vec![0; total];
    for node in (0..total - 1).rev() {
        depths[node] = depths[parent[node]] + 1;
    }
    depths.truncate(count);
    depths
}

/// The best code for `weights` in rising order with no length over `limit`,
/// by the package-merge method.
fn limited_depths(weights: &[u64], limit: usize) -> Vec<usize> {
    #[derive(Clone, Copy)]
    enum Source {
        Leaf(usize),
        /// Two neighbors of the row before.
        Pair,
    }
    let leaves = || {
        weights
            .iter()
            .enumerate()
            .map(|(leaf, &weight)| (weight, Source::Leaf(leaf)))
    };
    let mut rows: Vec<Vec<(u64, Source)>> = vec![leaves().collect()];
    for _ in 1..limit {
        let last = &rows[rows.len() - 1];
        let mut row: Vec<(u64, Source)> = last
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[left, right]| (left.0 + right.0, Source::Pair))
            .chain(leaves())
            .collect();
        row.sort_by_key(|&(weight, _)| weight);
        rows.push(row);
    }
    let mut depths = vec![0; weights.len()];
    let mut taken = 2 * weights.len() - 2;
    for row in rows.iter().rev() {
        let mut pairs = 0;
        for &(_, source) in &row[..taken] {
            match source {
                Source::Leaf(leaf) => depths[leaf] += 1,
                Source::Pair => pairs += 1,
            }
        }
        // The pairs of a row are in the order of the row before it, so the
        // first ones taken here are its first ones.
        taken = 2 * pairs;
    }
    depths
}

/// The canonical code of each symbol, which a decoder builds from the
/// lengths alone.
pub(super) fn codes(lengths: &[u8]) -> Vec<u32> {
    let mut of_length = [0_u32; 17];
    for &length in lengths {
        of_length[usize::from(length)] += 1;
    }
    of_length[0] = 0;
    let mut next = [0_u32; 17];
    for length in 1..17 {
        next[length] = (next[length - 1] + of_length[length - 1]) << 1;
    }
    lengths
        .iter()
        .map(|&length| {
            let code = next[usize::from(length)];
            next[usize::from(length)] += u32::from(length > 0);
            code
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::ChunkDecoder;
    use super::*;

    /// How much of the code space the lengths use, in units of 2^-16.
    fn space(lengths: &[u8]) -> u32 {
        lengths
            .iter()
            .filter(|&&length| length > 0)
            .map(|&length| 1 << (16 - length))
            .sum()
    }

    #[test]
    fn codes_are_complete_and_keep_their_limit() {
        let mut lengths = [0; 40];
        // Fibonacci counts make the deepest tree there is.
        let mut counts = [0_u32; 40];
        (counts[0], counts[1]) = (1, 1);
        for i in 2..40 {
            counts[i] = counts[i - 1] + counts[i - 2];
        }
        for limit in [6, 15, 16] {
            code_lengths(&counts, limit, &mut lengths);
            assert!(lengths.iter().all(|&l| (1..=limit as u8).contains(&l)));
            assert_eq!(space(&lengths), 1 << 16, "{limit}");
        }
        code_lengths(&[0, 0, 7, 0], 15, &mut lengths[..4]);
        assert_eq!(lengths[..4], [1, 0, 1, 0]);
        code_lengths(&[9, 0], 15, &mut lengths[..2]);
        assert_eq!(lengths[..2], [1, 1]);
        code_lengths(&[0; 4], 15, &mut lengths[..4]);
        assert_eq!(lengths[..4], [0; 4]);
        code_lengths(&[5, 1, 1, 2], 15, &mut lengths[..4]);
        assert_eq!(lengths[..4], [1, 3, 3, 2]);
        assert_eq!(codes(&lengths[..4]), [0, 6, 7, 2]);
    }

    #[test]
    fn a_limit_gives_the_cheapest_code() {
        // With 8 symbols and a limit of 3 only the flat code is left.
        assert_eq!(limited_depths(&[1, 1, 2, 3, 5, 8, 13, 21], 3), [3; 8]);
        // A limit that does not bind gives Huffman's cost.
        let weights = [1, 1, 2, 3, 5, 8, 13, 21];
        let cost = |depths: Vec<usize>| -> u64 {
            depths
                .iter()
                .zip(weights)
                .map(|(&depth, weight)| depth as u64 * weight)
                .sum()
        };
        assert_eq!(
            cost(limited_depths(&weights, 15)),
            cost(huffman_depths(&weights))
        );
    }

    fn samples() -> Vec<(&'static str, Vec<u8>)> {
        let mut state = 99_u32;
        let mut random = move || {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (state >> 16) as u8
        };
        let words = [
            "paper ", "and ", "ink ", "for ", "the ", "long ", "trip ", "north\n",
        ];
        let mut text = Vec::new();
        while text.len() < 300_000 {
            text.extend_from_slice(words[usize::from(random()) % 8].as_bytes());
        }
        let mut calls = Vec::new();
        for i in 0_u32..9000 {
            calls.push(0xE8);
            calls.extend_from_slice(&(i.wrapping_mul(37) % 100_000).to_le_bytes());
            calls.extend_from_slice(&[0x90, i as u8]);
            // Targets at the edges of what is translated.
            if i % 100 == 0 {
                calls.push(0xE8);
                let at = calls.len() as i32 % 32768;
                let edge = [-at, -at - 1, 11_999_999, 12_000_000, i32::MIN, -1];
                calls.extend_from_slice(&edge[i as usize / 100 % 6].to_le_bytes());
            }
        }
        let noise: Vec<u8> = (0..70_000).map(|_| random()).collect();
        // Long runs, far matches, and noise between them.
        let mut mixed = vec![7; 3000];
        mixed.extend_from_slice(&noise[..20_000]);
        mixed.extend_from_slice(&text[..50_000]);
        mixed.extend_from_slice(&noise[..20_000]);
        mixed.extend(std::iter::repeat_n(0, 66_000));
        mixed.extend_from_slice(&[0xE8; 64]);
        vec![
            ("text", text),
            ("calls", calls),
            ("noise", noise),
            ("mixed", mixed),
            ("zeros", vec![0; 200_000]),
        ]
    }

    #[test]
    fn the_decoders_read_what_the_encoders_write() {
        let mut encoder = ChunkEncoder::default();
        let mut decoder = ChunkDecoder::default();
        let mut output = Vec::new();
        for (codec, chunk) in [
            (Codec::Xpress, 1 << 12),
            (Codec::Xpress, 1 << 15),
            (Codec::Xpress, 1 << 16),
            (Codec::Lzx, 1 << 15),
            (Codec::Lzx, 1 << 16),
            (Codec::Lzx, 1 << 17),
            (Codec::Lzx, 1 << 21),
        ] {
            for (name, data) in samples() {
                let mut stored = 0;
                for piece in data.chunks(chunk as usize) {
                    if encoder.encode(codec, chunk, piece, &mut output) {
                        let mut back = vec![0; piece.len()];
                        decoder
                            .decode(codec, chunk, &output, &mut back, &mut || true)
                            .unwrap_or_else(|error| panic!("{codec:?} {chunk} {name}: {error}"));
                        assert!(back == piece, "{codec:?} {chunk} {name}");
                        stored += output.len();
                    } else {
                        stored += piece.len();
                    }
                }
                match name {
                    "noise" => assert_eq!(stored, data.len()),
                    "zeros" => assert!(stored < data.len() / 10, "{codec:?} {chunk} {stored}"),
                    _ => assert!(
                        stored < data.len() * 3 / 4,
                        "{codec:?} {chunk} {name} {stored}"
                    ),
                }
            }
        }
    }

    #[test]
    fn short_chunks_come_back() {
        let mut encoder = ChunkEncoder::default();
        let mut decoder = ChunkDecoder::default();
        let mut output = Vec::new();
        for length in 1..600 {
            let data: Vec<u8> = (0..length).map(|i| [1, 2, 3, 0xE8][i / 3 % 4]).collect();
            for codec in [Codec::Xpress, Codec::Lzx] {
                // What does not get smaller is checked too.
                encoder.encode(codec, 1 << 15, &data, &mut output);
                let mut back = vec![0; length];
                decoder
                    .decode(codec, 1 << 15, &output, &mut back, &mut || true)
                    .unwrap_or_else(|error| panic!("{codec:?} {length}: {error}"));
                assert_eq!(back, data, "{codec:?} {length}");
            }
        }
    }
}
