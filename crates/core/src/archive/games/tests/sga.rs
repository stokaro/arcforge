//! Relic SGA version 2.

use std::io::Write;

use md5::{Digest as _, Md5};

use super::*;
use crate::archive::ArchiveError;
use crate::archive::members::test_support::{
    cancel_inside, change_bytes, detail, entry, extract_refusal, opened, refused,
};

const TIME: u32 = 946_684_800;

#[derive(Clone)]
struct File {
    name: &'static str,
    data: Vec<u8>,
    kind: u32,
    /// The length of the record before the data, or 0 for none.
    record: usize,
}

fn file(name: &'static str, data: &[u8]) -> File {
    File {
        name,
        data: data.to_vec(),
        kind: 0,
        record: 264,
    }
}

/// A folder with its path and its files.
type Folder<'a> = (&'a str, &'a [File]);

/// An archive of `drives`, each with folders.
fn archive(drives: &[(&str, &[Folder<'_>])]) -> Vec<u8> {
    let (mut names, mut data) = (Vec::new(), Vec::new());
    let (mut drive_rows, mut folder_rows, mut file_rows) = (Vec::new(), Vec::new(), Vec::new());
    let name = |names: &mut Vec<u8>, text: &str| {
        let at = names.len() as u32;
        names.extend(text.as_bytes());
        names.push(0);
        at.to_le_bytes()
    };
    let half = |value: usize| (value as u16).to_le_bytes();
    let (mut folders, mut files) = (0, 0);
    for (alias, given) in drives {
        let first = (folders, files);
        for (path, inside) in *given {
            folder_rows.extend(name(&mut names, path));
            folder_rows
                .extend([half(0), half(0), half(files), half(files + inside.len())].concat());
            folders += 1;
            files += inside.len();
            for file in *inside {
                let stored = if file.kind == 0 {
                    file.data.clone()
                } else {
                    let level = flate2::Compression::default();
                    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), level);
                    encoder.write_all(&file.data).unwrap();
                    encoder.finish().unwrap()
                };
                let mut record = file.name.as_bytes().to_vec();
                record.resize(file.record.saturating_sub(8), 0);
                data.extend(&record);
                if !record.is_empty() {
                    data.extend(TIME.to_le_bytes());
                    data.extend(crc32fast::hash(&file.data).to_le_bytes());
                }
                file_rows.extend(name(&mut names, file.name));
                for word in [
                    file.kind,
                    data.len() as u32,
                    stored.len() as u32,
                    file.data.len() as u32,
                ] {
                    file_rows.extend(word.to_le_bytes());
                }
                data.extend(stored);
            }
        }
        let mut row = alias.as_bytes().to_vec();
        row.resize(128, 0);
        for value in [first.0, folders, first.1, files, first.0] {
            row.extend(half(value));
        }
        drive_rows.extend(row);
    }
    let mut toc = Vec::new();
    let mut at = 24;
    for (rows, count) in [
        (&drive_rows, drives.len()),
        (&folder_rows, folders),
        (&file_rows, files),
        (&names, folders + files),
    ] {
        toc.extend((at as u32).to_le_bytes());
        toc.extend(half(count));
        at += rows.len();
    }
    for rows in [&drive_rows, &folder_rows, &file_rows, &names] {
        toc.extend(rows);
    }
    let sum = |salt: &str, data: &[u8]| {
        Md5::new()
            .chain_update(salt)
            .chain_update(&toc)
            .chain_update(data)
            .finalize()
    };
    let mut archive = b"_ARCHIVE\x02\0\0\0".to_vec();
    archive.extend(sum("E01519D6-2DB7-4640-AF54-0A23319C56C3", &data));
    let mut title: Vec<u8> = "Ärger".encode_utf16().flat_map(u16::to_le_bytes).collect();
    title.resize(128, 0);
    archive.extend(title);
    archive.extend(sum("DFC9AF62-FC1B-4180-BC27-11CCE87D3EFF", b""));
    archive.extend((toc.len() as u32).to_le_bytes());
    archive.extend((180 + toc.len() as u32).to_le_bytes());
    archive.extend(toc);
    archive.extend(data);
    archive
}

fn one(files: &[File]) -> Vec<u8> {
    archive(&[("data", &[("", files)])])
}

/// Where the table and the rows of files start.
fn file_rows(archive: &[u8]) -> usize {
    180 + u32::from_le_bytes(archive[192..196].try_into().unwrap()) as usize
}

#[test]
fn an_archive_opens_with_its_folders_dates_and_checksums() {
    let snapshot = direct("homeworld2.big");
    assert_eq!(snapshot.capabilities.format.id, "relic-sga");
    assert_eq!(detail(&snapshot, None, "Version").unwrap(), "2.0");
    assert_eq!(detail(&snapshot, None, "Title").unwrap(), "fixture");
    holds_the_inputs(&snapshot);
    all_verified(&snapshot);
    let text = entry(&snapshot, "text/readme.txt");
    assert_eq!(text.container.codec.as_deref(), Some("zlib"));
    assert_eq!(text.modified_time.utc_seconds, Some(TIME.into()));

    let mut deep = file_of("Deep.lua", b"deep", 0x20);
    deep.record = 268;
    let (_folder, snapshot) = opened(&archive(&[(
        "data",
        &[
            ("", &[file("a.txt", b"a")]),
            ("ships", &[]),
            ("ships\\hgn", &[deep]),
        ],
    )]));
    assert_eq!(
        names(&snapshot),
        ["a.txt", "ships/", "ships/hgn/", "ships/hgn/Deep.lua"]
    );
    assert_eq!(detail(&snapshot, None, "Title").unwrap(), "Ärger");
    assert_eq!(read(&snapshot, 3).unwrap(), b"deep");
    all_verified(&snapshot);
}

fn file_of(name: &'static str, data: &[u8], kind: u32) -> File {
    File {
        kind,
        ..file(name, data)
    }
}

#[test]
fn several_drives_are_folders() {
    let same = [file("a.txt", b"a")];
    let (_folder, snapshot) = opened(&archive(&[
        ("data", &[("", &same)]),
        ("attrib", &[("", &same), ("deep", &same)]),
    ]));
    assert_eq!(
        names(&snapshot),
        [
            "data/",
            "data/a.txt",
            "attrib/",
            "attrib/a.txt",
            "attrib/deep/",
            "attrib/deep/a.txt"
        ]
    );
    all_verified(&snapshot);
}

#[test]
fn a_changed_byte_is_found_by_the_checksums() {
    let good = one(&[file("a.txt", b"some text"), file("b.txt", b"other text")]);
    // In the data of the last file, also found by its CRC-32.
    let mut data = good.clone();
    *data.last_mut().unwrap() ^= 1;
    let (_folder, snapshot) = opened(&data);
    let report = test(&snapshot);
    assert_eq!(report.damaged, 1, "{report:?}");
    assert_eq!(read(&snapshot, 0).unwrap(), b"some text");
    // In a record, which only the MD5 of the whole archive covers.
    let mut time = good.clone();
    let at = time.len() - b"other text".len() - 8;
    time[at] ^= 1;
    let (_folder, snapshot) = opened(&time);
    assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    let report = test(&snapshot);
    assert!(
        format!("{report:?}").contains("MD5 of its table and data does not match"),
        "{report:?}"
    );
    // In the table, which is compared at once.
    let mut table = good;
    let at = file_rows(&table) + 4 + 16;
    table[180 + 24 + 100] ^= 1;
    assert!(at < table.len());
    let (_folder, snapshot) = opened(&table);
    assert!(
        snapshot.warnings[0].contains("MD5 of its table does not match"),
        "{:?}",
        snapshot.warnings
    );
    assert_eq!(read(&snapshot, 0).unwrap(), b"some text");
}

#[test]
fn a_file_without_a_record_has_no_checksum() {
    let without = File {
        record: 0,
        ..file("b.txt", b"b")
    };
    let (_folder, snapshot) = opened(&one(&[file("a.txt", b"a"), without]));
    let checks = detail(&snapshot, None, "Checks").unwrap();
    assert!(checks.starts_with("1 file has no CRC-32."), "{checks}");
    assert_eq!(read(&snapshot, 1).unwrap(), b"b");
    assert!(snapshot.entries[1].container.checksums.is_empty());
}

#[test]
fn an_unknown_storage_type_is_named_and_the_others_are_read() {
    let (_folder, snapshot) = opened(&one(&[file("a.txt", b"a"), file_of("b.txt", b"b", 0x30)]));
    assert_eq!(read(&snapshot, 0).unwrap(), b"a");
    let verdicts = verdicts(&snapshot);
    assert!(verdicts[1].contains("storage type 48"), "{verdicts:?}");
}

#[test]
fn other_versions_are_refused_by_name() {
    for (version, text) in [
        ([4, 0, 0, 0], "version 4.0"),
        ([5, 0, 1, 0], "version 5.1"),
        ([2, 0, 1, 0], "version 2.1"),
    ] {
        let mut bytes = one(&[file("a.txt", b"a")]);
        bytes[8..12].copy_from_slice(&version);
        let error = refused(&bytes);
        assert!(
            matches!(&error, ArchiveError::Unsupported(reason) if reason.contains(text)),
            "{error:?}"
        );
    }
}

#[test]
fn a_table_that_does_not_fit_is_refused_or_read_up_to_the_damage() {
    let good = one(&[file("a.txt", b"a"), file("b.txt", b"b")]);
    let table = u32::from_le_bytes(good[172..176].try_into().unwrap()) as usize;
    let change = |at: usize, value: u32| {
        let mut bytes = good.clone();
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        bytes
    };
    for bytes in [
        good[..180 + table - 1].to_vec(),
        good[..100].to_vec(),
        change(172, u32::MAX),
        // The data in the table, a section outside it, and a name outside it.
        change(176, 180),
        change(180, u32::MAX),
        change(180 + 6, 1 << 20),
        change(180 + 18, u32::MAX),
    ] {
        let error = refused(&bytes);
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{error:?}"
        );
    }
    // The data of a file outside the archive.
    let rows = file_rows(&good);
    let (_folder, snapshot) = opened(&change(rows + 8, u32::MAX));
    assert!(read(&snapshot, 0).is_err());
    assert_eq!(read(&snapshot, 1).unwrap(), b"b");
}

