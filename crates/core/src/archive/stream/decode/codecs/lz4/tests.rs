use lz4_flex::block::{compress, compress_with_dict};

use super::super::super::super::super::{CancellationToken, DecoderMemory};
use super::super::super::{DecodeBudget, Decoded, StreamFormat, decode as decode_stream};
use super::*;

/// Writes frames on lz4_flex's block encoder. The reference program wrote
/// the ones in the corpus.
#[derive(Clone, Copy)]
pub(in crate::archive) struct Writer {
    /// The code of the block size, 4 to 7.
    pub block: u8,
    /// The data of each block, at most the block size.
    pub part: usize,
    pub linked: bool,
    pub block_checks: bool,
    pub content_check: bool,
    pub content_size: bool,
    pub dictionary: Option<u32>,
}

impl Default for Writer {
    fn default() -> Self {
        Self {
            block: 4,
            part: 64 * 1024,
            linked: false,
            block_checks: false,
            content_check: true,
            content_size: false,
            dictionary: None,
        }
    }
}

fn check(bytes: &[u8]) -> [u8; 4] {
    XxHash32::oneshot(0, bytes).to_le_bytes()
}

/// A frame header with a right check byte.
fn header_of(flags: u8, sizes: u8, fields: &[u8]) -> Vec<u8> {
    let mut frame = LZ4_MAGIC.to_le_bytes().to_vec();
    frame.extend([flags, sizes]);
    frame.extend(fields);
    frame.push(check(&frame[4..])[1]);
    frame
}

fn add_block(frame: &mut Vec<u8>, bytes: &[u8], stored: bool, checks: bool) {
    let size = bytes.len() as u32 | if stored { STORED } else { 0 };
    frame.extend(size.to_le_bytes());
    frame.extend(bytes);
    if checks {
        frame.extend(check(bytes));
    }
}

impl Writer {
    pub(in crate::archive) fn frame(&self, data: &[u8]) -> Vec<u8> {
        let flag = |set: bool, bit: u8| if set { bit } else { 0 };
        let mut fields = Vec::new();
        if self.content_size {
            fields.extend((data.len() as u64).to_le_bytes());
        }
        if let Some(id) = self.dictionary {
            fields.extend(id.to_le_bytes());
        }
        let flags = 0x40
            | flag(!self.linked, 0x20)
            | flag(self.block_checks, 0x10)
            | flag(self.content_size, 0x08)
            | flag(self.content_check, 0x04)
            | flag(self.dictionary.is_some(), 0x01);
        let mut frame = header_of(flags, self.block << 4, &fields);
        for at in (0..data.len()).step_by(self.part) {
            let part = &data[at..data.len().min(at + self.part)];
            let packed = if self.linked {
                compress_with_dict(part, &data[at.saturating_sub(LZ4_HISTORY)..at])
            } else {
                compress(part)
            };
            let stored = packed.len() >= part.len();
            let bytes = if stored { part } else { &packed };
            add_block(&mut frame, bytes, stored, self.block_checks);
        }
        frame.extend([0; 4]);
        if self.content_check {
            frame.extend(check(data));
        }
        frame
    }
}

pub(in crate::archive) fn legacy(data: &[u8]) -> Vec<u8> {
    let mut frame = LZ4_LEGACY_MAGIC.to_le_bytes().to_vec();
    for part in data.chunks(LZ4_LEGACY_BLOCK) {
        add_block(&mut frame, &compress(part), false, false);
    }
    frame
}

/// Text, then bytes that do not compress, again and again. The same line
/// comes back much later too.
fn data(size: usize) -> Vec<u8> {
    let mut state = 7_u64;
    let mut data = Vec::with_capacity(size + 5000);
    while data.len() < size {
        for _ in 0..60 {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            let line = format!("line {} of the file\n", state >> 54);
            data.extend_from_slice(line.as_bytes());
        }
        for _ in 0..300 {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            data.extend_from_slice(&state.to_be_bytes()[..5]);
        }
    }
    data.truncate(size);
    data
}

