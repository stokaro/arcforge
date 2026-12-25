//! Unity bundles.

use std::io;
use std::time::{Duration, Instant};

use lzma_rust2::{LzmaOptions, LzmaWriter};

use super::*;
use crate::archive::StreamLimits;

const BUNDLES: [(&str, &str, &str, &str); 12] = [
    ("unityfs-stored.bundle", "UnityFS 6", "2018.4.0f1", "Stored"),
    ("unityfs-lz4.bundle", "UnityFS 6", "2018.4.0f1", "LZ4"),
    ("unityfs-lzma.bundle", "UnityFS 6", "2018.4.0f1", "LZMA"),
    (
        "unityfs-v6-aligned.bundle",
        "UnityFS 6",
        "2019.4.20f1",
        "LZ4",
    ),
    ("unityfs-v7.bundle", "UnityFS 7", "2020.3.48f1", "LZMA"),
    ("unityfs-v8.bundle", "UnityFS 8", "2022.3.10f1", "LZ4"),
    ("unityfs-zstd.bundle", "UnityFS 8", "", "Stored, Zstandard"),
    ("unityfs-v9.bundle", "UnityFS 9", "7000.0.0b2", "LZ4"),
    ("old.unityraw", "UnityRaw 3", "4.7.2f1", "Stored"),
    ("old.unity3d", "UnityWeb 3", "4.7.2f1", "LZMA"),
    ("old-levels.unity3d", "UnityWeb 3", "4.7.2f1", "LZMA"),
    ("web.data", "UnityWebData 1.0", "", "Stored"),
];

/// The flags of the blocks.
const STORED: u16 = 0;
const LZMA: u16 = 1;
const LZ4: u16 = 3;
const ZSTD: u16 = 5;
/// The checksum of `right` in the frame that `zstd --check` writes.
const CHECKSUM: u32 = 0xbeb3_3e92;

/// A block with its flags, its unpacked size and its packed data.
struct Block {
    flags: u16,
    size: u32,
    data: Vec<u8>,
}

/// A packed block of `data`.
fn block(flags: u16, data: &[u8]) -> Block {
    let packed = match flags {
        LZ4 => lz4_flex::block::compress(data),
        LZMA => {
            let options = LzmaOptions {
                dict_size: 1 << 16,
                ..LzmaOptions::default()
            };
            let mut writer =
                LzmaWriter::new_use_header(Vec::new(), &options, Some(data.len() as u64)).unwrap();
            io::Write::write_all(&mut writer, data).unwrap();
            let mut packed = writer.finish().unwrap();
            // A bundle does not have the size in the data.
            packed.drain(5..13);
            packed
        }
        ZSTD => {
            ruzstd::encoding::compress_to_vec(data, ruzstd::encoding::CompressionLevel::Fastest)
        }
        _ => data.to_vec(),
    };
    Block {
        flags,
        size: data.len() as u32,
        data: packed,
    }
}

/// A Zstandard frame with this header and one part, which is not compressed.
fn zstd_frame(header: &[u8], data: &[u8]) -> Vec<u8> {
    let part = (data.len() as u32) << 3 | 1;
    [
        &[0x28, 0xb5, 0x2f, 0xfd],
        header,
        &part.to_le_bytes()[..3],
        data,
    ]
    .concat()
}

fn list(blocks: &[Block], files: &[(&[u8], u64, u64)]) -> Vec<u8> {
    let mut list = vec![0; 16];
    list.extend((blocks.len() as u32).to_be_bytes());
    for block in blocks {
        list.extend(block.size.to_be_bytes());
        list.extend((block.data.len() as u32).to_be_bytes());
        list.extend(block.flags.to_be_bytes());
    }
    list.extend((files.len() as u32).to_be_bytes());
    for (name, at, size) in files {
        list.extend(at.to_be_bytes());
        list.extend(size.to_be_bytes());
        list.extend(4_u32.to_be_bytes());
        list.extend(*name);
        list.push(0);
    }
    list
}

/// The start of a bundle, up to its length.
fn start(signature: &str, version: u32, engine: &str) -> Vec<u8> {
    let mut bytes = format!("{signature}\0").into_bytes();
    bytes.extend(version.to_be_bytes());
    bytes.extend(b"5.x.x\0");
    bytes.extend(format!("{engine}\0").as_bytes());
    bytes
}