/// The ranges of folders make a tree, so that a small table cannot stand for
/// many files.
#[test]
fn folders_that_share_files_end_the_list() {
    let files = [file("a.txt", b"a"), file("b.txt", b"b")];
    let mut bytes = archive(&[("data", &[("one", &files), ("two", &[])])]);
    let folders = 180 + u32::from_le_bytes(bytes[186..190].try_into().unwrap()) as usize;
    bytes[folders + 12 + 8..folders + 12 + 10].copy_from_slice(&1_u16.to_le_bytes());
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(names(&snapshot), ["one/", "one/a.txt", "one/b.txt", "two/"]);
    assert!(snapshot.warnings[0].contains("files of another one"));

    // A file that no folder has.
    let mut bytes = archive(&[("data", &[("one", &files)])]);
    bytes[folders + 10..folders + 12].copy_from_slice(&1_u16.to_le_bytes());
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(names(&snapshot), ["one/", "one/a.txt"]);
    assert!(snapshot.warnings[0].contains("1 file in its table is in no folder"));
}

#[test]
fn hostile_and_repeated_names_stay_in_the_folder() {
    for (folder, name) in [
        ("..", "up.txt"),
        ("a", "..\\..\\up.txt"),
        ("", "C:\\up.txt"),
        ("/etc", "root.txt"),
    ] {
        let (_folder, snapshot) = opened(&archive(&[("data", &[(folder, &[file(name, b"a")])])]));
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{folder} {name}: {error:?}"
        );
    }
    let (_folder, snapshot) = opened(&one(&[file("a.txt", b"a"), file("a.txt", b"b")]));
    assert_eq!(read(&snapshot, 1).unwrap(), b"b");
    let error = extract_refusal(&snapshot);
    assert!(
        matches!(error, ArchiveError::PathCollision { .. }),
        "{error:?}"
    );
}

#[test]
fn cancel_works_inside_a_large_file() {
    let large = file_of("large.bin", &vec![7; 3 << 20], 0x10);
    let (_folder, snapshot) = opened(&one(&[large]));
    cancel_inside(&snapshot, 0, 100_000);
}

#[test]
fn changed_bytes_are_refused_or_read_within_the_limits() {
    let original = bytes("homeworld2.big");
    let table = u32::from_le_bytes(original[172..176].try_into().unwrap()) as usize;
    assert!(
        change_bytes(
            &original,
            (0..180 + table).filter(|at| !(12..172).contains(at))
        ) > 0
    );
}
