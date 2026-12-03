//! A dictionary named for the RAR 7 target is fitted to the input, as RAR fits
//! it and as the RAR 5 path fits the dictionary it picks itself. A small member
//! then declares a small window, and one of 4 GiB or less is written as a v50
//! member, which UnRAR reads without being told the dictionary size.

#![cfg(feature = "write")]

use rars::rar50::CompressionInfo;
use rars::{Archive, ArchiveReader, ArchiveVersion, Builder};

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;
/// 4 GiB and one 32nd, the smallest RAR 7 dictionary over 4 GiB.
const OVER_4_GIB: u64 = 4224 * MIB;

/// Words picked by an LCG, so the data compresses but does not repeat whole.
fn text(len: usize) -> Vec<u8> {
    let words: [&[u8]; 8] = [
        b"alpha ", b"beta ", b"gamma ", b"delta ", b"seven ", b"window ", b"fit ", b"rar ",
    ];
    let mut x = 0x1234_5678u32;
    let mut data = Vec::with_capacity(len + 8);
    while data.len() < len {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        data.extend_from_slice(words[(x >> 16) as usize % words.len()]);
    }
    data.truncate(len);
    data
}

fn write(builder: Builder, members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = builder;
    for (name, data) in members {
        builder
            .add_bytes(name.as_bytes().to_vec(), data.to_vec(), None, None)
            .unwrap();
    }
    builder.to_bytes().unwrap()
}

/// What each member declares, checked against the data it decodes to.
fn declared(bytes: Vec<u8>, members: &[(&str, &[u8])]) -> Vec<CompressionInfo> {
    let archive = ArchiveReader::read_owned(bytes).unwrap();
    for (name, data) in members {
        let decoded = archive.read_member(name.as_bytes(), None).unwrap().unwrap();
        assert_eq!(&decoded, data, "{name}");
    }
    let Archive::Rar50Plus(archive) = archive else {
        panic!("a RAR 5 archive");
    };
    archive
        .files()
        .map(|file| file.decoded_compression_info().unwrap())
        .collect()
}

#[test]
fn a_small_member_declares_what_the_rar5_path_would_and_decodes() {
    let data = text(64 * KIB as usize);
    let members = [("small.txt", data.as_slice())];
    let rar7 = declared(
        write(
            Builder::new(ArchiveVersion::Rar70).dictionary_size(Some(OVER_4_GIB)),
            &members,
        ),
        &members,
    );
    let rar5 = declared(
        write(Builder::new(ArchiveVersion::Rar50), &members),
        &members,
    );
    assert!(
        rar7[0].dictionary_size <= rar5[0].dictionary_size,
        "RAR 7 declares {} bytes, RAR 5 {}",
        rar7[0].dictionary_size,
        rar5[0].dictionary_size
    );
    assert_eq!(rar7[0].dictionary_size, 128 * KIB);
    assert_eq!(rar7[0].algorithm_version, 0, "a v50 member");
}

#[test]
fn the_fitted_window_reaches_past_the_member_or_the_solid_stream() {
    let first = text(100 * KIB as usize);
    let second = text(150 * KIB as usize);
    let members = [
        ("first.txt", first.as_slice()),
        ("second.txt", second.as_slice()),
    ];
    let builder = || Builder::new(ArchiveVersion::Rar70).dictionary_size(Some(OVER_4_GIB));

    // Each member starts afresh, so only the larger one has to be reached.
    let separate = declared(write(builder(), &members), &members);
    assert!(separate
        .iter()
        .all(|info| info.dictionary_size == 256 * KIB && info.algorithm_version == 0));

    // A solid archive is one stream through one window.
    let solid = declared(write(builder().solid(true), &members), &members);
    assert!(solid
        .iter()
        .all(|info| info.dictionary_size == 256 * KIB && info.algorithm_version == 0));

    // A stored member has no window, and declares the smallest.
    let stored = declared(write(builder().store(true), &members), &members);
    assert!(stored
        .iter()
        .all(|info| info.dictionary_size == 128 * KIB && info.algorithm_version == 0));
}

#[test]
fn a_named_size_stands_once_the_input_reaches_it() {
    // 192 KiB is a RAR 7 size between two RAR 5 ones. Input that 128 KiB does
    // not reach past keeps it, in the v70 format; smaller input does not.
    let builder = || Builder::new(ArchiveVersion::Rar70).dictionary_size(Some(192 * KIB));
    let large = text(160 * KIB as usize);
    let members = [("large.txt", large.as_slice())];
    let kept = declared(write(builder(), &members), &members);
    assert_eq!(kept[0].dictionary_size, 192 * KIB);
    assert_eq!(kept[0].algorithm_version, 1, "a v70 member");

    let small = text(100 * KIB as usize);
    let members = [("small.txt", small.as_slice())];
    let fitted = declared(write(builder(), &members), &members);
    assert_eq!(fitted[0].dictionary_size, 128 * KIB);
    assert_eq!(fitted[0].algorithm_version, 0);
}

#[test]
fn a_size_the_format_cannot_take_is_refused_whatever_the_input() {
    for (format, size) in [
        (ArchiveVersion::Rar70, 100 * KIB),
        (ArchiveVersion::Rar70, 4224 * MIB + 4 * KIB),
        (ArchiveVersion::Rar50, OVER_4_GIB),
    ] {
        let mut builder = Builder::new(format).dictionary_size(Some(size));
        builder
            .add_bytes(b"tiny.txt".to_vec(), b"tiny".to_vec(), None, None)
            .unwrap();
        assert!(
            builder.to_bytes().is_err(),
            "{format:?} with a {size}-byte dictionary"
        );
    }
}
