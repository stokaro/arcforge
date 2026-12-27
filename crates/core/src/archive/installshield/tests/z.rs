//! Archives of InstallShield 3 itself, and archives built here.

use std::io;

use super::super::{IMPLODE, PROVIDER, STORED, Z, dcl};
use super::{direct, fixture, holds_what_is_recorded};
use crate::archive::members::CHUNK;
use crate::archive::members::test_support::{
    Folder, cancel_inside, change_bytes, copy, detail, entry, extract_refusal, names, open_with,
    opened, read, refused, refused_after, test,
};
use crate::archive::members::window::WINDOW;
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{open_archive_for_preview, preview_entry};
use crate::archive::{
    ArchiveCapability, ArchiveError, ArchiveLimits, CancellationToken, DecoderMemory, EntryKind,
    FilenameChoice, FilenameEncoding, FilenamePolicy, OpenProgressSink, StreamLimits, TestOutcome,
    UnsupportedLayout,
};

const HEADER: usize = 255;

/// A file of an archive, with the fields a test changes.
#[derive(Clone)]
struct File<'a> {
    name: &'a [u8],
    data: &'a [u8],
    size: u32,
    packed: u32,
    /// Added to where the data is.
    moved: u32,
    attributes: u32,
    flags: u8,
    /// The volumes the file ends and starts in, and whether it is split.
    volumes: (u8, u8, u8),
}

impl<'a> File<'a> {
    fn stored(name: &'a [u8], data: &'a [u8]) -> Self {
        Self {
            flags: 0x10,
            ..Self::packed(name, data, data.len())
        }
    }

    fn packed(name: &'a [u8], data: &'a [u8], size: usize) -> Self {
        Self {
            name,
            data,
            size: u32::try_from(size).unwrap(),
            packed: u32::try_from(data.len()).unwrap(),
            moved: 0,
            attributes: 0x20,
            flags: 0,
            volumes: (0, 0, 0),
        }
    }
}

fn archive(folders: &[(&[u8], &[File])]) -> Vec<u8> {
    let mut bytes = vec![0; HEADER];
    let mut directories = Vec::new();
    let mut records = Vec::new();
    let mut count = 0_u16;
    for (number, (folder, files)) in folders.iter().enumerate() {
        directories.extend((files.len() as u16).to_le_bytes());
        directories.extend((folder.len() as u16 + 11).to_le_bytes());
        directories.extend((folder.len() as u16).to_le_bytes());
        directories.extend_from_slice(folder);
        directories.extend([0; 5]);
        for file in *files {
            let (end, split, start) = file.volumes;
            records.push(end);
            records.extend((number as u16).to_le_bytes());
            records.extend(file.size.to_le_bytes());
            records.extend(file.packed.to_le_bytes());
            let at = (bytes.len() as u32).wrapping_add(file.moved);
            records.extend(at.to_le_bytes());
            // 24 December 2026, 13:14:16, the date first.
            records.extend(0x69c8_5d98_u32.to_le_bytes());
            records.extend(file.attributes.to_le_bytes());
            records.extend((file.name.len() as u16 + 43).to_le_bytes());
            records.extend([file.flags, split, 0, start, file.name.len() as u8]);
            records.extend_from_slice(file.name);
            records.extend([0; 13]);
            bytes.extend_from_slice(file.data);
            count += 1;
        }
    }
    let table = bytes.len() as u32;
    bytes.extend(directories);
    bytes.extend(records);
    let end = bytes.len() as u32;
    bytes[..8].copy_from_slice(b"\x13\x5d\x65\x8c\x3a\x01\x02\x00");
    bytes[12..14].copy_from_slice(&count.to_le_bytes());
    bytes[14..18].copy_from_slice(&0x69c8_5d98_u32.to_le_bytes());
    bytes[18..22].copy_from_slice(&end.to_le_bytes());
    bytes[41..45].copy_from_slice(&table.to_le_bytes());
    bytes[49..51].copy_from_slice(&(folders.len() as u16).to_le_bytes());
    bytes
}

fn one(file: File) -> Vec<u8> {
    archive(&[(b"", &[file])])
}

/// Least significant bit first, as the PKWARE library packs its codes.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    used: u32,
}

impl Bits {
    fn put(&mut self, count: u32, value: u32) -> &mut Self {
        for shift in 0..count {
            if self.used.is_multiple_of(8) {
                self.bytes.push(0);
            }
            *self.bytes.last_mut().unwrap() |= ((value >> shift & 1) as u8) << (self.used % 8);
            self.used += 1;
        }
        self
    }

