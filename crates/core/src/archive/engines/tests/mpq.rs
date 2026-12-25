//! MPQ.

use std::io::Write as _;

use flate2::{Compression, write::ZlibEncoder};
use md5::{Digest as _, Md5};

use super::*;
use crate::archive::engines::mpq::crypt::{Cipher, Purpose, encrypt, hash};
use crate::archive::installers::tests::program;
use crate::archive::members::test_support::copy;
use crate::archive::{
    ExtractionLimits, ExtractionSelection, ExtractionStatus, SkipReason, StreamLimits,
    extract_archive,
};

const EXISTS: u32 = 0x8000_0000;
const COMPRESSED: u32 = 0x200;
const ENCRYPTED: u32 = 0x1_0000;
const SINGLE_UNIT: u32 = 0x100_0000;
const SECTOR_CHECKSUMS: u32 = 0x400_0000;
/// The offset of the archive in a map of Warcraft III.
const MAP: usize = 512;

/// A file of an archive that is built here, stored as it is unless `packed`
/// has other bytes for it.
#[derive(Clone)]
struct File {
    name: &'static [u8],
    data: Vec<u8>,
    packed: Option<Vec<u8>>,
    flags: u32,
    language: u16,
}

fn file(name: &'static [u8], data: &[u8]) -> File {
    File {
        name,
        data: data.to_vec(),
        packed: None,
        flags: EXISTS,
        language: 0,
    }
}

/// A file in one unit with the methods `codec`, whose data is already packed.
fn unit(name: &'static [u8], size: usize, codec: u8, packed: &[u8]) -> File {
    File {
        data: vec![0; size],
        packed: Some([&[codec], packed].concat()),
        flags: EXISTS | COMPRESSED | SINGLE_UNIT,
        ..file(name, b"")
    }
}