/// A UnityFS whose list has the sizes and the flags of the header.
fn framed(
    (version, engine): (u32, &str),
    (stored, size, flags): (u32, u32, u32),
    list: &[u8],
    blocks: &[Block],
) -> Vec<u8> {
    let mut bytes = start("UnityFS", version, engine);
    let data: usize = blocks.iter().map(|block| block.data.len()).sum();
    let length = bytes.len() + 20 + list.len() + data;
    bytes.extend((length as u64).to_be_bytes());
    for field in [stored, size, flags] {
        bytes.extend(field.to_be_bytes());
    }
    bytes.extend(list);
    for block in blocks {
        bytes.extend(&block.data);
    }
    bytes
}

/// A UnityFS 6 with a list that is not packed.
fn bundle(blocks: &[Block], files: &[(&[u8], u64, u64)]) -> Vec<u8> {
    let list = list(blocks, files);
    let size = list.len() as u32;
    framed((6, "2018.4.0f1"), (size, size, 0x40), &list, blocks)
}

/// Bytes that no method makes much shorter.
fn noise(count: usize) -> Vec<u8> {
    let mut state = 1_u32;
    (0..count)
        .map(|_| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) as u8
        })
        .collect()
}

fn invalid_with(error: &ArchiveError, reason: &str) -> bool {
    matches!(error, ArchiveError::InvalidArchive(text) if text.contains(reason))
}

fn unsupported_with(error: &ArchiveError, reason: &str) -> bool {
    matches!(error, ArchiveError::Unsupported(text) if text.contains(reason))
}

#[test]
fn bundles_of_all_versions_are_read() {
    for (name, version, engine, compression) in BUNDLES {
        let snapshot = direct(name);
        assert_eq!(snapshot.capabilities.format.id, "unity");
        holds_what_is_recorded(&snapshot, name);
        none_checked(&snapshot);
        let shown = |label| detail(&snapshot, None, label);
        assert_eq!(shown("Bundle").unwrap(), version, "{name}");
        assert_eq!(shown("Unity version").unwrap_or_default(), engine);
        assert_eq!(shown("Compression").unwrap(), compression, "{name}");
        assert!(shown("Checks").unwrap().contains("no checksum"));
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    }
}

#[test]
fn a_file_without_compression_can_be_read_in_place() {
    for (name, _, _, compression) in BUNDLES {
        let snapshot = direct(name);
        for entry in &snapshot.entries {
            let window = snapshot.session.entry_window(entry.id).unwrap();
            assert_eq!(window.is_some(), compression == "Stored", "{name}");
            // The files of a packed block have no packed size of their own.
            assert_eq!(
                entry.container.packed_size,
                (compression == "Stored").then_some(entry.size),
                "{name}"
            );
        }
    }
    // A file over two stored blocks is in one piece too, and one over a
    // stored and a packed block is not.
    let blocks = [
        block(STORED, b"first "),
        block(STORED, b"second"),
        block(LZ4, b" third"),
    ];
    let (_folder, snapshot) = opened(&bundle(&blocks, &[(b"two", 2, 8), (b"three", 2, 16)]));
    let window = |id| snapshot.session.entry_window(id).unwrap();
    assert!(window(0).is_some());
    assert!(window(1).is_none());
    assert_eq!(read(&snapshot, 0).unwrap(), b"rst seco");
    assert_eq!(read(&snapshot, 1).unwrap(), b"rst second third");
}

/// The other blocks are damaged, so the file can only be read without them.
#[test]
fn one_file_does_not_need_the_blocks_of_the_others() {
    // A reference to data before the start of the block, and a part of a kind
    // that does not exist.
    let lz4 = vec![0x0f, 0xff, 0xff, 0x00];
    let mut zstd = zstd_frame(&[0, 0x20], b"");
    zstd[6] = 7;
    for (flags, name, damaged) in [(LZ4, "LZ4", lz4), (ZSTD, "Zstandard", zstd)] {
        one_file_is_read_alone(flags, name, &damaged);
    }
}

