use std::io::Write as _;
use std::num::NonZeroU64;

use super::super::super::super::{CancellationToken, DecoderMemory};
use super::super::codecs::{Lz4Block, lz4_tests, lzop_tests};
use super::super::{DecodeBudget, Decoded, StreamFailure, StreamFormat, decode_part};
use super::*;

fn point(output: u64, data: bool) -> Point {
    let place = if data {
        Place::Deflate(Box::default())
    } else {
        Place::Member
    };
    Point {
        output,
        input: output / 2,
        place,
    }
}

#[test]
fn points_keep_their_distance_and_their_number() {
    for (data, most) in [(true, MOST_WITH_DATA), (false, MOST)] {
        let points = Points::default();
        assert!(points.before(u64::MAX).is_none());
        let step = 1 << 20;
        for output in (0..200_000).map(|count| count * step) {
            assert_eq!(points.due(output), points.kept().due(output));
            points.add(point(output, data));
            assert!(points.count() <= most);
        }
        let kept = points.kept();
        assert!(kept.points.len() > most / 3, "{}", kept.points.len());
        assert!(kept.points[0].output >= kept.spacing);
        assert!(
            (kept.points.windows(2)).all(|pair| pair[1].output - pair[0].output >= kept.spacing)
        );
        drop(kept);
        for output in [0, step, 7 * SPACING, 100_000 * step, u64::MAX] {
            let start = points.start_before(output);
            assert_eq!(points.before(output).map_or(0, |point| point.output), start);
            assert!(start <= output);
        }
    }
}

#[test]
fn points_of_lz4_frames_count_their_data() {
    let points = Points::default();
    let history = vec![0; 64 << 10];
    for output in (1..2000).map(|count| count * SPACING) {
        if points.due(output) {
            points.add(Point {
                output,
                input: output,
                place: Place::Lz4(Box::new(Lz4Block::after(history.clone()))),
            });
        }
        assert!(points.count() <= MOST_WITH_DATA / 2);
    }
    assert!(points.count() > MOST_WITH_DATA / 6);
}

/// Lines that compress to about half, and no two alike.
fn text(size: usize) -> Vec<u8> {
    let mut state = 11_u64;
    let mut data = Vec::with_capacity(size + 32);
    while data.len() < size {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let line = format!("{} {:x}\n", data.len(), state >> 40);
        data.extend_from_slice(line.as_bytes());
    }
    data.truncate(size);
    data
}

fn part(
    format: StreamFormat,
    packed: &[u8],
    from: Option<&Point>,
    points: Option<&Points>,
) -> (Vec<u8>, Result<Decoded, StreamFailure>) {
    let cancel = CancellationToken::new();
    let budget = DecodeBudget {
        max_output: u64::MAX,
        output_limit: "output",
        max_input: u64::MAX,
        input_limit: "input",
        deadline: None,
        time_limit: "time",
        cancel: &cancel,
        memory: DecoderMemory::Available,
        recorded_size: None,
    };
    let mut data = Vec::new();
    let mut input = &packed[from.map_or(0, |point| point.input as usize)..];
    let result = decode_part(format, &mut input, &mut data, &budget, None, from, points);
    (data, result)
}

fn gzip(data: &[u8], level: u32) -> Vec<u8> {
    let level = flate2::Compression::new(level);
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), level);
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

fn xz(data: &[u8], block: u64, check: lzma_rust2::CheckType) -> Vec<u8> {
    let mut options = lzma_rust2::XzOptions::with_preset(0);
    options.set_block_size(NonZeroU64::new(block));
    options.set_check_sum_type(check);
    let mut writer = lzma_rust2::XzWriter::new(Vec::new(), options).unwrap();
    writer.write_all(data).unwrap();
    writer.finish().unwrap()
}

fn lzip(data: &[u8]) -> Vec<u8> {
    let options = lzma_rust2::LzipOptions::with_preset(0);
    let mut writer = lzma_rust2::LzipWriter::new(Vec::new(), options);
    writer.write_all(data).unwrap();
    writer.finish().unwrap()
}