    /// The two bytes of a stream with plain literals and a window of 1 KiB.
    fn stream() -> Self {
        let mut bits = Self::default();
        bits.put(8, 0).put(8, 4);
        bits
    }

    fn literal(&mut self, byte: u8) -> &mut Self {
        self.put(1, 0).put(8, u32::from(byte))
    }

    /// 264 to 518 bytes from `distance` back, at most 16.
    fn long_copy(&mut self, length: u32, distance: u32) -> &mut Self {
        self.put(1, 1).put(7, 0).put(8, length - 264);
        self.put(2, 0b11).put(4, distance - 1)
    }

    fn end(&mut self) -> Vec<u8> {
        self.put(1, 1).put(7, 0).put(8, 0xff);
        std::mem::take(&mut self.bytes)
    }
}

/// `count` letters A, in 22 bits for each 518 of them.
fn letters(count: usize) -> Vec<u8> {
    let mut bits = Bits::stream();
    let copies = (count - 1) / 518;
    for _ in 0..count - copies * 518 {
        bits.literal(b'A');
    }
    for _ in 0..copies {
        bits.long_copy(518, 1);
    }
    bits.end()
}

/// What the decoder gives for `packed`, called without an archive.
fn exploded(packed: &[u8], size: u64) -> Result<Vec<u8>, ArchiveError> {
    let folder = Folder::new();
    let path = folder.write("data", packed);
    let file = std::fs::File::open(&path).unwrap();
    let source = crate::archive::source::HostFile::from_open(path, file, None, true)?;
    let mut reader = BudgetReader::over_source(
        std::sync::Arc::new(source),
        None,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    );
    let mut output = Vec::new();
    dcl::explode(&mut reader, packed.len() as u64, size, &mut |bytes| {
        output.extend_from_slice(bytes);
        Ok(())
    })?;
    Ok(output)
}

fn invalid_archive(error: &ArchiveError) -> bool {
    matches!(error, ArchiveError::InvalidArchive(_))
}

#[test]
fn installshield_3_archives_hold_what_was_packed() {
    for (name, codec) in [
        ("demo.z", IMPLODE),
        ("medium.Z", IMPLODE),
        ("stored.Z", STORED),
    ] {
        let snapshot = direct(name);
        assert_eq!(snapshot.capabilities.format.id, Z, "{name}");
        assert_eq!(snapshot.capabilities.provider, PROVIDER, "{name}");
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
        holds_what_is_recorded(&snapshot, name);
        for entry in &snapshot.entries {
            assert_eq!(entry.container.codec.as_deref(), Some(codec), "{name}");
            assert_eq!(entry.kind, EntryKind::File);
            assert_eq!(entry.modified_time.utc_seconds, None);
            assert!(entry.modified_time.dos_seconds.is_some());
            assert_eq!(
                detail(&snapshot, Some(entry.id), "Attributes").as_deref(),
                Some("archive")
            );
        }
    }
    let demo = direct("demo.z");
    assert_eq!(
        entry(&demo, "subdir/test.txt").modified.as_deref(),
        Some("2020-08-20 20:17:24")
    );
    assert_eq!(
        detail(&demo, None, "Created").as_deref(),
        Some("2020-08-20 20:18:24")
    );
}

/// The format has nothing to check the data with, so a test that finds no
/// problem does not call it verified.
#[test]
fn installshield_3_test_says_that_there_is_no_checksum() {
    let snapshot = direct("medium.Z");
    let report = test(&snapshot);
    assert!(
        matches!(report.outcome, TestOutcome::Unverified),
        "{report:?}"
    );
    assert_eq!((report.damaged, report.unverified), (0, 3), "{report:?}");
    assert!(
        snapshot.session.checks()[0].contains("no checksum"),
        "{:?}",
        snapshot.session.checks()
    );
}

/// The first bytes decide, not the extension that both formats have.
#[test]
fn installshield_3_is_no_unix_compress_file() {
    let folder = Folder::new();
    let ours = folder.write("setup.Z", &one(File::stored(b"A", b"a")));
    let snapshot = open_with(&ours, &ArchiveLimits::default()).unwrap();
    assert_eq!(snapshot.capabilities.format.id, Z);
    // The letter a and a line end, as `compress` writes them.
    let theirs = folder.write("text.Z", b"\x1f\x9d\x90\x61\x14\x00");
    let snapshot = open_with(&theirs, &ArchiveLimits::default()).unwrap();
    assert_eq!(snapshot.capabilities.format.id, "compress");
    assert_eq!(read(&snapshot, 0).unwrap(), b"a\n");
}