fn one_file_is_read_alone(flags: u16, method: &str, damaged: &[u8]) {
    let data = noise(30_000);
    let mut blocks: Vec<_> = data.chunks(10_000).map(|part| block(flags, part)).collect();
    for at in [0, 2] {
        blocks[at].data = damaged.to_vec();
    }
    let files: [(&[u8], u64, u64); 3] = [
        (b"first", 0, 10_000),
        (b"middle", 10_100, 9_000),
        (b"last", 19_900, 200),
    ];
    let (_folder, snapshot) = opened(&bundle(&blocks, &files));
    assert_eq!(read(&snapshot, 1).unwrap(), &data[10_100..19_100]);
    let report = test(&snapshot);
    assert_eq!(report.unverified, 1);
    for name in ["first", "last"] {
        assert!(matches!(
            verdict(&report, &snapshot, name),
            EntryVerdict::Damaged { reason } if reason.contains(method)
        ));
    }
}

/// The files after damage in a block fail without unpacking it again.
#[test]
fn a_damaged_block_is_read_once() {
    let data = noise(400_000);
    let names: Vec<String> = (0..100).map(|n| format!("{n:02}")).collect();
    let files: Vec<(&[u8], u64, u64)> = (0..100)
        .map(|n| (names[n].as_bytes(), n as u64 * 4_000, 4_000))
        .collect();
    for (flags, cut) in [(LZMA, true), (LZMA, false), (ZSTD, true)] {
        let mut damaged = block(flags, &data);
        if cut {
            let length = damaged.data.len() / 2;
            damaged.data.truncate(length);
        } else {
            // The data then refers to bytes before its start.
            damaged.data[20..200].fill(0x55);
        }
        let bytes = bundle(&[damaged], &files);
        let (_folder, snapshot) = opened(&bytes);
        let count = reads_damage_once(&snapshot, bytes.len());
        // The decoder of Zstandard reads the whole block at first.
        assert!(count >= if cut { 40 } else { 90 }, "{flags:#x}: {count}");
        assert_eq!(
            leaves_out_what_a_test_finds(&snapshot).unread(),
            count as u64
        );
    }
}

/// All files are in one block, and with LZMA only the start of it is unpacked
/// for one file. The decoder of Zstandard first fills its window, which is as
/// large as the block here.
#[test]
fn one_pass_unpacks_a_large_block_once() {
    for flags in [LZMA, ZSTD] {
        one_pass_unpacks_once(flags);
    }
}

fn one_pass_unpacks_once(flags: u16) {
    let data = noise(400_000);
    let blocks = [block(flags, &data)];
    let packed = blocks[0].data.len() as u64;
    // Their order in the list is not the order of their data.
    let files: [(&[u8], u64, u64); 4] = [
        (b"last", 300_000, 100_000),
        (b"first", 0, 100_000),
        (b"second", 100_000, 100_000),
        (b"again", 150_000, 1000),
    ];
    let (_folder, snapshot) = opened(&bundle(&blocks, &files));
    assert_eq!(names(&snapshot), ["first", "second", "again", "last"]);
    let second = entry(&snapshot, "second").id;
    assert_eq!(snapshot.session.decoded_before(second), 100_000);
    let pass = |ids: &[_]| {
        let policy = FilenamePolicy::default();
        let limits = StreamLimits::default();
        let mut stream = snapshot
            .session
            .begin_stream(&policy, &limits, &CancellationToken::new())
            .unwrap();
        let mut bytes = Vec::new();
        for id in ids {
            stream.copy_entry(*id, &mut bytes, &mut |_| {}).unwrap();
        }
        (bytes, stream.finish().unwrap())
    };
    let (bytes, totals) = pass(&[second]);
    assert_eq!(bytes, &data[100_000..200_000]);
    assert_eq!(totals.bytes_discarded, 100_000);
    let most = if flags == ZSTD {
        packed
    } else {
        packed * 3 / 4
    };
    assert!(totals.bytes_read <= most, "{totals:?}");

    let (bytes, totals) = pass(&[0, 1, 3]);
    assert_eq!(
        bytes,
        [&data[..200_000], &data[300_000..]].concat(),
        "the files that do not overlap"
    );
    assert_eq!(totals.bytes_discarded, 100_000);
    assert!(totals.bytes_read <= packed, "{totals:?}");
    // One that starts before the end of the last one is read from the start.
    let (bytes, _) = pass(&[0, 1, 2]);
    assert_eq!(bytes[200_000..], data[150_000..151_000]);
}

