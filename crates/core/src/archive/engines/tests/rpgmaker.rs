//! RPG Maker.

use super::*;

/// The key, which is then the one after it.
fn step(key: &mut u32) -> u32 {
    let now = *key;
    *key = now.wrapping_mul(7).wrapping_add(3);
    now
}

/// Mask the data of a file with the keys from `key` on, one for each 4 bytes.
fn mask(data: &[u8], mut key: u32) -> Vec<u8> {
    let masked = data.chunks(4).flat_map(|part| {
        let key = step(&mut key).to_le_bytes();
        part.iter().zip(key).map(|(byte, key)| byte ^ key)
    });
    masked.collect()
}

/// An archive of version 1, as RPG Maker XP and VX write it. One key runs
/// through all the names and sizes, and the data does not move it on.
fn walked(files: &[(&[u8], &[u8])]) -> Vec<u8> {
    let mut key = 0xDEAD_CAFE;
    let mut bytes = b"RGSSAD\0\x01".to_vec();
    for (name, data) in files {
        bytes.extend((name.len() as u32 ^ step(&mut key)).to_le_bytes());
        for byte in *name {
            bytes.push(byte ^ step(&mut key).to_le_bytes()[0]);
        }
        bytes.extend((data.len() as u32 ^ step(&mut key)).to_le_bytes());
        bytes.extend(mask(data, key));
    }
    bytes
}

const SEED: u32 = 0x1234;
const TABLE_KEY: u32 = SEED * 9 + 3;

/// A row of the table of version 3, which gives a file its own key.
fn row(name: &[u8], at: u32, size: u32, key: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    for word in [at, size, key, name.len() as u32] {
        bytes.extend((word ^ TABLE_KEY).to_le_bytes());
    }
    let keys = TABLE_KEY.to_le_bytes();
    bytes.extend(name.iter().zip(keys.iter().cycle()).map(|(a, b)| a ^ b));
    bytes
}

/// An archive of version 3, as RPG Maker VX Ace writes it.
fn tabled(files: &[(&[u8], &[u8])]) -> Vec<u8> {
    let table: usize = files.iter().map(|(name, _)| 16 + name.len()).sum();
    let mut at = 12 + table as u32 + 4;
    let mut bytes = b"RGSSAD\0\x03".to_vec();
    bytes.extend(SEED.to_le_bytes());
    let mut data = Vec::new();
    for (index, (name, contents)) in files.iter().enumerate() {
        let key = 0x41C6_4E6D_u32.wrapping_mul(index as u32 + 1);
        bytes.extend(row(name, at, contents.len() as u32, key));
        data.extend(mask(contents, key));
        at += contents.len() as u32;
    }
    bytes.extend(TABLE_KEY.to_le_bytes());
    [bytes, data].concat()
}

fn both(files: &[(&[u8], &[u8])]) -> [Vec<u8>; 2] {
    [walked(files), tabled(files)]
}

fn invalid_with(error: &ArchiveError, reason: &str) -> bool {
    matches!(error, ArchiveError::InvalidArchive(text) if text.contains(reason))
}

#[test]
fn both_versions_are_read() {
    for (name, version) in [
        ("xp.rgssad", "1 (RPG Maker XP and VX)"),
        ("ace.rgss3a", "3 (RPG Maker VX Ace)"),
    ] {
        let snapshot = direct(name);
        assert_eq!(snapshot.capabilities.format.id, "rpg-maker");
        holds_what_is_recorded(&snapshot, name);
        none_checked(&snapshot);
        assert_eq!(detail(&snapshot, None, "Archive version").unwrap(), version);
        let checks = detail(&snapshot, None, "Checks").unwrap();
        assert!(checks.contains("no checksum"));
        assert!(snapshot.warnings.is_empty());
        // The data is masked, so nothing in it can be opened where it is.
        assert!(snapshot.session.entry_window(0).unwrap().is_none());
    }
    // The key of a file changes every 4 bytes, also where a piece of it ends.
    let long: Vec<u8> = (0..200_001_u32).map(|at| (at % 251) as u8).collect();
    for bytes in both(&[(b"a.bin", b"odd"), (b"long.bin", &long), (b"b.bin", b"end")]) {
        let (_folder, snapshot) = opened(&bytes);
        let read: Vec<_> = (0..3).map(|id| read(&snapshot, id).unwrap()).collect();
        assert_eq!(read, [b"odd".to_vec(), long.clone(), b"end".to_vec()]);
    }
    let error = refused(b"RGSSAD\0\x02\0\0\0\0\0\0\0\0");
    assert!(
        matches!(&error, ArchiveError::Unsupported(text) if text.contains("version 2")),
        "{error:?}"
    );
}

/// The second byte of 表 is a backslash in Shift JIS, so the name has to be
/// decoded before it is divided into folders.
#[test]
fn a_japanese_name_is_decoded_before_a_backslash_divides_it() {
    let name = b"Graphics\\\x95\x5c\x8e\xa6.png"; // 表示 in Shift JIS
    for bytes in both(&[(name, b"1")]) {
        let folder = Folder::new();
        let path = folder.write("test", &bytes);
        let snapshot = open_as_japanese(&path);
        assert_eq!(names(&snapshot), ["Graphics/表示.png"]);
        assert_eq!(read(&snapshot, 0).unwrap(), b"1");
    }
}