fn zlib(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

/// An archive of version 1 with sectors of 512 bytes. Its hash table is
/// after the files, and the block table is last.
fn mpq(files: &[File]) -> Vec<u8> {
    let mut bytes = vec![0; 32];
    let (mut hashes, mut blocks) = (Vec::new(), Vec::new());
    for (index, file) in files.iter().enumerate() {
        let packed = file.packed.as_ref().unwrap_or(&file.data);
        for word in [
            hash(file.name, Purpose::NameA),
            hash(file.name, Purpose::NameB),
            file.language.into(),
            index as u32,
        ] {
            hashes.extend(word.to_le_bytes());
        }
        for word in [
            bytes.len(),
            packed.len(),
            file.data.len(),
            file.flags as usize,
        ] {
            blocks.extend((word as u32).to_le_bytes());
        }
        bytes.extend(packed);
    }
    // A free row, as every real table has.
    hashes.extend([0xff; 16]);
    let (hash_at, block_at) = (bytes.len(), bytes.len() + hashes.len());
    for (table, name) in [
        (&mut hashes, b"(hash table)".as_slice()),
        (&mut blocks, b"(block table)"),
    ] {
        encrypt(table, hash(name, Purpose::Key));
        bytes.extend(&*table);
    }
    let size = bytes.len();
    change_at(&mut bytes, 0, b"MPQ\x1a");
    for (at, word) in [
        (4, 32),
        (8, size),
        (12, 0),
        (16, hash_at),
        (20, block_at),
        (24, files.len() + 1),
        (28, files.len()),
    ] {
        change_at(&mut bytes, at, &(word as u32).to_le_bytes());
    }
    bytes
}

/// The archive with a list of the names of `files`.
fn listed(files: &[File]) -> Vec<u8> {
    let list: Vec<u8> = files
        .iter()
        .flat_map(|file| [file.name, b"\r\n"].concat())
        .collect();
    mpq(&[files, &[file(b"(listfile)", &list)]].concat())
}

/// A whole file, which can be longer than a preview.
fn extracted(snapshot: &ArchiveSnapshot, id: u64) -> Result<Vec<u8>, ArchiveError> {
    let mut output = Vec::new();
    copy(
        snapshot,
        id,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut output,
    )?;
    Ok(output)
}

fn invalid_with(error: &ArchiveError, reason: &str) -> bool {
    matches!(error, ArchiveError::InvalidArchive(text) if text.contains(reason))
}

fn unsupported_with(error: &ArchiveError, reason: &str) -> bool {
    matches!(error, ArchiveError::Unsupported(text) if text.contains(reason))
}

#[test]
fn archives_that_stormlib_wrote_are_read() {
    for (name, version) in [
        ("v1-zlib.mpq", "1"),
        ("v1-pkware.mpq", "1"),
        ("v1-imploded.mpq", "1"),
        ("v1-encrypted.mpq", "1"),
        ("v1-huffman.mpq", "1"),
        ("v1-sound.mpq", "1"),
        ("v1-checksums.mpq", "1"),
        ("v2-bzip2.mpq", "2"),
        ("v2-single.mpq", "2"),
        ("v2-checksums.mpq", "2"),
        ("v3-sparse.mpq", "3"),
        ("v3-packed.mpq", "3"),
        ("v4-zlib.mpq", "4"),
        ("v4-lzma.mpq", "4"),
        ("v4-later.mpq", "4"),
        ("v4-packed.mpq", "4"),
    ] {
        let snapshot = direct(name);
        assert_eq!(snapshot.capabilities.format.id, "mpq");
        holds_what_is_recorded(&snapshot, name);
        assert_eq!(detail(&snapshot, None, "MPQ version").unwrap(), version);
        assert_eq!(
            detail(&snapshot, None, "Sector size").unwrap(),
            "1024 bytes"
        );
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
        assert_eq!(snapshot.session.unlisted_part(), None);
        let checks = detail(&snapshot, None, "Checks").unwrap();
        if version == "4" {
            all_verified(&snapshot);
            assert!(checks.contains("The MD5 of each part"), "{checks}");
        } else if name.contains("checksums") {
            // Nothing can have the checksum of (attributes), and StormLib
            // writes none for the sectors of its own files.
            let report = test(&snapshot);
            assert!(matches!(report.outcome, TestOutcome::Unverified));
            for entry in &snapshot.entries {
                let shown = &names(&snapshot)[entry.id as usize];
                assert_eq!(
                    verdict(&report, &snapshot, shown).verified(),
                    shown != "(attributes)" && (shown != "(listfile)" || version == "2"),
                    "{name}: {shown}"
                );
            }
            assert!(checks.contains("checksums of the sectors"), "{checks}");
            assert_eq!(checks.contains("(attributes)"), version == "2", "{checks}");
        } else {
            none_checked(&snapshot);
            assert!(checks.contains("Only the sizes"), "{checks}");
        }
    }
    let snapshot = direct("v1-encrypted.mpq");
    let id = entry(&snapshot, "text/readme.txt").id;
    assert!(!entry(&snapshot, "text/readme.txt").encrypted);
    assert!(detail(&snapshot, Some(id), "Encryption").is_some());
}

/// A file in sectors, each with zlib and a checksum that `sums` can change.
fn with_sums(name: &'static [u8], data: &[u8], sums: impl Fn(&mut Vec<u32>)) -> File {
    let sectors: Vec<Vec<u8>> = data
        .chunks(512)
        .map(|sector| [b"\x02".as_slice(), &zlib(sector)].concat())
        .collect();
    let mut values: Vec<u32> = sectors
        .iter()
        .map(|sector| {
            // ADLER-32 that starts with 0.
            let (mut low, mut high) = (0_u32, 0_u32);
            for &byte in sector {
                low = (low + u32::from(byte)) % 65521;
                high = (high + low) % 65521;
            }
            high << 16 | low
        })
        .collect();
    sums(&mut values);
    let values: Vec<u8> = values.iter().flat_map(|sum| sum.to_le_bytes()).collect();
    let mut at = (sectors.len() + 2) * 4;
    let mut packed = Vec::new();
    for length in sectors.iter().map(Vec::len).chain([values.len(), 0]) {
        packed.extend((at as u32).to_le_bytes());
        at += length;
    }
    packed.extend(sectors.concat());
    packed.extend(values);
    File {
        data: data.to_vec(),
        packed: Some(packed),
        flags: EXISTS | COMPRESSED | SECTOR_CHECKSUMS,
        ..file(name, b"")
    }
}

#[test]
fn the_checksums_of_sectors_are_compared() {
    let data: Vec<u8> = (0..1200_u32).map(|at| (at / 9) as u8).collect();
    let (_folder, snapshot) = opened(&listed(&[
        with_sums(b"good", &data, |_| {}),
        with_sums(b"wrong", &data, |sums| sums[1] ^= 1),
        with_sums(b"one without", &data, |sums| sums[1] = 0),
        with_sums(b"all without", &data, |sums| sums.fill(u32::MAX)),
        with_sums(b"no list", &data, Vec::clear),
        with_sums(b"long list", &data, |sums| sums.resize(200, 1)),
    ]));
    let error = read(&snapshot, 1).unwrap_err();
    assert!(
        invalid_with(&error, "the checksum of sector 1"),
        "{error:?}"
    );
    let report = test(&snapshot);
    assert!(verdict(&report, &snapshot, "good").verified());
    for (id, name) in ["one without", "all without", "no list", "long list"]
        .into_iter()
        .enumerate()
    {
        assert_eq!(read(&snapshot, id as u64 + 2).unwrap(), data, "{name}");
        let verdict = verdict(&report, &snapshot, name);
        assert!(!verdict.verified() && !verdict.damaged(), "{name}");
    }
}

/// `(attributes)` with a CRC-32, a time and an MD5 for each of `files`.
fn attributes(flags: u32, files: &[&[u8]], more: &[u8]) -> File {
    let mut text = [100_u32.to_le_bytes(), flags.to_le_bytes()].concat();
    for data in files.iter().filter(|_| flags & 1 != 0) {
        text.extend(crc32fast::hash(data).to_le_bytes());
    }
    for _ in files.iter().filter(|_| flags & 2 != 0) {
        text.extend([7; 8]);
    }
    for data in files.iter().filter(|_| flags & 4 != 0) {
        text.extend(Md5::digest(data));
    }
    text.extend(more);
    file(b"(attributes)", &text)
}

#[test]
fn the_values_in_attributes_are_compared() {
    // The archive has two files, the list and these values.
    let good: [&[u8]; 4] = [b"first", b"second", b"a.txt\r\nb.txt\r\n", b""];
    let archive = |values: File| {
        mpq(&[
            file(b"a.txt", good[0]),
            file(b"b.txt", good[1]),
            file(b"(listfile)", good[2]),
            values,
        ])
    };
    // Some writers have no values for the last block, and some leave out the
    // bits that say which file is a patch.
    for (flags, files, more) in [
        (1, &good[..], [].as_slice()),
        (4, &good, &[]),
        (7, &good, &[]),
        (7, &good[..3], &[]),
        (15, &good, &[0]),
        (15, &good[..3], &[0]),
        (15, &good, &[]),
        (15, &good, &[0; 16]),
    ] {
        let (_folder, snapshot) = opened(&archive(attributes(flags, files, more)));
        let report = test(&snapshot);
        assert_eq!(report.damaged, 0, "{flags} {}", more.len());
        // Only the values have none of their own.
        assert_eq!(report.unverified, 1, "{flags} {}", more.len());
        let checks = detail(&snapshot, None, "Checks").unwrap();
        assert!(checks.contains("CRC-32 and MD5 values"), "{checks}");
    }
    for flags in [1, 4, 7] {
        let other = [good[0], b"other", good[2], good[3]];
        let (_folder, snapshot) = opened(&archive(attributes(flags, &other, &[])));
        assert_eq!(read(&snapshot, 0).unwrap(), good[0]);
        let error = read(&snapshot, 1).unwrap_err();
        assert!(invalid_with(&error, "does not match"), "{error:?}");
    }
    // Values of other files are common in maps and are not damage.
    let cut = attributes(1, &good[..2], &[]);
    let version = File {
        data: b"\x65\0\0\0\x01\0\0\0".to_vec(),
        ..cut.clone()
    };
    let unknown = attributes(0x11, &good, &[]);
    let unreadable = unit(b"(attributes)", 100, 2, b"no zlib data");
    let short = file(b"(attributes)", b"d\0\0");
    for values in [cut, version, unknown, unreadable, short] {
        let (_folder, snapshot) = opened(&archive(values));
        assert_eq!(read(&snapshot, 1).unwrap(), good[1]);
        let checks = detail(&snapshot, None, "Checks").unwrap();
        assert!(checks.contains("Only the sizes"), "{checks}");
        assert!(checks.contains("(attributes) do not fit"), "{checks}");
    }
}

/// Version 4 has an MD5 after the data of each file, for the stored bytes.
#[test]
fn a_changed_byte_in_the_data_of_version_4_is_damage() {
    for name in ["v4-zlib.mpq", "v4-lzma.mpq", "v4-later.mpq"] {
        let mut bytes = std::fs::read(fixture(name)).unwrap();
        // The files start after the header of 208 bytes.
        bytes[208 + 40] ^= 1;
        let (_folder, snapshot) = opened(&bytes);
        let report = test(&snapshot);
        assert_eq!(report.damaged, 1, "{name}");
        let error = report
            .entries
            .iter()
            .find_map(|entry| match &entry.verdict {
                EntryVerdict::Damaged { reason, .. } => Some(reason.clone()),
                _ => None,
            })
            .unwrap();
        assert!(error.contains("the MD5 of a part"), "{name}: {error}");
    }
}

/// The archive with only the later tables, whose words `change` can change.
/// Its MD5 values are set to zeros, which stand for none.
fn later(het: bool, change: impl Fn(&mut [u8])) -> Vec<u8> {
    let mut bytes = std::fs::read(fixture("v4-later.mpq")).unwrap();
    bytes[112..208].fill(0);
    let (at, size, name) = if het {
        (60, 92, b"(hash table)".as_slice())
    } else {
        (52, 100, b"(block table)".as_slice())
    };
    let place = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap()) as usize;
    let (at, size) = (place(at), place(size));
    let key = hash(name, Purpose::Key);
    let mut data = bytes[at + 12..at + size].to_vec();
    Cipher::new(key).decrypt(&mut data);
    change(&mut data);
    encrypt(&mut data, key);
    change_at(&mut bytes, at + 12, &data);
    bytes
}