#[test]
fn a_file_over_blocks_with_several_methods_is_read() {
    let data = noise(9900);
    let blocks = [
        block(STORED, &data[..1000]),
        block(LZ4, &data[1000..4000]),
        block(STORED, b""),
        block(LZMA, &data[4000..8000]),
        block(LZ4, &data[8000..9000]),
        block(ZSTD, &data[9000..]),
    ];
    let (_folder, snapshot) = opened(&bundle(
        &blocks,
        &[(b"all", 0, 9900), (b"part", 3999, 5002), (b"empty", 8, 0)],
    ));
    assert_eq!(names(&snapshot), ["all", "empty", "part"]);
    assert_eq!(read(&snapshot, 0).unwrap(), data);
    assert_eq!(read(&snapshot, 1).unwrap(), b"");
    assert_eq!(read(&snapshot, 2).unwrap(), &data[3999..9001]);
    assert_eq!(
        detail(&snapshot, None, "Compression").unwrap(),
        "LZ4, LZMA, Stored, Zstandard"
    );
}

#[test]
fn methods_that_are_not_read_are_named_and_the_other_files_are_read() {
    for (flags, name, encrypted) in [
        (4, "LZHAM", false),
        (9, "method 9", false),
        (0x103, "encryption of Unity China", true),
    ] {
        let blocks = [
            block(LZ4, b"plain"),
            Block {
                flags,
                size: 6,
                data: b"secret".to_vec(),
            },
        ];
        let bytes = bundle(&blocks, &[(b"a", 0, 5), (b"b", 3, 8)]);
        let (_folder, snapshot) = opened(&bytes);
        assert_eq!(read(&snapshot, 0).unwrap(), b"plain");
        assert!(unsupported_with(&read(&snapshot, 1).unwrap_err(), name));
        assert_eq!(snapshot.entries[1].encrypted, encrypted);
        let report = test(&snapshot);
        assert!(matches!(
            verdict(&report, &snapshot, "b"),
            EntryVerdict::Unsupported { reason } if reason.contains(name)
        ));

        // The list of the files can have the same method.
        let list = list(&[], &[]);
        let size = list.len() as u32;
        let flags = u32::from(flags) & 0x3f | 0x40;
        if !encrypted {
            let error = refused(&framed((6, "2018.4.0f1"), (size, size, flags), &list, &[]));
            assert!(unsupported_with(&error, name), "{error:?}");
            assert!(unsupported_with(&error, "list of the files"));
        }
    }
}

/// The header of versions 1 and 2 ends before the fields that version 3 added,
/// and nothing here needs those. UnityPy reads these files too.
#[test]
fn the_first_versions_have_a_shorter_header() {
    for name in ["old.unityraw", "old.unity3d"] {
        let original = std::fs::read(fixture(name)).unwrap();
        for version in [1, 2] {
            let mut bytes = original.clone();
            change_at(&mut bytes, 9, &u32::to_be_bytes(version));
            let (_folder, snapshot) = opened(&bytes);
            holds_what_is_recorded(&snapshot, name);
            let bundle = detail(&snapshot, None, "Bundle").unwrap();
            assert!(bundle.ends_with(&format!(" {version}")), "{bundle}");
        }
    }
}

