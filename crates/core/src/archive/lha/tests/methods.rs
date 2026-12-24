//! The methods of LHA, LArc, PMarc and LHARK: archives that these programs
//! wrote, against what lhasa and unar decode, as recorded in
//! tests/fixtures/lhasa-lha/manifest.txt, and archives built here for damage,
//! limits and Cancel.

use std::time::{Duration, Instant};

use super::super::recognizes;
use super::*;
use crate::archive::{DecoderMemory, IntegrityMode, SkipReason, TestOutcome, test_archive};
use sha2::{Digest, Sha256};

pub(super) fn lhasa(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/lhasa-lha")
        .join(name)
}

pub(super) fn open(name: &str) -> ArchiveSnapshot {
    builtin_registry()
        .open(
            &lhasa(name),
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The lines of the manifest that start with `kind`, without it.
fn recorded(kind: &str) -> Vec<String> {
    std::fs::read_to_string(lhasa("manifest.txt"))
        .unwrap()
        .lines()
        .filter_map(|line| line.strip_prefix(kind)?.strip_prefix(' '))
        .map(str::to_owned)
        .collect()
}

/// Bits from the high end of each byte, as the decoders read them.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    used: u32,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        for at in (0..count).rev() {
            if self.used.is_multiple_of(8) {
                self.bytes.push(0);
            }
            let bit = (value >> at & 1) as u8;
            *self.bytes.last_mut().unwrap() |= bit << (7 - self.used % 8);
            self.used += 1;
        }
    }
}

/// Blocks of the methods from -lh4- on. Each has trees of one code, so its
/// data is one byte many times, and takes no bits.
fn runs(offset_bits: u32, blocks: &[(u8, u16)]) -> (Vec<u8>, Vec<u8>) {
    let mut bits = Bits::default();
    let mut data = Vec::new();
    for &(byte, count) in blocks {
        bits.put(count.into(), 16);
        bits.put(0, 5 + 5);
        bits.put(0, 9);
        bits.put(byte.into(), 9);
        bits.put(0, 2 * offset_bits);
        data.extend(std::iter::repeat_n(byte, count.into()));
    }
    // The decoders look ahead.
    bits.put(0, 32);
    (bits.bytes, data)
}

/// The packed form of `data` as LArc's two methods write bytes that they do
/// not find in the window.
fn literals(method: &[u8; 5], data: &[u8]) -> Vec<u8> {
    if method == b"-lzs-" {
        let mut bits = Bits::default();
        for &byte in data {
            bits.put(1, 1);
            bits.put(byte.into(), 8);
        }
        return bits.bytes;
    }
    data.chunks(8)
        .flat_map(|part| std::iter::once(0xff).chain(part.iter().copied()))
        .collect()
}

fn packed(method: &[u8; 5], name: &[u8], packed: &[u8], data: &[u8]) -> Vec<u8> {
    Packed {
        method,
        level: 0,
        os: 0,
        name,
        extra: &[],
        packed,
        size: data.len(),
        crc: crc16(data),
    }
    .member()
}

