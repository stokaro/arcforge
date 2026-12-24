//! MPQ.

use std::io::Write as _;

use flate2::{Compression, write::ZlibEncoder};

use super::*;
use crate::archive::StreamLimits;
use crate::archive::engines::mpq::crypt::{Cipher, Purpose, encrypt, hash};
use crate::archive::installers::tests::program;
use crate::archive::members::test_support::copy;

const EXISTS: u32 = 0x8000_0000;
const COMPRESSED: u32 = 0x200;
const ENCRYPTED: u32 = 0x1_0000;
const SINGLE_UNIT: u32 = 0x100_0000;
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
        ("v2-bzip2.mpq", "2"),
        ("v2-single.mpq", "2"),
        ("v3-sparse.mpq", "3"),
        ("v4-zlib.mpq", "4"),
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
        none_checked(&snapshot);
    }
    let snapshot = direct("v1-encrypted.mpq");
    let id = entry(&snapshot, "text/readme.txt").id;
    assert!(!entry(&snapshot, "text/readme.txt").encrypted);
    assert!(detail(&snapshot, Some(id), "Encryption").is_some());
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
    let error = open_with(&fixture("v4-later.mpq"), &ArchiveLimits::default()).unwrap_err();
    assert!(
        unsupported_with(&error, "only the later tables"),
        "{error:?}"
    );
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
    let snapshot = direct("v1-huffman.mpq");
    let error = read(&snapshot, 1).unwrap_err();
    assert!(
        unsupported_with(&error, "Huffman compression (0x01)"),
        "{error:?}"
    );
    let snapshot = direct("v4-lzma.mpq");
    let error = read(&snapshot, 1).unwrap_err();
    assert!(
        unsupported_with(&error, "LZMA compression (0x12)"),
        "{error:?}"
    );
    let patch = File {
        flags: EXISTS | 0x10_0000,
        ..file(b"patch.dbc", b"PTCH")
    };
    let (_folder, snapshot) = opened(&listed(&[
        unit(b"sound", 9, 0x81, b"data"),
        unit(b"wave", 9, 0x41, b"data"),
        unit(b"other", 9, 0x04, b"data"),
        unit(b"none", 9, 0, b"data"),
        patch,
        file(b"good", b"read"),
    ]));
    for (id, reason) in [
        (0, "Huffman and ADPCM compression (0x81)"),
        (1, "Huffman and ADPCM compression (0x41)"),
        (2, "unknown compression method 0x04"),
        (3, "unknown compression method 0x00"),
        (4, "patch of World of Warcraft"),
    ] {
        let error = read(&snapshot, id).unwrap_err();
        assert!(unsupported_with(&error, reason), "{reason}: {error:?}");
    }
    assert_eq!(read(&snapshot, 5).unwrap(), b"read");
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
    assert!(matches!(
        extract_refusal(&snapshot),
        ArchiveError::PathCollision { .. }
    ));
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
        "v3-sparse.mpq",
        "v4-zlib.mpq",
    ] {
        let whole = std::fs::read(fixture(name)).unwrap();
        let folder = Folder::new();
        for length in (0..whole.len()).step_by(61) {
            let path = folder.write("cut", &whole[..length]);
            if let Ok(snapshot) = open_with(&path, &ArchiveLimits::default()) {
                assert!(!matches!(test(&snapshot).outcome, TestOutcome::Verified));
            }
        }
        // The header, and some of the data and the tables.
        change_bytes(&whole, (0..32).chain((32..whole.len()).step_by(17)));
    }
}