/// The flag of the encryption before 2022 is the one of the alignment today.
#[test]
fn a_bundle_of_unity_china_is_told_from_an_aligned_one() {
    let data = [block(STORED, b"data")];
    let list = list(&data, &[(b"a", 0, 4)]);
    let size = list.len() as u32;
    let open = |engine: &str, flags: u32| {
        let mut bytes = framed((6, engine), (size, size, flags), &list, &data);
        // Both are aligned, so that the data is where the flag says.
        let end = bytes.len() - 4;
        let space = end.next_multiple_of(16) - end;
        bytes.splice(end..end, vec![0; space]);
        let folder = Folder::new();
        let path = folder.write("bundle", &bytes);
        open_with(&path, &ArchiveLimits::default()).map(|snapshot| names(&snapshot))
    };
    for (engine, flags) in [
        ("2018.4.0f1", 0x240),
        ("2020.3.33f1c1", 0x240),
        ("2021.3.1f1c1", 0x240),
        ("2022.1.0f1c1", 0x240),
        ("2020.3.34f1c1", 0x440),
        ("2022.3.10f1c1", 0x1440),
        ("0.0.0", 0x440),
    ] {
        let error = open(engine, flags).unwrap_err();
        assert!(unsupported_with(&error, "Unity China"), "{engine}");
        assert!(unsupported_with(&error, "key"), "{engine}");
    }
    for engine in ["2020.3.34f1", "2021.3.2f1", "2022.1.1f1", "6000.0.1f1", ""] {
        assert_eq!(open(engine, 0x240).unwrap(), ["a"], "{engine}");
    }
}

#[test]
fn other_versions_are_refused_by_number() {
    for (signature, version) in [
        ("UnityFS", 5),
        ("UnityFS", 10),
        ("UnityFS", u32::MAX),
        ("UnityRaw", 4),
        ("UnityWeb", 0),
        ("UnityWeb", 6),
    ] {
        let mut bytes = start(signature, version, "5.0.0f1");
        bytes.extend([0; 64]);
        let error = refused(&bytes);
        assert!(
            unsupported_with(&error, &format!("{signature} {version} is not a version")),
            "{error:?}"
        );
    }
}

/// A file with a wrong place is listed, and the others can be read.
#[test]
fn a_file_outside_the_data_ends_with_an_error_for_that_file() {
    let blocks = [block(STORED, b"stored"), block(LZ4, b"packed")];
    let (_folder, snapshot) = opened(&bundle(
        &blocks,
        &[
            (b"good", 0, 12),
            (b"long", 6, 7),
            (b"far", u64::MAX - 1, 1),
            (b"huge", 1, 1 << 60),
        ],
    ));
    assert_eq!(read(&snapshot, 0).unwrap(), b"storedpacked");
    let report = test(&snapshot);
    assert_eq!(report.unverified, 1);
    for name in ["long", "far", "huge"] {
        let verdict = verdict(&report, &snapshot, name);
        assert!(
            matches!(verdict, EntryVerdict::Damaged { reason } if reason.contains("outside")),
            "{name}: {verdict:?}"
        );
    }
    // No real bundle has such numbers, and they have no sum.
    let error = refused(&bundle(&blocks, &[(b"a", 1, u64::MAX)]));
    assert!(invalid_with(&error, "place of a file"), "{error:?}");
}

/// A download that stopped has the list, and the files that are whole.
#[test]
fn a_bundle_that_is_cut_short_keeps_its_first_files() {
    let folder = Folder::new();
    for (name, whole) in [
        ("unityfs-stored.bundle", 4),
        ("unityfs-lz4.bundle", 0),
        ("unityfs-lzma.bundle", 4),
        ("unityfs-zstd.bundle", 0),
        ("old.unity3d", 3),
        ("web.data", 2),
    ] {
        let bytes = std::fs::read(fixture(name)).unwrap();
        let path = folder.write(name, &bytes[..bytes.len() - 200]);
        let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
        if name != "web.data" {
            assert!(snapshot.warnings[0].contains("Files at its end"));
        }
        let report = test(&snapshot);
        assert!(report.unverified >= whole, "{name}: {report:?}");
        assert!(report.unverified < snapshot.entries.len(), "{name}");
    }
}

#[test]
fn bytes_after_a_bundle_are_reported() {
    for name in ["unityfs-lz4.bundle", "unityfs-v8.bundle", "old.unity3d"] {
        let mut bytes = std::fs::read(fixture(name)).unwrap();
        bytes.extend(b"appended");
        let (_folder, snapshot) = opened(&bytes);
        assert_eq!(
            read(&snapshot, 1).unwrap().len(),
            snapshot.entries[1].size as usize
        );
        assert_eq!(
            snapshot.session.unlisted_part().unwrap(),
            "8 bytes after the bundle are not listed",
            "{name}"
        );
    }
}