#[test]
fn every_method_gives_what_another_program_decoded() {
    let entries = recorded("entry");
    let mut seen = 0;
    let mut codecs = std::collections::BTreeSet::new();
    for line in recorded("file") {
        let (name, sum) = line.split_once(' ').unwrap();
        assert_eq!(sha256(&std::fs::read(lhasa(name)).unwrap()), sum, "{name}");
        let expected: Vec<Vec<&str>> = entries
            .iter()
            .filter_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
            .map(|line| line.splitn(3, ' ').collect())
            .collect();
        if expected.is_empty() {
            continue;
        }
        let snapshot = open(name);
        assert_eq!(snapshot.capabilities.provider, "lha-rs");
        assert_eq!(snapshot.capabilities().format.id, "lha");
        let files: Vec<_> = snapshot
            .entries
            .iter()
            .filter(|entry| !entry.is_directory)
            .collect();
        let names: Vec<_> = files.iter().map(|entry| entry.name.shown()).collect();
        let wanted: Vec<_> = expected.iter().map(|fields| fields[2]).collect();
        assert_eq!(names, wanted, "{name}");
        for (entry, fields) in files.iter().zip(&expected) {
            let bytes = copied(&snapshot, entry.id).unwrap();
            assert_eq!(bytes.len().to_string(), fields[0], "{name}: {fields:?}");
            assert_eq!(sha256(&bytes), fields[1], "{name}: {fields:?}");
            assert_eq!(preview(&snapshot, fields[2]), bytes);
            assert_eq!(entry.size, bytes.len() as u64);
            assert!(entry.warnings.is_empty(), "{name}: {:?}", entry.warnings);
            codecs.insert(entry.container.codec.clone().unwrap());
            seen += 1;
        }
        let report = test_archive(
            &snapshot,
            &Default::default(),
            IntegrityMode::Test,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert!(
            matches!(report.outcome, TestOutcome::Verified),
            "{name}: {report:?}"
        );
    }
    assert_eq!(seen, entries.len());
    let codecs: Vec<_> = codecs.iter().map(String::as_str).collect();
    assert_eq!(
        codecs,
        [
            "larc-lz4", "lh0", "lh1", "lh4", "lhark", "lhx", "lz5", "lzs", "pm0", "pm1", "pm2"
        ]
    );
}

/// LHARK's data is under the name -lh7-, and the mark in its header is one
/// that other programs may write.
#[test]
fn lhark_and_lh7_are_told_apart_by_their_data() {
    let folder = Folder::new();
    let snapshot = open("lhark.lzh");
    assert_eq!(
        detail(&snapshot, None, "Methods").as_deref(),
        Some("-lh7- (LHARK)")
    );
    let expected = copied(&snapshot, 0).unwrap();

    // The same file without the mark. The header has level 1, so the system
    // is before the last two bytes of the base header.
    let mut unmarked = std::fs::read(lhasa("lhark.lzh")).unwrap();
    let os = usize::from(unmarked[0]) + 2 - 3;
    assert_eq!(unmarked[os], b' ');
    unmarked[os] = b'M';
    unmarked[1] = unmarked[1].wrapping_add(b'M' - b' ');
    let snapshot = open_bytes(&folder, &unmarked).unwrap();
    // The list has what the header says.
    assert_eq!(snapshot.entries[0].container.codec.as_deref(), Some("lh7"));
    assert_eq!(copied(&snapshot, 0).unwrap(), expected);

    // Two blocks: the size of the first one's trees moves the second. In the
    // large file the first block is longer than what is tried first, so both
    // methods decode the start.
    let small = [(b'a', 700), (b'b', 60)];
    let large = [(b'a', 0xffff), (b'a', 100), (b'b', 60)];
    for (bits, blocks) in [(5, small.as_slice()), (6, &small), (5, &large), (6, &large)] {
        let (bytes, data) = runs(bits, blocks);
        for (os, codec) in [(b' ', "lhark"), (b'M', "lh7")] {
            let member = Packed {
                method: b"-lh7-",
                level: 1,
                os,
                name: b"a",
                extra: &[],
                packed: &bytes,
                size: data.len(),
                crc: crc16(&data),
            };
            let snapshot = open_bytes(&folder, &archive(&[member.member()])).unwrap();
            let entry = &snapshot.entries[0];
            assert_eq!(entry.container.codec.as_deref(), Some(codec), "{os}");
            // The second time the method is known.
            for _ in 0..2 {
                assert!(copied(&snapshot, 0).unwrap() == data, "{bits} {os}");
            }

            let damaged = Packed {
                crc: member.crc ^ 1,
                ..member
            };
            let snapshot = open_bytes(&folder, &archive(&[damaged.member()])).unwrap();
            is_damage(&copied(&snapshot, 0), "");
        }
    }
}

#[test]
fn a_method_that_is_not_read_is_named_and_leaves_the_other_files() {
    let folder = Folder::new();
    let known = |name: &str| {
        let mut bytes = std::fs::read(lhasa(name)).unwrap();
        // Without the zero that ends the archive.
        assert_eq!(bytes.pop(), Some(0));
        bytes
    };
    let made_up = |method: &[u8; 5]| packed(method, b"other", b"abc", b"123456789");
    for (method, member) in [
        ("-lh2-", known("lh2.lzh")),
        ("-lh3-", known("lh3.lzh")),
        ("-lh9-", made_up(b"-lh9-")),
        ("-lhe-", made_up(b"-lhe-")),
        ("-pm3-", made_up(b"-pm3-")),
    ] {
        let good = packed(b"-lh0-", b"good", b"123456789", b"123456789");
        let snapshot =
            open_bytes(&folder, &archive(&[good.clone(), member.clone(), good])).unwrap();
        assert_eq!(snapshot.entries.len(), 3, "{method}");
        let entry = &snapshot.entries[1];
        assert_eq!(entry.container.codec.as_deref(), Some(&method[1..4]));
        assert_eq!(entry.warnings.len(), 1, "{method}");
        assert!(entry.warnings[0].contains(method), "{:?}", entry.warnings);
        assert_eq!(
            snapshot.session.extraction_skip(1),
            Some(SkipReason::NotRead)
        );
        for id in [0, 2] {
            assert_eq!(copied(&snapshot, id).unwrap(), b"123456789");
            assert_eq!(snapshot.session.extraction_skip(id), None);
        }
        for error in [
            copied(&snapshot, 1).unwrap_err(),
            crate::archive::registry::preview_entry(
                &snapshot,
                1,
                &ArchiveLimits::default(),
                &CancellationToken::new(),
            )
            .unwrap_err(),
        ] {
            assert!(
                matches!(&error, ArchiveError::Unsupported(text) if text.contains(method)),
                "{error}"
            );
        }
        let methods = detail(&snapshot, None, "Methods").unwrap();
        assert!(
            methods.contains(&format!("{method} (not read)")),
            "{methods}"
        );

        // Alone in an archive it is still an archive with a file.
        let alone = open_bytes(&folder, &archive(&[member])).unwrap();
        assert_eq!(alone.entries.len(), 1, "{method}");
    }
}

#[test]
fn only_a_header_with_a_matching_checksum_claims_a_pmarc_file() {
    let header = std::fs::read(lhasa("comment.pma")).unwrap();
    assert!(recognizes(&header));
    let mut wrong = header.clone();
    wrong[1] ^= 1;
    assert!(!recognizes(&wrong));
    // The prefix ends before the header does.
    assert!(!recognizes(&header[..30]));
    // Text that has the five bytes in the right place.
    assert!(!recognizes(b"A -pm2- is a method of PMarc for CP/M."));
    assert!(!recognizes(b"A -lh9- is a method that nothing knows."));
    assert!(!recognizes(b"A -lh5- is a method of LHA."));
    for level in 2..=3 {
        let mut other = header.clone();
        other[20] = level;
        assert!(!recognizes(&other), "{level}");
    }
    // A header of level 2 has its checksum in an extended header.
    let level2 = std::fs::read(lhasa("amiga-level2.lzh")).unwrap();
    assert!(recognizes(&level2));
    for at in 7..usize::from(level2[0]) {
        let mut wrong = level2.clone();
        wrong[at] ^= 1;
        assert!(!recognizes(&wrong), "{at}");
        assert!(!recognizes(&level2[..at]), "{at}");
    }
    for name in ["pm0.pma", "pm1.pma", "pm2.pma", "lzs.lzs", "lz5.lzs"] {
        assert!(recognizes(&std::fs::read(lhasa(name)).unwrap()), "{name}");
    }
}

#[test]
fn comments_are_shown_with_their_encoding() {
    let shown = |snapshot: &ArchiveSnapshot| {
        let shown = snapshot.session.metadata_properties(Some(0));
        (shown.decoded_comment, shown.comment_encoding)
    };
    assert_eq!(
        shown(&open("comment.pma")),
        (
            Some("This is a comment attached to the file hello.txt.".into()),
            Some("ascii")
        )
    );
    let amiga = open("amiga-comment.lzh");
    assert_eq!(amiga.entries[0].name.shown(), "metadata.txt");
    assert_eq!(
        shown(&amiga),
        (Some("This is a comment on the file.".into()), Some("ascii"))
    );
    assert_eq!(shown(&open("lh1.lzh")), (None, None));

    // A comment has the encoding of the name, or none when that does not fit.
    let folder = Folder::new();
    for (os, text, wanted) in [
        (
            b'w',
            b"\x8a\xbf\x8e\x9a".as_slice(),
            (Some("漢字".into()), Some("shift-jis")),
        ),
        // The provisional encoding, as for a name.
        (
            b'U',
            b"\xff\xfe".as_slice(),
            (Some("\u{a0}\u{25a0}".into()), Some("cp437")),
        ),
        (b'w', b"\xff\xfe".as_slice(), (None, None)),
    ] {
        let extra = [&[0x3f], text, &[0, 0]].concat();
        let bytes = stored(1, os, b"a", &extra);
        let snapshot = open_bytes(&folder, &bytes).unwrap();
        assert_eq!(shown(&snapshot), wanted);
        assert!(!snapshot.entries[0].raw_comment_hex.is_empty());
    }
}

#[test]
fn a_folder_that_an_amiga_program_stored_as_an_empty_file_is_a_folder() {
    let snapshot = open("amiga-folder.lzh");
    let folders: Vec<_> = snapshot
        .entries
        .iter()
        .filter(|entry| entry.is_directory)
        .map(|entry| entry.name.shown())
        .collect();
    assert_eq!(folders, ["MainDir/02_EmptyDir/"]);
}

#[test]
fn damaged_and_dishonest_members_are_errors() {
    let folder = Folder::new();
    let refused = |bytes: &[u8], what: &str| {
        let result = open_bytes(&folder, bytes).and_then(|snapshot| copied(&snapshot, 0));
        assert!(
            matches!(result, Err(ArchiveError::InvalidArchive(_))),
            "{what}: {:?}",
            result.map(|bytes| bytes.len())
        );
    };
    refused(&std::fs::read(lhasa("damaged.pma")).unwrap(), "damaged.pma");

    let data: Vec<u8> = (0..2000_u32).map(|n| (n * 7) as u8).collect();
    let (lh5, lh5_data) = runs(4, &[(b'a', 700)]);
    for (method, bytes, data) in [
        (b"-lh0-", data.clone(), &data),
        (b"-lz4-", data.clone(), &data),
        (b"-pm0-", data.clone(), &data),
        (b"-lzs-", literals(b"-lzs-", &data), &data),
        (b"-lz5-", literals(b"-lz5-", &data), &data),
        (b"-lh5-", lh5, &lh5_data),
    ] {
        let name = String::from_utf8_lossy(method).into_owned();
        let member = Packed {
            method,
            level: 0,
            os: 0,
            name: b"a",
            extra: &[],
            packed: &bytes,
            size: data.len(),
            crc: crc16(data),
        };
        let good = archive(&[member.member()]);
        assert_eq!(
            copied(&open_bytes(&folder, &good).unwrap(), 0).unwrap(),
            *data
        );
        refused(&good[..good.len() - 10], &format!("{name} cut off"));
        let mut long = archive(&[Packed {
            size: 0xffff_fff0,
            ..member
        }
        .member()]);
        refused(&long, &format!("{name} with a large size"));
        // The packed length of the header reaches far past the end.
        long[7..11].copy_from_slice(&0xffff_fff0_u32.to_le_bytes());
        let end = usize::from(long[0]) + 2;
        long[1] = long[2..end].iter().fold(0, |sum, b| sum.wrapping_add(*b));
        refused(&long, &format!("{name} with a large packed size"));
    }

    // PMarc 1 gets zeros after the end of its data. A header that asks for
    // gigabytes of them does not get them.
    let started = Instant::now();
    let mut pm1 = std::fs::read(lhasa("pm1.pma")).unwrap();
    pm1[11..15].copy_from_slice(&0xffff_fff0_u32.to_le_bytes());
    let end = usize::from(pm1[0]) + 2;
    pm1[1] = pm1[2..end].iter().fold(0, |sum, b| sum.wrapping_add(*b));
    refused(&pm1, "-pm1- with a large size");
    assert!(started.elapsed() < Duration::from_secs(20));
}

/// Change single bytes of every method's archive. The reader may refuse the
/// result or read it, but it comes back, without a panic and within the
/// limits.
#[test]
fn changed_bytes_never_panic_or_hang() {
    let folder = Folder::new();
    let path = folder.path().join("changed.lzh");
    let started = Instant::now();
    let limits = ArchiveLimits {
        max_read_bytes: 1 << 20,
        ..ArchiveLimits::default()
    };
    let mut opened = 0;
    for name in [
        "lh1.lzh",
        "lh4.lzh",
        "lhx.lzh",
        "lzs.lzs",
        "lz5.lzs",
        "lhark.lzh",
        "pm1.pma",
        "pm2.pma",
        "damaged.pma",
        "comment.pma",
        "maclha-level1.lzh",
        "amiga-comment.lzh",
    ] {
        let original = std::fs::read(lhasa(name)).unwrap();
        let header = usize::from(original[0]) + 2;
        // The trees are at the start of the data, so change more there.
        let near = (0..original.len().min(header + 40)).flat_map(|at| [(at, 0xff), (at, 0)]);
        let step = original.len() / 40 + 1;
        let far = (0..original.len()).step_by(step);
        for (at, value) in near.chain(far.map(|at| (at, original[at] ^ 0x10))) {
            let mut changed = original.clone();
            changed[at] = value;
            if original[20] <= 1 && at < header && at != 1 {
                // The checksum would hide what the fields do. A size of
                // gigabytes has a test of its own.
                let end = (usize::from(changed[0]) + 2).min(changed.len());
                changed[13] = changed[13].min(1);
                changed[14] = 0;
                changed[1] = changed[2.min(end)..end]
                    .iter()
                    .fold(0, |sum, b| sum.wrapping_add(*b));
            }
            std::fs::write(&path, &changed).unwrap();
            let Ok(snapshot) = builtin_registry().open(
                &path,
                &FilenamePolicy::default(),
                &limits,
                &CancellationToken::new(),
            ) else {
                continue;
            };
            opened += 1;
            for entry in &snapshot.entries {
                if let Ok(bytes) = copied(&snapshot, entry.id) {
                    assert_eq!(bytes.len() as u64, entry.size, "{name} at {at}");
                }
            }
        }
    }
    assert!(opened > 20, "{opened}");
    assert!(started.elapsed() < Duration::from_secs(120));
}

/// Files of 600 KB in one member each, most of them from a few bytes.
fn large_members() -> Vec<(&'static str, Vec<u8>)> {
    let blocks: Vec<(u8, u16)> = (0..10).map(|n| (b'a' + n, 60_000)).collect();
    let mut members = Vec::new();
    for (method, codec, bits) in [
        (b"-lh4-", "lh4", 4),
        (b"-lh5-", "lh5", 4),
        (b"-lh6-", "lh6", 5),
        (b"-lh7-", "lh7", 5),
        (b"-lhx-", "lhx", 5),
        (b"-lh7-", "lhark", 6),
    ] {
        let (bytes, data) = runs(bits, &blocks);
        members.push((codec, packed(method, b"a", &bytes, &data)));
    }
    let data: Vec<u8> = (0..600_000_u32).map(|n| (n / 3) as u8).collect();
    for (method, codec) in [(b"-lzs-", "lzs"), (b"-lz5-", "lz5")] {
        members.push((codec, packed(method, b"a", &literals(method, &data), &data)));
    }
    members.push(("pm0", packed(b"-pm0-", b"a", &data, &data)));
    members
}

#[test]
fn a_canceled_read_stops_inside_one_file() {
    let folder = Folder::new();
    let policy = FilenamePolicy::default();
    for (codec, member) in large_members() {
        let snapshot = open_bytes(&folder, &archive(&[member])).unwrap();
        // A header without the mark of LHARK names the other method.
        let listed = if codec == "lhark" { "lh7" } else { codec };
        assert_eq!(snapshot.entries[0].container.codec.as_deref(), Some(listed));
        assert_eq!(copied(&snapshot, 0).unwrap().len(), 600_000);
        let cancel = CancellationToken::new();
        let mut stream = snapshot
            .session
            .begin_stream(&policy, &StreamLimits::default(), &cancel)
            .unwrap();
        let mut written = 0;
        let result = stream.copy_entry(0, &mut std::io::sink(), &mut |progress| {
            written = progress.entry_bytes_written;
            if written > 100_000 {
                cancel.cancel();
            }
        });
        assert!(
            matches!(result, Err(ArchiveError::Cancelled)),
            "{codec}: {result:?}"
        );
        assert!(written < 200_000, "{codec}: {written}");
    }
}

#[test]
fn the_window_of_each_method_counts_against_the_memory_limit() {
    let read_with = |name: &str, bytes| {
        let limits = StreamLimits {
            decoder_memory: DecoderMemory::Background(bytes),
            ..StreamLimits::user_started()
        };
        let snapshot = open(name);
        let policy = FilenamePolicy::default();
        let mut stream = snapshot
            .session
            .begin_stream(&policy, &limits, &CancellationToken::new())
            .unwrap();
        let file = snapshot.entries.iter().find(|entry| !entry.is_directory);
        stream.copy_entry(file.unwrap().id, &mut std::io::sink(), &mut |_| {})
    };
    for (name, kib) in [
        ("lzs.lzs", 2),
        ("lh1.lzh", 4),
        ("lz5.lzs", 4),
        ("lh4.lzh", 8),
        ("pm2.pma", 8),
        ("pm1.pma", 16),
        ("lhark.lzh", 64),
        ("lhx.lzh", 512),
    ] {
        let window = kib << 10;
        assert!(read_with(name, window).is_ok(), "{name}");
        let error = read_with(name, window - 1).unwrap_err();
        assert!(
            matches!(error, ArchiveError::MemoryNeeded { needed, .. } if needed == window),
            "{name}: {error:?}"
        );
    }
    // The list needs none, except for the start of a file that MacLHA may
    // have packed.
    let open_with = |name: &str, bytes| {
        builtin_registry().open(
            &lhasa(name),
            &FilenamePolicy::default(),
            &ArchiveLimits {
                decoder_memory: DecoderMemory::Background(bytes),
                ..ArchiveLimits::default()
            },
            &CancellationToken::new(),
        )
    };
    assert!(open_with("lhx.lzh", 0).is_ok());
    assert!(open_with("lh2.lzh", 0).is_ok());
    assert!(matches!(
        open_with("maclha-level0.lzh", 0),
        Err(ArchiveError::MemoryNeeded { .. })
    ));
}

#[test]
fn names_that_leave_the_folder_reach_the_placement_rules() {
    let snapshot = open("parent-path.lzh");
    let names: Vec<_> = snapshot
        .entries
        .iter()
        .map(|entry| entry.name.shown())
        .collect();
    assert_eq!(names, ["../evil1.txt", "foo/../../evil2.txt"]);
}