#[test]
fn hostile_later_tables_stay_within_the_limits() {
    let (_folder, snapshot) = opened(&later(true, |_| {}));
    holds_what_is_recorded(&snapshot, "v4-later.mpq");
    let (_folder, snapshot) = opened(&later(false, |_| {}));
    all_verified(&snapshot);
    for (het, words) in [(true, 8), (false, 19)] {
        for word in 0..words {
            for value in [0, 1, 0x7F, 0x8000_0000, u32::MAX] {
                let bytes = later(het, |data| change_at(data, word * 4, &value.to_le_bytes()));
                let folder = Folder::new();
                let path = folder.write("test", &bytes);
                match open_with(&path, &ArchiveLimits::default()) {
                    Ok(snapshot) => assert!(snapshot.entries.len() <= 5, "{het} {word} {value}"),
                    Err(ArchiveError::InvalidArchive(_) | ArchiveError::LimitExceeded(_)) => {}
                    Err(error) => panic!("{het} {word} {value}: {error:?}"),
                }
            }
        }
    }
    // The rows themselves.
    for het in [true, false] {
        for at in 32..140 {
            let folder = Folder::new();
            let change = |data: &mut [u8]| {
                if let Some(byte) = data.get_mut(at) {
                    *byte ^= 0xFF;
                }
            };
            let path = folder.write("test", &later(het, change));
            if let Ok(snapshot) = open_with(&path, &ArchiveLimits::default()) {
                test(&snapshot);
            }
        }
    }
    // Without the table BET, or with one that lies outside the file.
    for value in [0, 1 << 40, u64::MAX] {
        let mut bytes = later(true, |_| {});
        change_at(&mut bytes, 52, &value.to_le_bytes());
        let error = refused(&bytes);
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{value}: {error:?}"
        );
    }
}