#[test]
fn hostile_sizes_do_not_decide_what_is_allocated() {
    let good = list(&[], &[]);
    let open = |(stored, size, flags), list: &[u8]| {
        refused(&framed((6, "2018.4.0f1"), (stored, size, flags), list, &[]))
    };
    let small = good.len() as u32;
    for (what, error) in [
        ("the list", open((small, u32::MAX, 0x43), &good)),
        ("its packed data", open((u32::MAX, small, 0x43), &good)),
        ("the blocks", {
            let mut list = good.clone();
            change_at(&mut list, 16, &u32::MAX.to_be_bytes());
            open((small, small, 0x40), &list)
        }),
    ] {
        assert!(
            matches!(error, ArchiveError::LimitExceeded(_)),
            "{what}: {error:?}"
        );
    }
    for (what, error) in [
        ("an LZ4 list", open((small, 1 << 20, 0x43), &good)),
        ("a list outside", open((1 << 20, 1 << 20, 0x40), &good)),
        ("one at the end", open((1 << 20, 1 << 20, 0xc0), &good)),
        ("the files", {
            let mut list = good.clone();
            change_at(&mut list, 20, &u32::MAX.to_be_bytes());
            open((small, small, 0x40), &list)
        }),
        ("a short list", open((small - 1, small - 1, 0x40), &good)),
    ] {
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{what}: {error:?}"
        );
    }

    // A block that says that it has 4 GB.
    let lying = |flags, data: Vec<u8>| Block {
        flags,
        size: u32::MAX,
        data,
    };
    let (_folder, snapshot) = opened(&bundle(&[lying(LZMA, vec![0xff; 64])], &[(b"lzma", 0, 10)]));
    let error = read(&snapshot, 0).unwrap_err();
    assert!(
        matches!(error, ArchiveError::MemoryNeeded { .. }),
        "{error:?}"
    );
    // LZ4 cannot make 64 bytes of so many. Then one byte and a copy of 16 KB
    // of it, for a block that has 64 bytes.
    let copy = [&[0x1f, 0, 1, 0][..], &[0xff; 64], &[0]].concat();
    for (size, data) in [(u32::MAX, vec![0; 64]), (1 << 20, vec![0; 64]), (64, copy)] {
        let block = Block {
            flags: LZ4,
            size,
            data,
        };
        let files: [(&[u8], u64, u64); 2] = [(b"lz4", 0, 10), (b"good", size.into(), 4)];
        let blocks = [block, self::block(LZ4, b"good")];
        let (_folder, snapshot) = opened(&bundle(&blocks, &files));
        let error = read(&snapshot, 0).unwrap_err();
        assert!(invalid_with(&error, "LZ4"), "{error:?}");
        assert_eq!(read(&snapshot, 1).unwrap(), b"good");
    }
    // Stored data with two sizes.
    let block = lying(STORED, vec![0; 64]);
    let error = refused(&bundle(&[block], &[(b"a", 0, 10)]));
    assert!(invalid_with(&error, "two sizes"), "{error:?}");
}

/// What the size of a block, the header of its frame and the data in it say
/// must agree.
#[test]
fn a_block_with_zstandard_must_have_its_recorded_size() {
    let open = |size: u32, data: Vec<u8>| {
        let block = Block {
            flags: ZSTD,
            size,
            data,
        };
        let files: [(&[u8], u64, u64); 1] = [(b"a", 0, size.into())];
        let (_folder, snapshot) = opened(&bundle(&[block], &files));
        read(&snapshot, 0)
    };
    // With a window, with the size, and with both.
    let headers: [&[u8]; 3] = [&[0, 0x20], &[0x20, 5], &[0x80, 0x20, 5, 0, 0, 0]];
    for header in headers {
        let frame = zstd_frame(header, b"right");
        assert_eq!(open(5, frame.clone()).unwrap(), b"right", "{header:x?}");
        for size in [4, 6] {
            let error = open(size, frame.clone()).unwrap_err();
            assert!(
                invalid_with(&error, "recorded size"),
                "{header:x?} {size}: {error:?}"
            );
        }
        for length in 1..frame.len() {
            let error = open(5, frame[..length].to_vec()).unwrap_err();
            assert!(
                invalid_with(&error, "Zstandard is cut short"),
                "{header:x?} {length}: {error:?}"
            );
        }
        let error = open(5, Vec::new()).unwrap_err();
        assert!(invalid_with(&error, "Zstandard is damaged"), "{error:?}");
    }
    // The frame says that it has another size than the data has.
    let error = open(5, zstd_frame(&[0x20, 6], b"right")).unwrap_err();
    assert!(invalid_with(&error, "recorded size"), "{error:?}");
    // A frame that needs a dictionary, which a bundle does not have.
    let error = open(5, zstd_frame(&[1, 0x20, 7], b"right")).unwrap_err();
    assert!(invalid_with(&error, "Zstandard"), "{error:?}");
}