#[test]
fn installshield_3_folders_attributes_and_names() {
    // "Привет" in CP866.
    let name = b"\x8f\xe0\xa8\xa2\xa5\xe2";
    let hidden = File {
        attributes: 0x07,
        ..File::stored(name, b"1")
    };
    let (_folder, snapshot) = opened(&archive(&[
        (b"", &[File::stored(b"READ.ME", b"read")]),
        (b"EMPTY", &[]),
        (b"A\\B", &[hidden]),
    ]));
    assert_eq!(snapshot.entries.len(), 3);
    assert_eq!(names(&snapshot)[..2], ["READ.ME", "EMPTY/"]);
    assert_eq!(snapshot.entries[1].kind, EntryKind::Directory);
    let plain = &snapshot.entries[0];
    assert_eq!(plain.modified.as_deref(), Some("2026-12-24 13:14:16"));
    assert_eq!(
        detail(&snapshot, Some(2), "Attributes").as_deref(),
        Some("read-only, hidden, system")
    );
    assert_eq!(detail(&snapshot, None, "Folders").as_deref(), Some("3"));
    assert!(
        snapshot
            .capabilities
            .supports(ArchiveCapability::ReinterpretNames)
    );
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::Cp866),
            ..FilenameChoice::default()
        },
        ..FilenamePolicy::default()
    };
    let entries = snapshot
        .session
        .reinterpret(
            &policy,
            &CancellationToken::new(),
            &OpenProgressSink::default(),
        )
        .unwrap();
    assert_eq!(entries[2].name.shown(), "A/B/Привет");
}

#[test]
fn installshield_3_volumes_are_refused_by_name() {
    let refusal = ArchiveError::UnsupportedLayout(UnsupportedLayout::InstallShieldVolume);
    let whole = one(File::stored(b"A", b"a"));
    // The mark of an archive on several disks, how many there are, which
    // only the first volume says, and which one this is.
    for (volumes, volume) in [(2, 1), (0, 2), (0, 0)] {
        let mut bytes = whole.clone();
        bytes[10] = 1;
        bytes[30] = volumes;
        bytes[31] = volume;
        assert_eq!(refused(&bytes), refusal, "{volumes} {volume}");
    }
    // Setup of Apache 1.3.6 has an archive that says it is 1 of 1.
    let mut single = whole;
    single[10] = 1;
    single[30] = 1;
    single[31] = 1;
    assert_eq!(names(&opened(&single).1), ["A"]);
    // A set can also be told by a file alone.
    for volumes in [(2, 0, 0), (1, 1, 1), (0, 0, 2)] {
        let file = File {
            volumes,
            ..File::stored(b"A", b"a")
        };
        assert_eq!(refused(&one(file)), refusal, "{volumes:?}");
    }
}

#[test]
fn installshield_3_dangerous_names_are_not_extracted() {
    for (folder, name) in [
        (b"".as_slice(), b"..\\EVIL".as_slice()),
        (b"A\\..\\..", b"EVIL"),
        (b"", b"\\EVIL"),
        (b"C:", b"EVIL"),
        (b"A", b"../../EVIL"),
    ] {
        let (_folder, snapshot) = opened(&archive(&[(folder, &[File::stored(name, b"1")])]));
        // The file can still be read.
        assert_eq!(read(&snapshot, 0).unwrap(), b"1");
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{name:?}: {error:?}"
        );
    }
}