fn budget(cancel: &CancellationToken) -> DecodeBudget<'_> {
    DecodeBudget {
        max_output: 1 << 30,
        output_limit: "output",
        max_input: 1 << 30,
        input_limit: "input",
        deadline: None,
        time_limit: "time",
        cancel,
        memory: DecoderMemory::Available,
        recorded_size: None,
    }
}

/// The data that came out, also before a failure.
fn unpack(mut packed: &[u8]) -> (Vec<u8>, Result<Decoded, StreamFailure>) {
    let cancel = CancellationToken::new();
    let mut data = Vec::new();
    let result = decode_stream(
        StreamFormat::Lz4,
        &mut packed,
        &mut data,
        &budget(&cancel),
        &mut |_| {},
    );
    (data, result)
}

fn failure(packed: &[u8]) -> StreamFailure {
    unpack(packed).1.unwrap_err()
}

fn mismatch(check: &'static str) -> StreamFailure {
    StreamFailure::CheckMismatch { check }
}

fn is_damaged(failure: &StreamFailure, words: &str) -> bool {
    matches!(failure, StreamFailure::Damaged { detail } if detail.contains(words))
}

/// Data for three blocks: two that compress, and one between them that does
/// not. The third block repeats the first.
fn small_data() -> Vec<u8> {
    let text = b"one line and one more line\n".repeat(4);
    let noise = &data(1500)[1320..][..text.len()];
    [&text, noise, &text].concat()
}

/// The data in every kind of frame.
fn small_frames(data: &[u8]) -> Vec<(Writer, Vec<u8>)> {
    (0..16)
        .map(|choice| {
            let writer = Writer {
                part: data.len() / 3,
                linked: choice & 1 != 0,
                block_checks: choice & 2 != 0,
                content_check: choice & 4 != 0,
                content_size: choice & 8 != 0,
                ..Writer::default()
            };
            (writer, writer.frame(data))
        })
        .collect()
}

#[test]
fn every_cut_of_a_frame_is_truncated_after_right_data() {
    let data = small_data();
    for (writer, frame) in small_frames(&data) {
        let (whole, result) = unpack(&frame);
        let result = result.unwrap();
        assert!(whole == data && result.checked == writer.content_check);
        assert_eq!(
            (result.members, result.input_bytes),
            (1, frame.len() as u64)
        );
        for keep in 1..frame.len() {
            let (part, result) = unpack(&frame[..keep]);
            assert_eq!(result, Err(StreamFailure::Truncated), "cut to {keep}");
            assert!(data.starts_with(&part), "cut to {keep}");
        }
    }
}

#[test]
fn a_flipped_bit_never_gives_wrong_data_that_is_said_to_be_right() {
    let data = small_data();
    for (writer, frame) in small_frames(&data) {
        let mut same = Vec::new();
        for bit in 0..frame.len() * 8 {
            let mut damaged = frame.clone();
            damaged[bit / 8] ^= 1 << (bit % 8);
            let (found, result) = unpack(&damaged);
            match result {
                Ok(_) if found == data => same.push(bit),
                // Without a checksum of the content, nothing vouches for it.
                Ok(result) => assert!(!writer.content_check && !result.checked, "bit {bit}"),
                Err(_) => {}
            }
        }
        // Four bits of the last token in a block mean nothing. Only the
        // checksum of the block sees a change there.
        let unused = if writer.block_checks { 0 } else { 4 * 2 };
        assert_eq!(same.len(), unused, "{same:?}");
    }
}