/// Unity does not write a checksum into its blocks. One that is there is
/// compared when the end of the block is read.
#[test]
fn a_checksum_of_a_block_with_zstandard_is_compared() {
    for (checksum, whole) in [(CHECKSUM, true), (CHECKSUM ^ 1, false)] {
        let mut data = zstd_frame(&[0x24, 5], b"right");
        data.extend(checksum.to_le_bytes());
        let block = Block {
            flags: ZSTD,
            size: 5,
            data,
        };
        let (_folder, snapshot) = opened(&bundle(&[block], &[(b"a", 0, 3), (b"b", 3, 2)]));
        assert_eq!(read(&snapshot, 0).unwrap(), b"rig");
        match read(&snapshot, 1) {
            Ok(bytes) => assert!(whole && bytes == b"ht"),
            Err(error) => assert!(!whole && invalid_with(&error, "checksum"), "{error:?}"),
        }
    }
}

/// A window of 2 GiB for 5 bytes takes no more memory than they need, and one
/// for a block that is so large takes too much.
#[test]
fn the_window_of_zstandard_is_no_larger_than_the_block() {
    let block = |size: u32, data: &[u8]| Block {
        flags: ZSTD,
        size,
        data: zstd_frame(&[0, 0xa8], data),
    };
    let blocks = [
        block(5, b"small"),
        block(1 << 30, &vec![0; 32 << 10]),
        // Less data than anything of this size can have.
        block(u32::MAX, b"small"),
    ];
    let (_folder, snapshot) = opened(&bundle(&blocks[..1], &[(b"small", 0, 5)]));
    assert_eq!(read(&snapshot, 0).unwrap(), b"small");
    let files: [(&[u8], u64, u64); 1] = [(b"large", 0, 5)];
    let (_folder, snapshot) = opened(&bundle(&blocks[1..2], &files));
    let error = read(&snapshot, 0).unwrap_err();
    assert!(
        matches!(error, ArchiveError::MemoryNeeded { needed, .. } if (1 << 30..3 << 30).contains(&needed)),
        "{error:?}"
    );
    let blocks = [block(5, b"small"), block(u32::MAX, b"small")];
    let (_folder, snapshot) = opened(&bundle(&blocks, &[(b"small", 0, 5), (b"large", 5, 5)]));
    assert_eq!(read(&snapshot, 0).unwrap(), b"small");
    let error = read(&snapshot, 1).unwrap_err();
    assert!(invalid_with(&error, "Zstandard"), "{error:?}");
}

/// In version 9 each block has its place, which can be anywhere.
#[test]
fn a_block_of_version_9_with_a_wrong_place_is_refused() {
    let data = block(STORED, b"data");
    let open = |place: u64| {
        let mut list = list(std::slice::from_ref(&data), &[(b"a", 0, 4)]);
        list.splice(30..30, place.to_be_bytes());
        let size = list.len() as u32;
        // The list starts at a multiple of 16.
        let head = start("UnityFS", 9, "7000.0.0b2").len() + 20;
        let space = vec![0; head.next_multiple_of(16) - head];
        list.splice(0..0, space);
        let version = (9, "7000.0.0b2");
        let bytes = framed(
            version,
            (size, size, 0x40),
            &list,
            std::slice::from_ref(&data),
        );
        let folder = Folder::new();
        let path = folder.write("bundle", &bytes);
        let snapshot = open_with(&path, &ArchiveLimits::default())?;
        read(&snapshot, 0)
    };
    assert_eq!(open(0).unwrap(), b"data");
    for place in [1, 1 << 40, u64::MAX - 200, u64::MAX] {
        let error = open(place).unwrap_err();
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{place}: {error:?}"
        );
    }
}