#[test]
fn installshield_3_offsets_and_lengths_past_the_end() {
    let good = one(File::stored(b"GOOD", b"good"));
    let table = u32::from_le_bytes(good[41..45].try_into().unwrap()) as usize;
    let changed = |at: usize, bytes: &[u8]| {
        let mut copy = good.clone();
        copy[at..at + bytes.len()].copy_from_slice(bytes);
        copy
    };
    let long = u32::MAX.to_le_bytes();
    for (what, bytes) in [
        ("cut in the header", good[..200].to_vec()),
        ("cut in the table", good[..good.len() - 1].to_vec()),
        ("the archive size", changed(18, &long)),
        ("the table offset", changed(41, &long)),
        (
            "the table in the header",
            changed(41, &10_u32.to_le_bytes()),
        ),
        ("more folders than records", changed(49, &[0xff, 0xff])),
        (
            "the length of a folder record",
            changed(table + 2, &[0xff, 0xff]),
        ),
        ("a short folder record", changed(table + 2, &[2, 0])),
        (
            "the length of a folder name",
            changed(table + 4, &[0xff, 0xff]),
        ),
    ] {
        let error = refused(&bytes);
        assert!(invalid_archive(&error), "{what}: {error:?}");
    }
    // A damaged record of a file ends the list. What was listed is read.
    let two = [File::stored(b"GOOD", b"good"), File::stored(b"BAD", b"bad")];
    let both = archive(&[(b"", &two)]);
    let table = u32::from_le_bytes(both[41..45].try_into().unwrap()) as usize;
    let second = table + 11 + 47;
    for (at, value) in [
        (second + 23, [0xff, 0xff]),
        (second + 23, [3, 0]),
        (second + 28, [0, 0xff]),
    ] {
        let mut bytes = both.clone();
        bytes[at..at + 2].copy_from_slice(&value);
        let (_folder, snapshot) = opened(&bytes);
        assert_eq!(names(&snapshot), ["GOOD"]);
        assert_eq!(read(&snapshot, 0).unwrap(), b"good");
        assert!(snapshot.warnings[0].contains("nothing after it is listed"));
        assert!(matches!(test(&snapshot).outcome, TestOutcome::Damaged));
    }
    // The two counts of the files do not agree.
    let mut bytes = both.clone();
    bytes[12] = 9;
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(names(&snapshot), ["GOOD", "BAD"]);
    assert!(snapshot.warnings[0].contains("counts 9 files"));
    // Bytes after the archive are named and no damage.
    let mut bytes = both;
    bytes.extend_from_slice(b"more");
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(snapshot.session.damage(), None);
    assert!(snapshot.warnings[0].contains("4 bytes after the archive"));
}

#[test]
fn installshield_3_data_must_lie_in_the_archive_and_match_its_size() {
    let packed = letters(1000);
    let files = [
        File {
            moved: 0x7fff_ffff,
            ..File::stored(b"FAR", b"data")
        },
        File {
            packed: u32::MAX,
            size: u32::MAX,
            ..File::stored(b"LONG", b"data")
        },
        File {
            size: 5,
            ..File::stored(b"TWO SIZES", b"data")
        },
        File::packed(b"SHORTER", &packed, 999),
        File::packed(b"LONGER", &packed, 1001),
        File::packed(b"HUGE", &packed, u32::MAX as usize),
        File::packed(b"CUT", &packed[..packed.len() - 2], 1000),
        File::packed(b"NO STREAM", b"\x02\x04\0\0", 4),
        File::packed(b"GOOD", &packed, 1000),
    ];
    let (_folder, snapshot) = opened(&archive(&[(b"", &files)]));
    for id in 0..8 {
        let error = copy(
            &snapshot,
            id,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut io::sink(),
        )
        .unwrap_err();
        assert!(invalid_archive(&error), "{id}: {error:?}");
    }
    assert_eq!(read(&snapshot, 8).unwrap(), vec![b'A'; 1000]);
    let report = test(&snapshot);
    assert_eq!((report.damaged, report.unverified), (8, 1), "{report:?}");
}

#[test]
fn installshield_3_limits_stop_the_list_and_the_output() {
    let path = fixture("medium.Z");
    for limits in [
        ArchiveLimits {
            max_entries: 1,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_read_bytes: 24,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 30,
            ..ArchiveLimits::default()
        },
    ] {
        let error = open_with(&path, &limits).unwrap_err();
        assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    }
    let snapshot = direct("medium.Z");
    let license = entry(&snapshot, "Text/APACHE-LICENSE-2.0.txt").id;
    for limits in [
        StreamLimits {
            max_entry_bytes: 11_357,
            ..StreamLimits::user_started()
        },
        StreamLimits {
            max_total_bytes: 11_357,
            ..StreamLimits::user_started()
        },
    ] {
        let mut output = Vec::new();
        let cancel = CancellationToken::new();
        let error = copy(&snapshot, license, &limits, &cancel, &mut output).unwrap_err();
        assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
        assert!(output.len() <= 11_357);
    }
}