#[test]
fn files_without_a_name_get_a_number() {
    let snapshot = direct("v1-nolist.mpq");
    assert_eq!(
        names(&snapshot),
        [
            "File00000000",
            "File00000001",
            "File00000002",
            "File00000003"
        ]
    );
    assert!(snapshot.warnings[0].contains("The names of 4 of the 4 files"));
    assert_eq!(read(&snapshot, 1).unwrap().len(), 5000);
    assert_eq!(
        detail(&snapshot, None, "Files without a name").unwrap(),
        "4"
    );

    // The key of a file is made from its name.
    let snapshot = direct("v1-encrypted-nolist.mpq");
    for entry in &snapshot.entries {
        assert!(entry.encrypted);
        let error = read(&snapshot, entry.id).unwrap_err();
        assert!(
            unsupported_with(&error, "the archive does not have the name"),
            "{error:?}"
        );
    }

    // A list that has only some of the names, and one that cannot be read.
    let some = File {
        data: b"A.TXT;not/there\r\n\n".to_vec(),
        ..file(b"(listfile)", b"")
    };
    let (_folder, snapshot) = opened(&mpq(&[file(b"a.txt", b"1"), file(b"b.txt", b"2"), some]));
    assert_eq!(names(&snapshot), ["A.TXT", "File00000001", "(listfile)"]);
    let (_folder, snapshot) = opened(&mpq(&[
        file(b"a.txt", b"1"),
        unit(b"(listfile)", 100, 2, b"no zlib data"),
    ]));
    assert_eq!(names(&snapshot), ["File00000000", "(listfile)"]);
    assert!(snapshot.warnings[0].contains("(listfile) with the names cannot be read"));
}

#[test]
fn a_name_in_several_languages_is_listed_for_each() {
    let snapshot = direct("v1-languages.mpq");
    holds_what_is_recorded(&snapshot, "v1-languages.mpq");
    assert_eq!(
        names(&snapshot),
        [
            "text/readme.txt",
            "text/readme (deDE).txt",
            "text/readme (language 0413).txt",
            "data/big.bin",
            "(listfile)"
        ]
    );
    assert_eq!(detail(&snapshot, Some(1), "Language").unwrap(), "deDE");
    assert_eq!(detail(&snapshot, Some(3), "Language").unwrap(), "enUS");
    // The same language twice is a repeated name.
    let german = File {
        language: 0x407,
        ..file(b"a", b"2")
    };
    let (_folder, snapshot) = opened(&listed(&[file(b"a", b"1"), german.clone(), german]));
    assert_eq!(names(&snapshot)[..3], ["a", "a (deDE)", "a (deDE)"]);
    assert!(snapshot.entries[2].warnings[0].contains("also occurs at entry 1"));
}

/// StarCraft II puts data of its own before the archive, and a map of
/// Warcraft III has 512 bytes there.
#[test]
fn an_archive_after_a_header_of_the_game_is_read() {
    for (name, version) in [("starcraft2.mpq", "4"), ("warcraft3.w3x", "1")] {
        let snapshot = direct(name);
        assert_eq!(snapshot.capabilities.format.id, "mpq", "{name}");
        holds_what_is_recorded(&snapshot, name);
        assert_eq!(detail(&snapshot, None, "MPQ version").unwrap(), version);
        assert!(
            snapshot
                .session
                .unlisted_part()
                .unwrap()
                .contains("bytes before the MPQ")
        );
    }
    // Without an MPQ after it, the header alone is nothing.
    let bytes = std::fs::read(fixture("warcraft3.w3x")).unwrap();
    let mut other = bytes.clone();
    other[MAP] = b'X';
    let folder = Folder::new();
    let path = folder.write("test", &other);
    let format =
        open_with(&path, &ArchiveLimits::default()).map(|snapshot| snapshot.capabilities.format.id);
    assert_ne!(format.ok().as_deref(), Some("mpq"));
}