fn bzip2(data: &[u8]) -> Vec<u8> {
    let level = bzip2::Compression::new(1);
    let mut encoder = bzip2::write::BzEncoder::new(Vec::new(), level);
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

fn zstd(data: &[u8]) -> Vec<u8> {
    let level = ruzstd::encoding::CompressionLevel::Fastest;
    ruzstd::encoding::compress_to_vec(data, level)
}

fn lz4(data: &[u8], linked: bool) -> Vec<u8> {
    let writer = lz4_tests::Writer {
        linked,
        content_size: linked,
        ..Default::default()
    };
    writer.frame(data)
}

const NEAR: u64 = 200 << 10;

/// Streams with several places to start at.
fn streams(data: &[u8]) -> Vec<(StreamFormat, Vec<u8>, &'static str)> {
    let parts = |pack: &dyn Fn(&[u8]) -> Vec<u8>, size| data.chunks(size).flat_map(pack).collect();
    let kb = 1 << 10;
    let (gz, xz_format) = (StreamFormat::Gzip, StreamFormat::Xz);
    let check = lzma_rust2::CheckType::Crc64;
    // What opens as Zstandard can turn out to be LZ4.
    let skippable = [&[0x50, 0x2a, 0x4d, 0x18, 100, 0, 0, 0][..], &[7; 100]].concat();
    vec![
        (gz, gzip(data, 0), "stored"),
        (gz, gzip(data, 3), "fast"),
        (gz, gzip(data, 6), "default"),
        (gz, gzip(data, 9), "best"),
        (gz, parts(&|part| gzip(part, 6), 50 * kb), "many members"),
        (gz, parts(&|part| gzip(part, 6), 500 * kb), "large members"),
        (StreamFormat::Bzip2, bzip2(data), "one stream"),
        (StreamFormat::Bzip2, parts(&bzip2, 450 * kb), "many streams"),
        (xz_format, xz(data, 150 << 10, check), "blocks"),
        (
            xz_format,
            xz(data, 60 << 10, lzma_rust2::CheckType::None),
            "no check",
        ),
        (
            xz_format,
            parts(&|part| xz(part, 100 << 10, check), 500 * kb),
            "streams",
        ),
        (StreamFormat::Lzip, parts(&lzip, 150 * kb), "members"),
        (StreamFormat::Zstd, parts(&zstd, 150 * kb), "frames"),
        (StreamFormat::Lz4, lz4(data, true), "linked blocks"),
        (StreamFormat::Lz4, lz4(data, false), "independent blocks"),
        (
            StreamFormat::Lz4,
            parts(&|part| lz4(part, true), 500 * kb),
            "many frames",
        ),
        (
            StreamFormat::Lzop,
            lzop_tests::Writer::default().file(data),
            "blocks",
        ),
        (
            StreamFormat::Lzop,
            parts(&|part| lzop_tests::Writer::default().file(part), 500 * kb),
            "files",
        ),
        (
            StreamFormat::Zstd,
            [&skippable[..], &lz4(data, true)].concat(),
            "LZ4 blocks behind a skippable frame",
        ),
        (
            StreamFormat::Zstd,
            [&skippable[..], &parts(&|part| lz4(part, false), 500 * kb)].concat(),
            "LZ4 frames behind a skippable frame",
        ),
    ]
}

#[test]
fn every_point_gives_the_rest_of_the_stream() {
    let data = [text(500 << 10), vec![b'z'; 400 << 10], text(900 << 10)].concat();
    for (format, packed, name) in streams(&data) {
        let points = Points::every(NEAR);
        let (all, whole) = part(format, &packed, None, Some(&points));
        let whole = whole.unwrap();
        assert!(all == data, "{format:?} {name}");
        let kept = points.kept().points.clone();
        assert!(kept.len() >= 3, "{format:?} {name}: {}", kept.len());
        for point in &kept {
            let at = point.output;
            assert!(at >= NEAR && point.input > 0);
            let (rest, result) = part(format, &packed, Some(point), None);
            assert!(rest == data[at as usize..], "{format:?} {name} at {at}");
            // The checks at the end of the stream hold as well.
            let result = result.unwrap_or_else(|error| panic!("{format:?} {name}: {error:?}"));
            assert_eq!(
                (result.bytes, result.input_bytes),
                (whole.bytes, whole.input_bytes)
            );
            assert_eq!(result.checked, whole.checked);
        }
        // Damage behind the point is found from there too.
        let mut damaged = packed.clone();
        let last = kept.last().unwrap();
        let middle = (last.input as usize + packed.len()) / 2;
        damaged[middle] ^= 0x10;
        let (rest, result) = part(format, &damaged, Some(last), None);
        let same = rest == data[last.output as usize..];
        assert!(
            result.is_err() || !whole.checked && !same,
            "{format:?} {name}"
        );
        let cut = &packed[..packed.len() - 1];
        let (_, result) = part(format, cut, Some(last), None);
        assert_eq!(result, Err(StreamFailure::Truncated), "{format:?} {name}");
    }
}

#[test]
fn a_wrong_point_gives_no_data() {
    let data = text(1 << 20);
    let packed = gzip(&data, 6);
    let points = Points::every(NEAR);
    part(StreamFormat::Gzip, &packed, None, Some(&points))
        .1
        .unwrap();
    let last = points.before(u64::MAX).unwrap();
    let Place::Deflate(restart) = &last.place else {
        panic!("{last:?}");
    };
    let wrong = |change: &dyn Fn(&mut Point)| {
        let mut point = last.clone();
        change(&mut point);
        part(StreamFormat::Gzip, &packed, Some(&point), None)
    };
    for by in [-1000, -1, 1, 1000] {
        let (rest, result) = wrong(&|point| point.input = point.input.wrapping_add_signed(by));
        assert!(rest.is_empty() && result.is_err(), "{by}: {result:?}");
    }
    let (rest, result) = wrong(&|point| {
        let mut restart = restart.clone();
        restart.spoil();
        point.place = Place::Deflate(restart);
    });
    assert!(rest.is_empty() && result.is_err());
}

#[test]
fn one_long_block_has_no_place_to_start() {
    // The fastest level of zlib-ng and zlib-rs writes one block, whatever
    // the size.
    let data = text(1 << 20);
    let points = Points::every(NEAR);
    let packed = gzip(&data, 1);
    let (all, result) = part(StreamFormat::Gzip, &packed, None, Some(&points));
    assert!(all == data && result.unwrap().checked);
    assert_eq!(points.count(), 0);
}