#[test]
fn installshield_3_a_small_file_that_unpacks_to_much_respects_the_limits() {
    const SIZE: usize = 8 << 20;
    let packed = letters(SIZE);
    assert!(packed.len() < SIZE / 180);
    let bytes = one(File::packed(b"BOMB", &packed, SIZE));
    let (_folder, snapshot) = opened(&bytes);
    let limits = ArchiveLimits {
        max_preview_bytes: 1 << 20,
        ..ArchiveLimits::default()
    };
    let error = preview_entry(&snapshot, 0, &limits, &CancellationToken::new()).unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    // The decoder says what it needs before it starts.
    let limits = ArchiveLimits {
        max_preview_bytes: SIZE as u64,
        decoder_memory: DecoderMemory::Background(16 * 1024),
        ..ArchiveLimits::default()
    };
    let policy = FilenamePolicy::default();
    assert!(matches!(
        snapshot
            .session
            .preview(0, &policy, &limits, &CancellationToken::new()),
        Err(ArchiveError::MemoryNeeded { .. })
    ));
    let needed = snapshot.session.copy_workspace(0).unwrap();
    assert!(needed <= (WINDOW + 2 * CHUNK) as u64, "{needed}");
}

#[test]
fn installshield_3_cancel_stops_inside_one_file() {
    const SIZE: usize = 32 << 20;
    let plain = vec![b'A'; SIZE];
    let packed = letters(SIZE);
    for file in [
        File::stored(b"STORED", &plain),
        File::packed(b"PACKED", &packed, SIZE),
    ] {
        let (_folder, snapshot) = opened(&one(file));
        cancel_inside(&snapshot, 0, 1 << 20);
    }
}

#[test]
fn installshield_3_opens_without_a_private_copy_for_a_preview() {
    let snapshot = open_archive_for_preview(
        &fixture("medium.Z"),
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(snapshot.capabilities.provider, PROVIDER);
}

/// The example of the format's description, as corrected in blast.c.
#[test]
fn dcl_the_known_example_decodes() {
    let packed = [0x00, 0x04, 0x82, 0x24, 0x25, 0x8f, 0x80, 0x7f];
    assert_eq!(exploded(&packed, 13).unwrap(), b"AIAIAIAIAIAIA");
    for size in [12, 14] {
        assert!(invalid_archive(&exploded(&packed, size).unwrap_err()));
    }
    for cut in 0..packed.len() - 1 {
        assert!(invalid_archive(&exploded(&packed[..cut], 13).unwrap_err()));
    }
}

/// Every run of bits is the start of exactly one code, so that no data can
/// stop the decoder without using bits.
#[test]
fn dcl_the_codes_leave_no_gap() {
    dcl::check_tables();
}

#[test]
fn dcl_copies_reach_back_and_not_before_the_start() {
    let packed = Bits::stream()
        .literal(b'a')
        .literal(b'b')
        .long_copy(264, 2)
        .end();
    let plain: Vec<u8> = b"ab".iter().copied().cycle().take(266).collect();
    assert_eq!(exploded(&packed, 266).unwrap(), plain);
    let packed = Bits::stream().literal(b'a').long_copy(264, 2).end();
    let error = exploded(&packed, 265).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::InvalidArchive(text) if text.contains("before its start")),
        "{error:?}"
    );
    // An empty file is an end and nothing else.
    assert_eq!(exploded(&Bits::stream().end(), 0).unwrap(), b"");
}

/// The fixtures with single bytes changed: the header and the table, and a
/// sample of the data.
#[test]
fn installshield_3_changed_bytes_never_panic_or_hang() {
    let mut opened = 0;
    for name in ["demo.z", "medium.Z", "stored.Z"] {
        let original = std::fs::read(fixture(name)).unwrap();
        let table = u32::from_le_bytes(original[41..45].try_into().unwrap()) as usize;
        let positions = (0..original.len()).filter(|at| *at < 64 || *at >= table || at % 101 == 0);
        opened += change_bytes(&original, positions);
    }
    assert!(opened > 100, "only {opened} copies opened");
}

/// The table is at the end, so a file that was cut has none.
#[test]
fn installshield_3_a_cut_file_is_damaged_at_every_length() {
    let original = std::fs::read(fixture("demo.z")).unwrap();
    for length in 8..original.len() {
        let (error, used) = refused_after(&original[..length]);
        assert!(invalid_archive(&error), "{length}: {error:?}");
        // The work and not the time, as the machine of the test can be busy.
        assert!(
            used.read_bytes.max(used.decoded_bytes) < 1 << 20,
            "{length}: {used:?}"
        );
    }
}