/// Each of many files says that it has all of many blocks.
#[test]
fn many_files_over_many_blocks_open_in_time() {
    let blocks: Vec<_> = (0..20_000).map(|_| block(STORED, b"x")).collect();
    let files: Vec<(&[u8], u64, u64)> = (0..20_000).map(|_| (&b"a"[..], 0, 20_000)).collect();
    let bytes = bundle(&blocks, &files);
    let began = Instant::now();
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(snapshot.entries.len(), 20_000);
    assert_eq!(read(&snapshot, 7).unwrap().len(), 20_000);
    assert!(began.elapsed() < Duration::from_secs(60));
}

#[test]
fn a_list_of_a_bundle_stays_within_the_limits_of_the_open() {
    let blocks = [block(STORED, b"data")];
    let name = vec![b'n'; 0x1_0001];
    let error = refused(&bundle(&blocks, &[(&name, 0, 4)]));
    assert!(invalid_with(&error, "too long"), "{error:?}");
    let folder = Folder::new();
    let path = folder.write("a", &bundle(&blocks, &[(b"a", 0, 4), (b"b", 0, 4)]));
    let limits = ArchiveLimits {
        max_entries: 1,
        ..ArchiveLimits::default()
    };
    let error = open_with(&path, &limits).unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)));
}

#[test]
fn dangerous_and_repeated_names_in_a_bundle() {
    let blocks = [block(LZ4, b"evil")];
    for path in ["../evil.txt", "/evil.txt", "C:\\evil.txt", "a/../../b"] {
        let (_folder, snapshot) = opened(&bundle(&blocks, &[(path.as_bytes(), 0, 4)]));
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{path}: {error:?}"
        );
    }
    let files: [(&[u8], u64, u64); 2] = [(b"CAB-a", 0, 2), (b"CAB-a", 2, 2)];
    let (_folder, snapshot) = opened(&bundle(&blocks, &files));
    assert_eq!(names(&snapshot), ["CAB-a", "CAB-a"]);
    assert!(snapshot.entries[1].warnings[0].contains("also occurs at entry 0"));
    assert!(matches!(
        extract_refusal(&snapshot),
        ArchiveError::PathCollision { .. }
    ));
    assert_eq!(read(&snapshot, 1).unwrap(), b"il");
}

#[test]
fn cancel_stops_inside_a_large_file_of_a_bundle() {
    let data = noise(3 << 20);
    for (flags, size) in [
        // As Unity does: blocks of 128 KiB, and one for all data with LZMA.
        (STORED, 128 << 10),
        (LZ4, 128 << 10),
        (LZMA, data.len()),
        (ZSTD, 128 << 10),
        (ZSTD, data.len()),
    ] {
        let blocks: Vec<_> = data.chunks(size).map(|part| block(flags, part)).collect();
        let files: [(&[u8], u64, u64); 1] = [(b"large", 0, data.len() as u64)];
        let (_folder, snapshot) = opened(&bundle(&blocks, &files));
        cancel_inside(&snapshot, 0, 1 << 20);
    }
}

#[test]
fn cut_and_changed_bundles_do_not_panic() {
    let folder = Folder::new();
    for (name, ..) in BUNDLES {
        let bytes = std::fs::read(fixture(name)).unwrap();
        // Every byte of the header and the list, and some of the data.
        let head = bytes.len().min(300);
        let opened = change_bytes(&bytes, (0..head).chain((head..bytes.len()).step_by(211)));
        assert!(opened > 0, "{name}");
        for length in (0..head).chain((head..bytes.len()).step_by(97)) {
            let path = folder.write("cut", &bytes[..length]);
            if let Ok(snapshot) = open_with(&path, &ArchiveLimits::default()) {
                let report = test(&snapshot);
                assert!(
                    report.unverified < snapshot.entries.len(),
                    "{name} {length}"
                );
            }
        }
    }
}