/// The game ignores what protectors write in the header of a map: a later
/// version, a header for user data, and a sector size with high bits.
#[test]
fn a_map_of_warcraft_is_read_as_the_first_version() {
    let map = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut bytes = listed(&[file(b"war3map.j", b"globals")]);
        change(&mut bytes);
        let mut map = b"HM3W".to_vec();
        map.resize(MAP, 0);
        map.extend(bytes);
        map
    };
    for (at, value) in [(12, 3), (14, 0x7F00)] {
        let bytes = map(&|bytes| change_at(bytes, at, &u16::to_le_bytes(value)));
        let (_folder, snapshot) = opened(&bytes);
        assert_eq!(read(&snapshot, 0).unwrap(), b"globals");
        assert_eq!(detail(&snapshot, None, "MPQ version").unwrap(), "1");
    }
    // Hostile sizes of the tables end with an error and allocate nothing.
    for (at, value) in [
        (16, u32::MAX),
        (20, u32::MAX),
        (24, u32::MAX),
        (28, u32::MAX),
        (24, 0x1000_0001),
        (28, 0x1000_0001),
    ] {
        let error = refused(&map(&|bytes| change_at(bytes, at, &value.to_le_bytes())));
        assert!(
            matches!(
                error,
                ArchiveError::InvalidArchive(_) | ArchiveError::LimitExceeded(_)
            ),
            "{at}: {error:?}"
        );
    }
}

#[test]
fn a_wrong_header_is_refused() {
    let good = listed(&[file(b"a.txt", b"first")]);
    let with = |at: usize, value: &[u8]| {
        let mut bytes = good.clone();
        change_at(&mut bytes, at, value);
        bytes
    };
    let error = refused(&with(12, &4_u16.to_le_bytes()));
    assert!(unsupported_with(&error, "version 5"), "{error:?}");
    let error = refused(&with(14, &16_u16.to_le_bytes()));
    assert!(invalid_with(&error, "sectors of 512 << 16"), "{error:?}");
    let error = refused(&with(16, &u32::MAX.to_le_bytes()));
    assert!(invalid_with(&error, "a table lies outside"), "{error:?}");
    let error = refused(&good[..40]);
    assert!(invalid_with(&error, "a table lies outside"), "{error:?}");
    let error = refused(b"MPQ\x1a and no more");
    assert!(invalid_with(&error, "cut short"), "{error:?}");
    // A header for user data that leads nowhere.
    let mut user = b"MPQ\x1b\0\0\0\0\0\x02\0\0".to_vec();
    user.resize(1000, 0);
    let error = refused(&user);
    assert!(invalid_with(&error, "leads to no MPQ"), "{error:?}");
    // The header and the tables of version 4 have an MD5.
    let whole = std::fs::read(fixture("v4-zlib.mpq")).unwrap();
    for (at, reason) in [(8, "of its header"), (0x60, "of its header")] {
        let mut bytes = whole.clone();
        bytes[at] ^= 1;
        let error = refused(&bytes);
        assert!(invalid_with(&error, reason), "{at}: {error:?}");
    }
    let table = u32::from_le_bytes(whole[16..20].try_into().unwrap()) as usize;
    let mut bytes = whole;
    bytes[table] ^= 1;
    let error = refused(&bytes);
    assert!(invalid_with(&error, "of a table"), "{error:?}");
}

#[test]
fn a_method_that_is_not_read_is_named_for_its_file() {
    let patch = File {
        flags: EXISTS | 0x10_0000,
        ..file(b"patch.dbc", b"PTCH")
    };
    let (_folder, snapshot) = opened(&listed(&[
        unit(b"other", 9, 0x04, b"data"),
        unit(b"several", 9, 0x06, b"data"),
        unit(b"none", 9, 0, b"data"),
        patch,
        file(b"good", b"read"),
    ]));
    for (id, reason) in [
        (0, "unknown compression method 0x04"),
        (1, "unknown compression method 0x06"),
        (2, "unknown compression method 0x00"),
        (3, "patch of World of Warcraft"),
    ] {
        let error = read(&snapshot, id).unwrap_err();
        assert!(unsupported_with(&error, reason), "{reason}: {error:?}");
    }
    assert_eq!(read(&snapshot, 4).unwrap(), b"read");

    // The method is in the data, so an extraction finds it on its way (#1067).
    let folder = Folder::new();
    let output = folder.path().join("out");
    let limits = ExtractionLimits::default();
    let cancel = CancellationToken::new();
    let all = ExtractionSelection::All;
    let report = extract_archive(&snapshot, &all, &output, &limits, &cancel, &mut |_| {}).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    // The list of the names is a file too.
    assert_eq!((report.files_written, report.unread()), (2, 4));
    assert!(
        report
            .skipped
            .iter()
            .all(|file| file.reason == SkipReason::NotRead)
    );
    assert_eq!(std::fs::read(output.join("good")).unwrap(), b"read");
    assert_eq!(std::fs::read_dir(&output).unwrap().count(), 2);
    for (name, reason) in [
        ("other", "unknown compression method 0x04"),
        ("several", "unknown compression method 0x06"),
        ("none", "unknown compression method 0x00"),
        ("patch.dbc", "patch of World of Warcraft"),
    ] {
        let start = format!("“{name}” cannot be extracted: ");
        let said = |note: &&String| note.starts_with(&start) && note.contains(reason);
        assert_eq!(report.warnings.iter().filter(said).count(), 1, "{report:?}");
    }
    assert!(unsupported_with(
        &report.unread_file().unwrap(),
        "cannot be extracted: "
    ));
}

