//! Blocks that are built here bit by bit: what ACE writes only now and then,
//! and what no program writes.

use super::*;
use crate::archive::members::CHUNK;

/// The highest bit comes first, in words with their lowest byte first.
#[derive(Default)]
struct Bits(Vec<bool>);

impl Bits {
    fn put(&mut self, value: u32, count: u32) -> &mut Self {
        self.0
            .extend((0..count).rev().map(|bit| value >> bit & 1 == 1));
        self
    }

    fn golomb_rice(&mut self, value: u32, low: u32) -> &mut Self {
        self.put(value & ((1 << low) - 1), low);
        self.0.resize(self.0.len() + (value >> low) as usize, true);
        self.put(0, 1)
    }

    fn bytes(&self) -> Vec<u8> {
        let words = self.0.chunks(32).map(|bits| {
            let value = |value, bit: usize| value << 1 | u32::from(bits.get(bit) == Some(&true));
            (0..32).fold(0_u32, value).to_le_bytes()
        });
        words.flatten().collect()
    }
}

/// A tree for all of the symbols below `count`: the first ones have a code
/// that is one bit shorter.
struct Codes {
    widths: Vec<u8>,
    tree: Tree,
}

impl Codes {
    fn new(count: usize, longest: u32) -> Self {
        let width = usize::BITS - (count - 1).leading_zeros();
        let short = (1 << width) - count;
        let widths: Vec<u8> = (0..count)
            .map(|symbol| width as u8 - u8::from(symbol < short))
            .collect();
        let tree = Tree::of_widths(&widths, longest);
        Self { widths, tree }
    }

    fn write(&self, bits: &mut Bits) {
        let low = self.widths.iter().min().unwrap() - 1;
        bits.put(self.widths.len() as u32 - 1, 9);
        bits.put(low.into(), 4).put(3, 4);
        // Codes of two bits for the differences 0 to 2, and for a run.
        let packed = Tree::of_widths(&[2; 4], 7);
        for _ in 0..4 {
            bits.put(2, 3);
        }
        let mut before = 0;
        for width in self.widths.iter().map(|width| width - low) {
            let difference = (width + 3 - before) % 3;
            let (code, count) = packed.code(difference.into()).unwrap();
            bits.put(code, count);
            before = width;
        }
    }

    fn put(&self, bits: &mut Bits, symbol: u16) {
        let (code, width) = self.tree.code(symbol).unwrap();
        bits.put(code, width);
    }
}

const MODE: u16 = 283;

/// Packs matches. Each block of symbols ends with the code for the next kind
/// of data.
struct Packer {
    bits: Bits,
    main: Codes,
    lengths: Codes,
}

impl Packer {
    fn new() -> Self {
        Self {
            bits: Bits::default(),
            main: Codes::new(284, 11),
            lengths: Codes::new(255, 11),
        }
    }

    fn trees(&mut self, symbols: usize) -> &mut Self {
        self.main.write(&mut self.bits);
        self.lengths.write(&mut self.bits);
        self.bits.put(symbols as u32, 15);
        self
    }

    fn bytes(&mut self, data: &[u8]) -> &mut Self {
        for &byte in data {
            self.main.put(&mut self.bits, byte.into());
        }
        self
    }

    fn mode(&mut self, kind: u32, values: &[(u32, u32)]) -> &mut Self {
        self.main.put(&mut self.bits, MODE);
        self.bits.put(kind, 8);
        for &(value, count) in values {
            self.bits.put(value, count);
        }
        self
    }

    /// `data`, and then another kind of block.
    fn part(&mut self, data: &[u8], kind: u32, values: &[(u32, u32)]) -> &mut Self {
        self.trees(data.len() + 1).bytes(data).mode(kind, values)
    }

    fn last(&mut self, data: &[u8]) -> Vec<u8> {
        self.trees(data.len()).bytes(data).done()
    }

    fn done(&self) -> Vec<u8> {
        self.bits.bytes()
    }
}

/// What a file with `packed` data and `size` bytes unpacks to. Its CRC-32
/// does not match, which only comes out at the end.
fn unpacked(method: u8, packed: &[u8], size: u64) -> (Vec<u8>, String) {
    let member = Member {
        size,
        ..Member::packed(b"FILE", method, packed, b"")
    };
    let (_folder, snapshot) = opened(&archive(&[member]));
    let mut output = Vec::new();
    let limits = StreamLimits::user_started();
    let error = copy(
        &snapshot,
        0,
        &limits,
        &CancellationToken::new(),
        &mut output,
    )
    .err();
    let error = error.unwrap_or_else(|| panic!("{} bytes were read", output.len()));
    (output, error.to_string())
}

fn whole(packed: &[u8], size: usize) -> Vec<u8> {
    let (output, error) = unpacked(2, packed, size as u64);
    assert!(error.contains("CRC-32"), "{error}");
    assert_eq!(output.len(), size);
    output
}

/// ACE 2.0 packs a table whose size is no multiple of the distance this way.
/// Its own test then finds a wrong CRC, and so does acefile, but the files
/// are right.
#[test]
fn planes_of_a_difference_block_can_have_one_byte_more() {
    // Differences of the planes 1 4 7, 2 5, 3 6.
    let planes = [1, 4, 7, 2, 5, 3, 6_u8];
    let mut before = 0;
    let differences = planes.map(|byte| {
        let difference = byte.wrapping_sub(before);
        before = byte;
        difference
    });
    let packed = Packer::new()
        .part(b"", 1, &[(3, 8), (7, 17)])
        .last(&differences);
    assert_eq!(whole(&packed, 7), [1, 2, 3, 4, 5, 6, 7]);
}