#[test]
fn all_block_sizes_decode_linked_and_independent_with_and_without_checks() {
    // More than one of the largest blocks.
    let all = data((4 << 20) + 300_000);
    for (block, size) in [(4, 64 << 10), (5, 256 << 10), (6, 1 << 20), (7, 4 << 20)] {
        let data = &all[..size + 200_000];
        for linked in [false, true] {
            let writer = Writer {
                block,
                part: size,
                linked,
                block_checks: linked,
                content_size: !linked,
                ..Writer::default()
            };
            let frame = writer.frame(data);
            assert!(frame.len() < data.len());
            let (found, result) = unpack(&frame);
            assert!(found == data, "{size} {linked}");
            assert!(result.unwrap().checked);
            // One more byte in a block than its size.
            let writer = Writer {
                part: size + 1,
                ..writer
            };
            let failure = failure(&writer.frame(&vec![b'z'; size + 1]));
            assert!(is_damaged(&failure, "more data than its frame allows"));
        }
    }
}

#[test]
fn linked_blocks_of_any_size_find_the_data_before_them() {
    let all = data(700_000);
    let mut frame = header_of(0x44, 0x40, &[]);
    let (mut at, mut sizes) = (0, [1, 100, 65_536, 3, 5000, 40_000, 65_535].iter().cycle());
    while at < all.len() {
        let end = all.len().min(at + sizes.next().unwrap());
        let before = &all[at.saturating_sub(LZ4_HISTORY)..at];
        add_block(
            &mut frame,
            &compress_with_dict(&all[at..end], before),
            false,
            false,
        );
        // An empty stored block is valid everywhere.
        add_block(&mut frame, &[], true, false);
        at = end;
    }
    frame.extend([0; 4]);
    frame.extend(check(&all));
    let (found, result) = unpack(&frame);
    assert!(found == all && result.unwrap().checked);
    // The same blocks in a frame that says that they are independent.
    let header = header_of(0x64, 0x40, &[]);
    frame[..header.len()].copy_from_slice(&header);
    assert!(is_damaged(&failure(&frame), "before the start"));
}

#[test]
fn each_check_is_named_when_it_fails() {
    let data = data(3000);
    let writer = Writer {
        block_checks: true,
        content_size: true,
        ..Writer::default()
    };
    let frame = writer.frame(&data);
    let changed = |at: usize| {
        let mut frame = frame.clone();
        frame[at] ^= 0x80;
        failure(&frame)
    };
    let end = frame.len();
    assert_eq!(changed(14), mismatch("LZ4 header checksum"));
    assert_eq!(changed(end - 1), mismatch("LZ4 content checksum"));
    assert_eq!(changed(end - 9), mismatch("LZ4 block checksum"));
    assert_eq!(changed(30), mismatch("LZ4 block checksum"));
    // A right header that names another size.
    for size in [data.len() as u64 - 1, data.len() as u64 + 1, 1, u64::MAX] {
        let header = header_of(0x7c, 0x40, &size.to_le_bytes());
        let mut frame = frame.clone();
        frame[..header.len()].copy_from_slice(&header);
        let (found, result) = unpack(&frame);
        assert_eq!(result, Err(mismatch("LZ4 content size")), "{size}");
        assert!(data.starts_with(&found));
    }
    let mut large = header_of(0x60, 0x40, &[]);
    large.extend((64_u32 << 10 | 1).to_le_bytes());
    large.resize(70_000, 0);
    assert!(is_damaged(&failure(&large), "larger than its frame allows"));
}

#[test]
fn a_header_of_another_version_is_unsupported() {
    for (flags, sizes) in [
        (0x24, 0x40),
        (0xa4, 0x40),
        (0x66, 0x40),
        (0x64, 0x41),
        (0x64, 0xc0),
        (0x64, 0x30),
    ] {
        let mut frame = header_of(flags, sizes, &[]);
        frame.extend([0; 4]);
        frame.extend(check(&[]));
        assert!(
            matches!(failure(&frame), StreamFailure::Unsupported { .. }),
            "{flags:x} {sizes:x}"
        );
        // Without a right check byte it is damage.
        frame[6] ^= 1;
        assert_eq!(failure(&frame), mismatch("LZ4 header checksum"));
    }
}