#[test]
fn an_archive_that_ends_early_keeps_what_is_whole() {
    let whole = walked(&[(b"a.txt", b"first"), (b"b.txt", b"second")]);
    // In the data of the last file.
    let (_folder, snapshot) = opened(&whole[..whole.len() - 1]);
    assert_eq!(names(&snapshot), ["a.txt", "b.txt"]);
    assert!(snapshot.warnings[0].contains("ends inside its last file"));
    let report = test(&snapshot);
    assert!(matches!(
        verdict(&report, &snapshot, "b.txt"),
        EntryVerdict::Damaged { .. }
    ));
    assert_eq!(read(&snapshot, 0).unwrap(), b"first");
    // In the name of the last file, where nothing can be said about it.
    let error = refused(&whole[..whole.len() - 12]);
    assert!(
        matches!(error, ArchiveError::InvalidArchive(_)),
        "{error:?}"
    );

    let whole = tabled(&[(b"a.txt", b"first"), (b"b.txt", b"second")]);
    let (_folder, snapshot) = opened(&whole[..whole.len() - 1]);
    let report = test(&snapshot);
    assert!(matches!(
        verdict(&report, &snapshot, "b.txt"),
        EntryVerdict::Damaged { .. }
    ));
    // The table has no end.
    let error = refused(&whole[..12 + 2 * 21]);
    assert!(
        matches!(error, ArchiveError::InvalidArchive(_)),
        "{error:?}"
    );
}

#[test]
fn hostile_lengths_do_not_decide_what_is_allocated() {
    let mut key = 0xDEAD_CAFE;
    let first = step(&mut key);
    for length in [0, 0x1_0001, u32::MAX] {
        let mut bytes = walked(&[(b"a.txt", b"first")]);
        change_at(&mut bytes, 8, &(length ^ first).to_le_bytes());
        let error = refused(&bytes);
        assert!(invalid_with(&error, "at byte 8"), "{length}: {error:?}");
    }
    let mut bytes = tabled(&[(b"a.txt", b"first")]);
    change_at(&mut bytes, 24, &(u32::MAX ^ TABLE_KEY).to_le_bytes());
    let error = refused(&bytes);
    assert!(
        matches!(error, ArchiveError::InvalidArchive(_)),
        "{error:?}"
    );
    // A place outside the archive is damage of that file.
    let mut bytes = tabled(&[(b"a.txt", b"first"), (b"b.txt", b"second")]);
    change_at(&mut bytes, 12, &(u32::MAX ^ TABLE_KEY).to_le_bytes());
    let (_folder, snapshot) = opened(&bytes);
    let report = test(&snapshot);
    assert!(matches!(
        verdict(&report, &snapshot, "a.txt"),
        EntryVerdict::Damaged { .. }
    ));
    assert_eq!(read(&snapshot, 1).unwrap(), b"second");

    let folder = Folder::new();
    for bytes in both(&[(b"a", b""), (b"b", b""), (b"c", b"")]) {
        let path = folder.write("test", &bytes);
        for limits in [
            ArchiveLimits {
                max_entries: 2,
                ..ArchiveLimits::default()
            },
            ArchiveLimits {
                max_metadata_bytes: 2,
                ..ArchiveLimits::default()
            },
        ] {
            assert!(matches!(
                open_with(&path, &limits).unwrap_err(),
                ArchiveError::LimitExceeded(_)
            ));
        }
    }
}

#[test]
fn dangerous_and_repeated_names_of_an_rpg_maker_archive() {
    for path in [
        "..\\evil.txt",
        "\\evil.txt",
        "C:\\evil.txt",
        "a\\..\\..\\b",
        "a/../../b",
    ] {
        for bytes in both(&[(path.as_bytes(), b"evil")]) {
            let (_folder, snapshot) = opened(&bytes);
            let error = extract_refusal(&snapshot);
            assert!(
                matches!(error, ArchiveError::UnsafeEntryPath { .. }),
                "{path}: {error:?}"
            );
        }
    }
    for bytes in both(&[(b"Data\\a.txt", b"1"), (b"Data\\a.txt", b"2")]) {
        let (_folder, snapshot) = opened(&bytes);
        assert_eq!(names(&snapshot), ["Data/a.txt", "Data/a.txt"]);
        assert!(snapshot.entries[1].warnings[0].contains("also occurs at entry 0"));
        assert!(matches!(
            extract_refusal(&snapshot),
            ArchiveError::PathCollision { .. }
        ));
        assert_eq!(read(&snapshot, 1).unwrap(), b"2");
    }
}

#[test]
fn cancel_stops_inside_a_large_file_of_an_rpg_maker_archive() {
    let large = vec![7; 3 << 20];
    for bytes in both(&[(b"large.bin", &large)]) {
        let (_folder, snapshot) = opened(&bytes);
        cancel_inside(&snapshot, 0, 1 << 20);
    }
}

#[test]
fn cut_and_changed_rpg_maker_archives_do_not_panic() {
    for bytes in both(&[(b"a.txt", b"first"), (b"b\\c.txt", b"second"), (b"d", b"")]) {
        assert!(change_bytes(&bytes, 0..bytes.len()) > 0);
        let folder = Folder::new();
        for length in 0..bytes.len() {
            let path = folder.write("cut", &bytes[..length]);
            if let Ok(snapshot) = open_with(&path, &ArchiveLimits::default()) {
                // The header of version 1 alone is an archive without files.
                assert!(
                    snapshot.entries.is_empty()
                        || !matches!(test(&snapshot).outcome, TestOutcome::Verified)
                );
            }
        }
    }
}
