use std::io::Write;

use bzip2::Compression;
use bzip2::write::BzEncoder;

use super::super::super::super::super::{CancellationToken, DecoderMemory};
use super::super::super::{DecodeBudget, Decoded, StreamFormat, decode as decode_stream};
use super::*;

thread_local! {
    /// The decoders that this thread started for single blocks.
    pub(super) static PROBES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn budget(cancel: &CancellationToken) -> DecodeBudget<'_> {
    DecodeBudget {
        max_output: u64::MAX,
        output_limit: "output",
        max_input: u64::MAX,
        input_limit: "input",
        deadline: None,
        time_limit: "time",
        cancel,
        memory: DecoderMemory::Available,
        recorded_size: None,
    }
}

fn unpack(packed: &[u8]) -> (Vec<u8>, Result<Decoded, StreamFailure>) {
    let (mut data, cancel) = (Vec::new(), CancellationToken::new());
    let format = StreamFormat::Bzip2;
    let mut input = packed;
    let budget = budget(&cancel);
    let result = decode_stream(format, &mut input, &mut data, &budget, &mut |_| {});
    (data, result)
}

/// What the ordinary decoder makes of the same data.
fn plain(packed: &[u8]) -> (Vec<u8>, Result<(), StreamFailure>) {
    let mut data = Vec::new();
    let mut decoder = bzip2::read::BzDecoder::new(packed);
    let result = decoder.read_to_end(&mut data);
    let failure = |error: io::Error| match error.kind() {
        io::ErrorKind::UnexpectedEof => StreamFailure::Truncated,
        _ => damaged(),
    };
    (data, result.map(drop).map_err(failure))
}