#[test]
fn a_dictionary_is_asked_for_and_never_guessed() {
    let data = data(3000);
    let named = Writer {
        dictionary: Some(77),
        ..Writer::default()
    };
    assert_eq!(
        failure(&named.frame(&data)),
        StreamFailure::NeedsDictionary { id: Some(77) }
    );
    // Zero names none.
    let unnamed = Writer {
        dictionary: Some(0),
        ..named
    };
    assert!(unpack(&unnamed.frame(&data)).0 == data);
    // A frame that does not say that it needs one.
    for (flags, checks) in [(0x74, true), (0x64, false), (0x44, false)] {
        let mut frame = header_of(flags, 0x40, &[]);
        let packed = compress_with_dict(&data[1000..], &data[..1000]);
        add_block(&mut frame, &packed, false, checks);
        frame.extend([0; 4]);
        frame.extend(check(&data[1000..]));
        let (found, result) = unpack(&frame);
        assert!(found.is_empty());
        let failure = result.unwrap_err();
        if checks {
            assert_eq!(failure, StreamFailure::NeedsDictionary { id: None });
        } else {
            assert!(is_damaged(&failure, "made with a dictionary"));
        }
    }
}

#[test]
fn frames_of_every_kind_follow_each_other() {
    let data = data(3000);
    let frame = Writer::default().frame(&data);
    let old = legacy(&data);
    let mut skippable = 0x184d_2a53_u32.to_le_bytes().to_vec();
    skippable.extend(100_000_u32.to_le_bytes());
    skippable.resize(100_008, 0x04);
    let empty = Writer::default().frame(&[]);
    let file = [
        &skippable, &frame, &old, &empty, &skippable, &old, &old, &frame, &skippable,
    ]
    .map(Vec::as_slice)
    .concat();
    let (found, result) = unpack(&file);
    let result = result.unwrap();
    assert!(found == data.repeat(5));
    assert_eq!((result.members, result.skipped), (6, 3));
    assert!(!result.checked, "a legacy frame has no check");
    let checked = [&frame, &skippable, &empty].map(Vec::as_slice).concat();
    assert!(unpack(&checked).1.unwrap().checked);
    // A skippable frame that ends early, and one alone.
    let cut = [&frame, &skippable[..500]].concat();
    assert_eq!(failure(&cut), StreamFailure::Truncated);
    let (found, result) = unpack(&skippable);
    let result = result.unwrap();
    assert!(found.is_empty() && result.members == 0 && !result.checked);
    // The next frame is cut in its magic number.
    let cut = [&frame[..], &frame[..3]].concat();
    assert_eq!(failure(&cut), StreamFailure::Truncated);
    // Padding and other data.
    for (rest, trailing) in [(&[0; 5][..], None), (b"other", Some(frame.len() as u64))] {
        let file = [&frame, rest].concat();
        let cancel = CancellationToken::new();
        let mut found = Vec::new();
        let result = super::super::super::decode_with(
            StreamFormat::Lz4,
            &mut &file[..],
            &mut found,
            &budget(&cancel),
            None,
            None,
            &mut |_| {},
        )
        .unwrap();
        assert!(found == data);
        assert_eq!(result.trailing, trailing);
    }
}

/// `lz4` takes a content size of zero for one that is not known.
#[test]
fn a_content_size_of_zero_says_nothing() {
    let data = data(3000);
    let plain = Writer::default().frame(&data);
    let mut frame = header_of(0x6c, 0x40, &[0; 8]);
    frame.extend(&plain[7..]);
    let (found, result) = unpack(&frame);
    assert!(found == data && result.unwrap().checked);
}