/// The version of the archive decides what 0x12 is.
#[test]
fn the_first_version_has_bzip2_and_zlib_where_later_ones_have_lzma() {
    let text = b"the same text the same text the same text";
    let mut encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
    encoder.write_all(&zlib(text)).unwrap();
    let both = encoder.finish().unwrap();
    // The outer data is longer than a sector of the text here.
    let mut long = text.repeat(4);
    long.resize(400, b'.');
    let mut encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
    encoder.write_all(&zlib(&long)).unwrap();
    let whole = encoder.finish().unwrap();
    assert!(both.len() > text.len() && whole.len() < long.len());
    let files = [
        unit(b"both", long.len(), 0x12, &whole),
        unit(b"lzma", long.len(), 0x12, &lzma(&long)),
        unit(
            b"filter",
            long.len(),
            0x12,
            &[&[1], &lzma(&long)[1..]].concat(),
        ),
        unit(b"cut", long.len(), 0x12, &lzma(&long)[..30]),
        unit(b"head", long.len(), 0x12, &lzma(&long)[..9]),
        unit(b"long", long.len() + 1, 0x12, &lzma(&long)),
    ];
    let (_folder, snapshot) = opened(&listed(&files));
    assert_eq!(read(&snapshot, 0).unwrap(), long);
    assert!(read(&snapshot, 1).is_err());
    // Version 2 has a longer header with zeros in the new fields.
    let (_folder, snapshot) = opened(&second_version(&listed(&files)));
    assert_eq!(detail(&snapshot, None, "MPQ version").unwrap(), "2");
    assert!(read(&snapshot, 0).is_err());
    assert_eq!(read(&snapshot, 1).unwrap(), long);
    let error = read(&snapshot, 2).unwrap_err();
    assert!(
        unsupported_with(&error, "LZMA compression with a filter"),
        "{error:?}"
    );
    for id in 3..6 {
        let error = read(&snapshot, id).unwrap_err();
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{id}: {error:?}"
        );
    }
}

/// LZMA data as an MPQ has it: the filter, and the header of an LZMA file.
fn lzma(data: &[u8]) -> Vec<u8> {
    let options = lzma_rust2::LzmaOptions {
        dict_size: 1 << 16,
        ..Default::default()
    };
    let mut writer =
        lzma_rust2::LzmaWriter::new_use_header(vec![0], &options, Some(data.len() as u64)).unwrap();
    writer.write_all(data).unwrap();
    writer.finish().unwrap()
}

/// The archive with the header of version 2, which is 12 bytes longer.
fn second_version(bytes: &[u8]) -> Vec<u8> {
    let mut later = [&bytes[..32], &[0; 12], &bytes[32..]].concat();
    change_at(&mut later, 4, &44_u32.to_le_bytes());
    change_at(&mut later, 12, &1_u16.to_le_bytes());
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) + 12;
    for at in [16, 20] {
        change_at(&mut later, at, &word(at).to_le_bytes());
    }
    // The offsets of the files are in the encrypted table.
    let (table, key) = (word(20) as usize, hash(b"(block table)", Purpose::Key));
    let mut rows = later[table..].to_vec();
    Cipher::new(key).decrypt(&mut rows);
    for row in rows.chunks_mut(16) {
        let place = u32::from_le_bytes(row[..4].try_into().unwrap()) + 12;
        change_at(row, 0, &place.to_le_bytes());
    }
    encrypt(&mut rows, key);
    change_at(&mut later, table, &rows);
    later
}

#[test]
fn damaged_huffman_and_adpcm_data_ends_with_an_error() {
    // A kind of data that does not exist, no data after the kind, and data
    // that never ends the file.
    let escapes: Vec<u8> = [&[0], [0xFF; 600].as_slice()].concat();
    // The first byte, the shift, the first sample, and codes.
    let codes = |shift: u8, codes: &[u8]| [&[0, shift, 0x34, 0x12], codes].concat();
    let (_folder, snapshot) = opened(&listed(&[
        unit(b"kind", 40, 0x01, b"\x09\x00\x00"),
        unit(b"empty", 40, 0x01, b""),
        unit(b"cut", 40, 0x01, b"\x02"),
        unit(b"escapes", 1000, 0x01, &escapes),
        unit(b"shift", 40, 0x40, &codes(32, &[0; 18])),
        unit(b"no sample", 40, 0x40, b"\0\x04\0"),
        unit(b"long", 20, 0x40, &codes(4, &[0; 10])),
        unit(b"short", 60, 0x40, &codes(4, &[0; 10])),
        unit(b"good", 22, 0x40, &codes(4, &[0x80; 10])),
        unit(b"odd", 23, 0x40, &codes(4, &[0x80; 10])),
        unit(
            b"steps",
            200,
            0x40,
            &codes(0, &[[0x81; 12], [0x3F; 12]].concat().repeat(5)),
        ),
    ]));
    for id in (0..8).chain([10]) {
        let error = read(&snapshot, id).unwrap_err();
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{id}: {error:?}"
        );
    }
    let samples = [0x34, 0x12].repeat(11);
    assert_eq!(read(&snapshot, 8).unwrap(), samples);
    // A last byte that ADPCM lost is a zero, as in StormLib.
    assert_eq!(read(&snapshot, 9).unwrap(), [&samples[..], &[0]].concat());
}