fn pack(data: &[u8], level: u32) -> Vec<u8> {
    let mut encoder = BzEncoder::new(Vec::new(), Compression::new(level));
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

/// Text that fills many blocks and compresses to about half.
fn text(size: usize) -> Vec<u8> {
    let mut state = 7_u64;
    let mut data = Vec::with_capacity(size + 8);
    while data.len() < size {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        data.extend_from_slice(format!("{:x} ", state >> 44).as_bytes());
    }
    data.truncate(size);
    data
}

#[test]
fn marks_are_found_at_any_bit() {
    for (value, mark) in [(BLOCK, Mark::Block), (END, Mark::End)] {
        for bit in 0..90 {
            let mut data = Bits::default();
            data.append(&[0; 12], 0..bit);
            data.push(value, MARK);
            for tail in [0, 3, 40] {
                let mut data = data.clone();
                data.push(0, tail);
                for from in [0, bit / 2, bit] {
                    assert_eq!(find(&data.bytes, from), Some((bit, mark)), "{bit} {tail}");
                }
                assert_eq!(find(&data.bytes, bit + 1), None);
            }
            data.bytes.pop();
            assert_eq!(find(&data.bytes, 0), None, "{bit}");
        }
    }
}

#[test]
fn bits_keep_their_order_at_any_offset() {
    let source = text(40);
    let bit = |bytes: &[u8], at: usize| bytes[at / 8] >> (7 - at % 8) & 1;
    for before in 0..9 {
        for start in 0..9 {
            for count in [0, 1, 7, 8, 9, 60, 200] {
                let mut target = Bits::default();
                target.push(0, before);
                target.append(&source, start..start + count);
                assert_eq!(target.count, before + count);
                assert_eq!(target.bytes.len(), (before + count).div_ceil(8));
                for at in 0..count {
                    let found = bit(&target.bytes, before + at);
                    assert_eq!(found, bit(&source, start + at), "{before} {start} {count}");
                }
                target.push(1, 1);
                assert_eq!(bit(&target.bytes, before + count), 1);
            }
        }
    }
}

#[test]
fn many_blocks_give_the_same_data_as_one_decoder() {
    let zeros = vec![0; 12_000_000];
    let mixed = [text(300_000), zeros.clone(), text(1_000_000)].concat();
    for (data, level) in [
        (Vec::new(), 9),
        (b"a".to_vec(), 9),
        (text(99_000), 1),
        (text(1_200_000), 1),
        (text(1_200_000), 9),
        // One block holds more than a thread keeps.
        (zeros, 1),
        (mixed, 2),
    ] {
        let packed = pack(&data, level);
        let (found, result) = unpack(&packed);
        let result = result.unwrap();
        assert!(found == data, "{} {level}", data.len());
        assert_eq!(result.input_bytes, packed.len() as u64);
        assert!(result.checked && result.members == 1);
        // Another stream follows at the next whole byte.
        let twice = [&*packed, &*packed].concat();
        let (found, result) = unpack(&twice);
        assert_eq!(result.unwrap().members, 2);
        assert!(found == [&*data, &*data].concat());
        let (found, result) = unpack(&[&*packed, b"tail"].concat());
        let offset = Some(packed.len() as u64);
        assert_eq!(result, Err(StreamFailure::TrailingData { offset }));
        assert!(found == data);
    }
}

#[test]
fn damage_is_reported_as_by_one_decoder() {
    let packed = pack(&text(450_000), 1);
    let marks: Vec<_> = std::iter::successors(find(&packed, 0), |(at, _)| find(&packed, at + 1))
        .map(|(at, _)| at)
        .collect();
    assert!(marks.len() > 4, "{marks:?}");
    let end = packed.len() * 8;
    let spots = marks
        .iter()
        .flat_map(|at| [at + 1, at + 20, at + 50, at + 85, at + 400, at + 90_000]);
    for bit in spots
        .chain([5, 25, end - 60, end - 20])
        .filter(|at| *at < end)
    {
        let mut data = packed.clone();
        data[bit / 8] ^= 0x80 >> (bit % 8);
        let ((found, result), (expected, reason)) = (unpack(&data), plain(&data));
        // The level is the only bit whose loss can go unnoticed.
        assert_eq!(result.map(drop).is_err(), reason.is_err(), "bit {bit}");
        assert!(alike(&found, &expected), "bit {bit}");
        let cut = &packed[..bit / 8];
        if cut.len() >= 4 {
            let ((found, result), (expected, reason)) = (unpack(cut), plain(cut));
            assert_eq!(result.map(drop), reason, "cut at {bit}");
            assert!(alike(&found, &expected), "cut at {bit}");
        }
    }
}

/// The same data up to the damaged block. How much of that one comes out
/// depends on the size of the last read.
fn alike(found: &[u8], expected: &[u8]) -> bool {
    let both = found.len().min(expected.len());
    found[..both] == expected[..both] && found.len().abs_diff(expected.len()) < 2 * CHUNK
}

/// Add selectors that no symbol uses to the first block of a stream. Their
/// bits hold `value` that many times.
fn with_selectors(packed: &[u8], value: u64, times: usize) -> Vec<u8> {
    let get = |at: usize, count: usize| bits(packed, at, count).unwrap() as usize;
    // The level, the mark, the CRC, one flag and the origin.
    let maps = 32 + HEAD + 1 + 24;
    let groups = maps + 16 + get(maps, 16).count_ones() as usize * 16;
    assert_eq!(get(groups, 3), 6, "too small a block");
    let count = get(groups + 3, 15);
    let mut at = groups + 18;
    for _ in 0..count {
        while get(at, 1) == 1 {
            at += 1;
        }
        at += 1;
    }
    let mut out = Bits::default();
    out.append(packed, 0..groups + 3);
    let more = (MARK - value.count_ones() as usize + 1) * times;
    out.push((count + more) as u64, 15);
    out.append(packed, groups + 18..at);
    for _ in 0..times {
        out.push(value << 1, MARK + 1);
    }
    let marks = std::iter::successors(find(packed, at), |(at, _)| find(packed, at + 1));
    let (end, _) = marks.last().unwrap();
    out.append(packed, at..end + HEAD);
    out.bytes
}

#[test]
fn a_mark_inside_the_data_does_not_end_the_block() {
    let data = text(700_000);
    let packed = pack(&data, 2);
    for value in [BLOCK, END] {
        let odd = with_selectors(&packed, value, 1);
        let known = std::iter::successors(find(&odd, 0), |(at, _)| find(&odd, at + 1));
        assert_eq!(known.count(), 6);
        assert!(plain(&odd).0 == data);
        let (found, result) = unpack(&odd);
        result.unwrap();
        assert!(found == data);
        // Also in a block that is damaged behind it.
        let mut broken = odd.clone();
        broken[20_000] ^= 1;
        let ((found, result), (expected, _)) = (unpack(&broken), plain(&broken));
        assert_eq!(result, Err(damaged()));
        assert!(alike(&found, &expected));
    }
}

#[test]
fn many_marks_inside_a_block_cost_no_more_than_one() {
    let data = text(700_000);
    let packed = pack(&data, 2);
    for value in [BLOCK, END] {
        let odd = with_selectors(&packed, value, 500);
        assert!(plain(&odd).0 == data);
        PROBES.set(0);
        let (found, result) = unpack(&odd);
        result.unwrap();
        assert!(found == data);
        // One finds the end, and one decodes the block.
        assert!(PROBES.get() <= 2, "{}", PROBES.get());
    }
}

/// Repeated data makes blocks of a few bytes, so a small file has many.
#[test]
fn damage_in_a_block_does_not_try_the_blocks_behind_it() {
    let zeros = pack(&vec![0; 30_000_000], 1);
    let small = pack(&text(450_000), 1);
    for packed in [zeros, small] {
        let blocks = std::iter::successors(find(&packed, 0), |(at, _)| find(&packed, at + 1));
        let blocks: Vec<_> = blocks.map(|(at, _)| at).collect();
        assert!(blocks.len() > 5, "{blocks:?}");
        for block in &blocks[..3] {
            // Its CRC, and a bit of its data.
            for bit in [block + MARK + 3, block + HEAD + 60] {
                let mut data = packed.clone();
                data[bit / 8] ^= 0x80 >> (bit % 8);
                PROBES.set(0);
                let ((found, result), (expected, _)) = (unpack(&data), plain(&data));
                assert_eq!(result, Err(damaged()), "{bit}");
                // The last read of the ordinary decoder can lose megabytes.
                let both = found.len().min(expected.len());
                assert!(found[..both] == expected[..both], "{bit}");
                assert!(PROBES.get() <= 2, "{}", PROBES.get());
            }
        }
    }
}

#[test]
fn a_place_without_data_behind_it_is_truncated() {
    for bit in 0..8 {
        let (mut data, cancel) = (Vec::new(), CancellationToken::new());
        let budget = budget(&cancel);
        let mut empty: &[u8] = &[];
        let mut input = Input::new(&mut empty, budget);
        let mut output = Output {
            sink: &mut data,
            written: 0,
            budget,
            progress: &mut |_| {},
            points: None,
        };
        let result = rest(&mut input, &mut output, (b'9', bit, 0));
        assert_eq!(result, Err(StreamFailure::Truncated), "{bit}");
    }
}

#[test]
fn a_sink_that_stops_ends_the_work() {
    struct Full(usize);
    impl Write for Full {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 = self
                .0
                .checked_sub(bytes.len())
                .ok_or(io::ErrorKind::BrokenPipe)?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let packed = pack(&text(6_000_000), 1);
    let cancel = CancellationToken::new();
    let mut input = &*packed;
    let (format, budget) = (StreamFormat::Bzip2, budget(&cancel));
    let result = decode_stream(format, &mut input, &mut Full(150_000), &budget, &mut |_| {});
    assert!(
        matches!(result, Err(StreamFailure::Io { .. })),
        "{result:?}"
    );
    // Somebody who wants the start does not pay for much more.
    assert!(
        packed.len() - input.len() < packed.len() / 3,
        "{}",
        input.len()
    );

    let mut input = &*packed;
    let mut limited = budget;
    limited.max_output = 250_000;
    let mut data = Vec::new();
    let result = decode_stream(format, &mut input, &mut data, &limited, &mut |_| {});
    assert_eq!(result, Err(StreamFailure::limit("output")));
    assert!(
        data.len() > 180_000 && data.len() <= 250_000,
        "{}",
        data.len()
    );
}