#[test]
fn a_legacy_frame_ends_with_a_short_block_or_the_size_of_the_data() {
    let small = data(3000);
    let old = legacy(&small);
    for keep in 5..old.len() {
        let (found, result) = unpack(&old[..keep]);
        assert_eq!(result, Err(StreamFailure::Truncated), "cut to {keep}");
        assert!(found.is_empty());
    }
    let block = LZ4_LEGACY_BLOCK;
    let zeros = vec![0; 2 * block];
    // Whether four more bytes that are not the size start another block.
    for (size, another) in [
        (100, false),
        (block, true),
        (block + 1, false),
        (2 * block, false),
    ] {
        let data = &zeros[..size];
        let old = legacy(data);
        let kernel = [&old[..], &(size as u32).to_le_bytes()].concat();
        for file in [&old, &kernel] {
            let (found, result) = unpack(file);
            let result = result.unwrap();
            assert!(found == data && !result.checked, "{size}");
            assert_eq!((result.members, result.trailing), (1, None));
            assert_eq!(result.input_bytes, file.len() as u64);
        }
        let other = [&old[..], &(size as u32 + 1).to_le_bytes()].concat();
        let end = old.len() as u64;
        let expected = if another {
            StreamFailure::Truncated
        } else {
            StreamFailure::TrailingData { offset: Some(end) }
        };
        assert_eq!(failure(&other), expected, "{size}");
    }
    // `lz4` reads on behind a short block.
    let mut blocks = legacy(&small);
    add_block(&mut blocks, &compress(&zeros[..500]), false, false);
    add_block(&mut blocks, &compress(&small[..90]), false, false);
    let (found, result) = unpack(&blocks);
    assert!(found == [&small, &zeros[..500], &small[..90]].concat());
    assert_eq!(result.unwrap().members, 1);
    // What does not decode is other data.
    let end = blocks.len() as u64;
    add_block(&mut blocks, &[0xff; 40], false, false);
    let expected = StreamFailure::TrailingData { offset: Some(end) };
    assert_eq!(failure(&blocks), expected);
    // After a whole block, a rest of a size is a cut.
    let whole = legacy(&zeros[..block]);
    for rest in 1..4 {
        let cut = [&whole[..], &[0; 3][..rest]].concat();
        assert_eq!(failure(&cut), StreamFailure::Truncated);
    }
    // One byte more than a block can hold.
    let mut large = LZ4_LEGACY_MAGIC.to_le_bytes().to_vec();
    add_block(&mut large, &compress(&vec![0; block + 1]), false, false);
    assert!(is_damaged(&failure(&large), "more data"));
}

#[test]
fn memory_input_and_cancel_stop_a_frame() {
    let data = data(300_000);
    let writer = Writer {
        block: 7,
        part: 4 << 20,
        ..Writer::default()
    };
    let frame = writer.frame(&data);
    let cancel = CancellationToken::new();
    let run = |budget: DecodeBudget<'_>| {
        let mut found = Vec::new();
        let result = decode_stream(
            StreamFormat::Lz4,
            &mut &frame[..],
            &mut found,
            &budget,
            &mut |_| {},
        );
        (found.len(), result)
    };
    let needed = lz4_memory(4 << 20, 4 << 20);
    let result = run(DecodeBudget {
        memory: DecoderMemory::Allowed(needed - 1),
        ..budget(&cancel)
    });
    assert!(
        matches!(result, (0, Err(StreamFailure::Memory { needed: found, .. })) if found == needed),
        "{result:?}"
    );
    let enough = run(DecodeBudget {
        memory: DecoderMemory::Allowed(needed),
        max_input: frame.len() as u64,
        max_output: data.len() as u64,
        ..budget(&cancel)
    });
    assert!(enough.0 == data.len() && enough.1.unwrap().checked);
    let short = run(DecodeBudget {
        max_input: 1000,
        ..budget(&cancel)
    });
    assert_eq!(short, (0, Err(StreamFailure::limit("input"))));
    let small = run(DecodeBudget {
        max_output: 100_000,
        ..budget(&cancel)
    });
    assert_eq!(small.1, Err(StreamFailure::limit("output")));
    assert!(small.0 <= 100_000);
    cancel.cancel();
    assert_eq!(run(budget(&cancel)), (0, Err(StreamFailure::Cancelled)));
}