#[test]
fn damaged_mpq_data_ends_with_an_error_for_its_file() {
    let text = b"the same text the same text the same text";
    let packed = zlib(text);
    let runs = |bytes: &[u8]| [&20_u32.to_be_bytes(), bytes].concat();
    let (_folder, snapshot) = opened(&listed(&[
        unit(b"good", text.len(), 2, &packed),
        unit(b"cut", text.len(), 2, &packed[..12]),
        unit(b"long", text.len() - 1, 2, &packed),
        unit(b"short", text.len() + 1, 2, &packed),
        unit(b"bzip2", 40, 0x10, b"BZh9 nothing"),
        unit(b"pkware", 40, 0x08, b"nothing"),
        unit(b"runs", 20, 0x20, &runs(b"\x81ab\x0f")),
        unit(b"runs cut", 20, 0x20, &runs(b"\x85a")),
        unit(b"runs size", 20, 0x20, b"\0\0\0\x13\x10"),
        unit(b"runs long", 20, 0x20, &runs(b"\x0e\x83abcd")),
    ]));
    assert_eq!(read(&snapshot, 0).unwrap(), text);
    assert_eq!(
        read(&snapshot, 6).unwrap(),
        [b"ab".as_slice(), &[0; 18]].concat()
    );
    for id in [1, 2, 3, 4, 5, 7, 8, 9] {
        let error = read(&snapshot, id).unwrap_err();
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{id}: {error:?}"
        );
    }
    // Sectors whose places are not possible.
    let sectored = |offsets: [u32; 3]| File {
        data: vec![7; 700],
        packed: Some(offsets.iter().flat_map(|at| at.to_le_bytes()).collect()),
        flags: EXISTS | COMPRESSED,
        ..file(b"sectors", b"")
    };
    for offsets in [[12, 8, 12], [12, 13, 12], [12, u32::MAX, 12], [0, 12, 12]] {
        let (_folder, snapshot) = opened(&listed(&[sectored(offsets)]));
        let error = read(&snapshot, 0).unwrap_err();
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{offsets:?}: {error:?}"
        );
    }
}

/// A block can lie anywhere. Only its own file is damaged.
#[test]
fn a_file_outside_the_archive_is_damaged_and_the_next_one_is_read() {
    let mut bytes = listed(&[file(b"far", b"first"), file(b"near", b"second")]);
    let table = u32::from_le_bytes(bytes[20..24].try_into().unwrap()) as usize;
    let key = hash(b"(block table)", Purpose::Key);
    let mut rows = bytes[table..].to_vec();
    Cipher::new(key).decrypt(&mut rows);
    change_at(&mut rows, 0, &u32::MAX.to_le_bytes());
    encrypt(&mut rows, key);
    change_at(&mut bytes, table, &rows);
    let (_folder, snapshot) = opened(&bytes);
    let report = test(&snapshot);
    assert!(matches!(
        verdict(&report, &snapshot, "far"),
        EntryVerdict::Damaged { .. }
    ));
    assert_eq!(read(&snapshot, 1).unwrap(), b"second");
    // The recorded sizes of a stored file have to agree.
    let two = File {
        packed: Some(b"abc".to_vec()),
        ..file(b"two sizes", b"abcdef")
    };
    let (_folder, snapshot) = opened(&listed(&[two]));
    let error = read(&snapshot, 0).unwrap_err();
    assert!(invalid_with(&error, "two sizes"), "{error:?}");
}

#[test]
fn a_large_unit_is_decoded_while_it_is_read() {
    let large: Vec<u8> = (0..3_u32 << 20).map(|at| (at / 999) as u8).collect();
    let mut bzip2 = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
    bzip2.write_all(&large).unwrap();
    let bzip2 = bzip2.finish().unwrap();
    let mut encrypted = unit(b"c", large.len(), 2, &zlib(&large));
    encrypted.flags |= ENCRYPTED;
    encrypt(encrypted.packed.as_mut().unwrap(), hash(b"c", Purpose::Key));
    let (_folder, snapshot) = opened(&listed(&[
        unit(b"a", large.len(), 2, &zlib(&large)),
        unit(b"b", large.len(), 0x10, &bzip2),
        encrypted,
        unit(b"cut", large.len(), 2, &zlib(&large)[..5000]),
        unit(b"short", large.len() + 1, 2, &zlib(&large)),
        unit(b"long", large.len() - 1, 2, &zlib(&large)),
    ]));
    for id in 0..3 {
        assert!(extracted(&snapshot, id).unwrap() == large, "{id}");
        cancel_inside(&snapshot, id, 1 << 20);
    }
    for id in 3..6 {
        let error = extracted(&snapshot, id).unwrap_err();
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{id}: {error:?}"
        );
    }
}