/// The block before the last one says 6 bytes, and the file has 3 more. The
/// next block comes first, so that is no damage.
#[test]
fn a_difference_block_can_follow_one_that_is_longer_than_the_rest() {
    let packed = Packer::new()
        .part(b"", 1, &[(1, 8), (6, 17)])
        .part(&[1; 6], 1, &[(1, 8), (3, 17)])
        .last(&[1; 3]);
    assert_eq!(whole(&packed, 9), [1, 2, 3, 4, 5, 6, 7, 8, 9]);
}

#[test]
fn a_call_can_go_on_in_the_next_block_of_a_program() {
    // The place of the call is taken off its target.
    let packed = Packer::new()
        .part(b"ab", 2, &[(1, 8)])
        .part(&[0xe8, 9, 0], 2, &[(1, 8)])
        .last(&[0, 0, b'c']);
    assert_eq!(whole(&packed, 8), *b"ab\xe8\x07\0\0\0c");
    // The width is that of the second block.
    let packed = Packer::new()
        .part(b"abcd", 2, &[(1, 8)])
        .part(&[0xe8, 1, 0], 2, &[(0, 8)])
        .last(&[0, 0, b'e']);
    assert_eq!(whole(&packed, 10), *b"abcd\xe8\xfd\xff\0\0e");
    // Another kind of block, or the end of the file, leaves it as it is.
    let packed = Packer::new()
        .part(b"ab", 2, &[(1, 8)])
        .part(&[0xe8, 9, 0], 0, &[])
        .last(&[0, 0, b'c']);
    assert_eq!(whole(&packed, 8), *b"ab\xe8\x09\0\0\0c");
    let packed = Packer::new().part(b"ab", 2, &[(1, 8)]).last(&[0xe8, 9]);
    assert_eq!(whole(&packed, 4), *b"ab\xe8\x09");
    // A jump has 16 bits in both.
    for wide in [0, 1] {
        let packed = Packer::new()
            .part(b"ab", 2, &[(wide, 8)])
            .last(&[0xe9, 1, 0, 0, 0, 0]);
        assert_eq!(whole(&packed, 8), *b"ab\xe9\xff\xff\0\0\0");
    }
}

/// A picture says how long its rows are.
fn picture(width: u32, colors: u32) -> Packer {
    let mut packer = Packer::new();
    packer.part(b"", 7, &[]);
    packer.bits.golomb_rice(width, 12).golomb_rice(colors, 2);
    packer
}

#[test]
fn a_row_of_a_picture_can_be_longer_than_the_rest_of_the_file() {
    let mut packer = picture(5, 1);
    packer.bits.put(1, 1);
    // Each difference is 0, whose code gets shorter from one to the next.
    for low in [3, 2, 1, 1, 0] {
        packer.bits.golomb_rice(0, low);
    }
    assert_eq!(whole(&packer.done(), 3), [0; 3]);
}

/// Each of these is refused with a reason, and none runs on or takes memory.
#[test]
fn blocks_that_no_program_writes_are_damage() {
    let kind = |kind, values: &[(u32, u32)]| {
        Packer::new()
            .part(b"ab", kind, values)
            .last(&[b'c'; 2 * CHUNK])
    };
    let cases = [
        (kind(9, &[]), "kind 9"),
        (kind(1, &[(0, 8), (5, 17)]), ""),
        (kind(1, &[(3, 8), (0, 17)]), ""),
        (picture(0, 1).done(), ""),
        (picture(1, 2).done(), ""),
        (picture(9, 0).done(), ""),
        (picture(2 << 20, 1).done(), "too large"),
        // The tree is there, and no symbols follow.
        (Packer::new().trees(0).done(), "is empty"),
        (vec![], "cut short"),
        (vec![0; 64], ""),
        (vec![0xff; 64], ""),
        (Packer::new().trees(9).bytes(b"abc").done(), ""),
    ];
    for (number, (packed, reason)) in cases.iter().enumerate() {
        for size in [100, 1 << 40] {
            let (output, error) = unpacked(2, packed, size);
            assert!(error.contains("invalid ACE archive"), "{number}: {error}");
            assert!(error.contains(reason), "{number}: {error}");
            assert!(output.len() < 200_000, "{number}: {}", output.len());
        }
    }
    // Method 1 knows no kinds of blocks.
    let packed = Packer::new().part(b"ab", 0, &[]).last(b"cd");
    let (_, error) = unpacked(1, &packed, 4);
    assert!(error.contains("a block of ACE 2"), "{error}");
}

/// A sound can end with fewer than four bytes. acefile does not come to an
/// end there.
#[test]
fn a_sound_of_an_odd_size_ends() {
    let mut packer = Packer::new();
    packer.part(b"", 3, &[]);
    let tree = Codes::new(289, 10);
    for _ in 0..3 {
        tree.write(&mut packer.bits);
    }
    packer.bits.put(5, 15);
    // The value 0 has symbol 32, so each byte is as expected.
    for _ in 0..5 {
        tree.put(&mut packer.bits, 32);
    }
    assert_eq!(whole(&packer.done(), 5), [0; 5]);
}