#[test]
fn a_large_unit_with_lzma_is_decoded_while_it_is_read() {
    let large: Vec<u8> = (0..3_u32 << 20).map(|at| (at / 999) as u8).collect();
    let packed = lzma(&large);
    // The dictionary of the header does not decide the memory.
    let mut dictionary = packed.clone();
    change_at(&mut dictionary, 2, &u32::MAX.to_le_bytes());
    let (_folder, snapshot) = opened(&second_version(&listed(&[
        unit(b"good", large.len(), 0x12, &packed),
        unit(b"dictionary", large.len(), 0x12, &dictionary),
        unit(b"cut", large.len(), 0x12, &packed[..packed.len() / 2]),
    ])));
    for id in 0..2 {
        assert!(extracted(&snapshot, id).unwrap() == large, "{id}");
        cancel_inside(&snapshot, id, 1 << 20);
    }
    let error = extracted(&snapshot, 2).unwrap_err();
    assert!(
        matches!(error, ArchiveError::InvalidArchive(_)),
        "{error:?}"
    );
}

#[test]
fn a_stored_file_can_be_encrypted_in_sectors() {
    let data: Vec<u8> = (0..1301_u32).map(|at| (at % 251) as u8).collect();
    let key = hash(b"plain.bin", Purpose::Key);
    let mut packed = data.clone();
    for (index, sector) in packed.chunks_mut(512).enumerate() {
        encrypt(sector, key + index as u32);
    }
    let encrypted = File {
        data: data.clone(),
        packed: Some(packed),
        flags: EXISTS | ENCRYPTED,
        ..file(b"folder\\plain.bin", b"")
    };
    let (_folder, snapshot) = opened(&listed(&[encrypted, file(b"empty", b"")]));
    assert_eq!(read(&snapshot, 0).unwrap(), data);
    assert_eq!(read(&snapshot, 1).unwrap(), b"");
}

#[test]
fn dangerous_and_repeated_names_of_an_mpq() {
    for path in [
        b"..\\evil.txt".as_slice(),
        b"\\evil.txt",
        b"C:\\evil.txt",
        b"a\\..\\..\\b",
        b"a/../../b",
    ] {
        let (_folder, snapshot) = opened(&listed(&[file(path, b"evil")]));
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{path:?}: {error:?}"
        );
    }
    let (_folder, snapshot) = opened(&listed(&[file(b"a.txt", b"1"), file(b"a.txt", b"2")]));
    assert!(snapshot.entries[1].warnings[0].contains("also occurs at entry 0"));
    repeated_path_is_renamed(&snapshot, "a (1).txt");
    assert_eq!(read(&snapshot, 1).unwrap(), b"2");
}

#[test]
fn an_mpq_stays_within_the_limits_of_the_open() {
    let folder = Folder::new();
    let files: Vec<File> = [b"a".as_slice(), b"b", b"c"]
        .map(|name| file(name, b""))
        .into();
    let path = folder.write("test", &listed(&files));
    for limits in [
        ArchiveLimits {
            max_entries: 2,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 100,
            ..ArchiveLimits::default()
        },
    ] {
        assert!(matches!(
            open_with(&path, &limits).unwrap_err(),
            ArchiveError::LimitExceeded(_)
        ));
    }
    // A list of names that says it is longer than the limit is left out.
    let list = unit(b"(listfile)", 1 << 30, 2, &zlib(b"a"));
    let (_folder, snapshot) = opened(&mpq(&[file(b"a", b"1"), list]));
    assert_eq!(names(&snapshot), ["File00000000", "(listfile)"]);
    // A program with an MPQ after it stays a program.
    let front = program(b"code");
    let (_folder, snapshot) = opened(&[front, listed(&files)].concat());
    assert_ne!(snapshot.capabilities.format.id, "mpq");
}

#[test]
fn cancel_stops_inside_a_large_file_of_an_mpq() {
    let large = vec![7; 3 << 20];
    // Each sector is as long as its data, so it is not compressed.
    let count = large.len().div_ceil(512);
    let mut packed: Vec<u8> = (0..=count)
        .flat_map(|index| (((count + 1) * 4 + index * 512) as u32).to_le_bytes())
        .collect();
    packed.extend(&large);
    let sectors = File {
        data: large.clone(),
        packed: Some(packed),
        flags: EXISTS | COMPRESSED,
        ..file(b"sectors.bin", b"")
    };
    let (_folder, snapshot) = opened(&listed(&[file(b"stored.bin", &large), sectors]));
    for id in [0, 1] {
        cancel_inside(&snapshot, id, 1 << 20);
    }
}

#[test]
fn cut_and_changed_mpq_files_do_not_panic() {
    for name in [
        "v1-zlib.mpq",
        "v1-pkware.mpq",
        "v1-sound.mpq",
        "v2-checksums.mpq",
        "v3-sparse.mpq",
        "v4-zlib.mpq",
        "v4-later.mpq",
        "v4-lzma.mpq",
    ] {
        let whole = std::fs::read(fixture(name)).unwrap();
        let folder = Folder::new();
        // This one ends with what is left of the classic tables, and nothing
        // reads that.
        let end = if name == "v4-later.mpq" {
            4280
        } else {
            whole.len()
        };
        for length in (0..end).step_by(97) {
            let path = folder.write("cut", &whole[..length]);
            if let Ok(snapshot) = open_with(&path, &ArchiveLimits::default()) {
                assert!(!matches!(test(&snapshot).outcome, TestOutcome::Verified));
            }
        }
        // The header, and some of the data and the tables.
        change_bytes(&whole, (0..32).chain((32..whole.len()).step_by(47)));
    }
}
