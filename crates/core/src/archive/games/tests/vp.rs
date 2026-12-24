//! FreeSpace VP.

use super::*;
use crate::archive::ArchiveError;
use crate::archive::members::test_support::{
    cancel_inside, change_bytes, detail, entry, extract_refusal, opened, refused,
};

const TIME: u32 = 1_000_000_000;

/// A row: a name, and the data of a file or nothing for a folder.
type Row<'a> = (&'a str, &'a [u8]);

/// An archive of version 2 with the data before the list, as the games have
/// it.
fn archive(rows: &[Row<'_>]) -> Vec<u8> {
    let (mut data, mut list) = (Vec::<u8>::new(), Vec::new());
    for (name, bytes) in rows {
        list.extend((16 + data.len() as u32).to_le_bytes());
        list.extend((bytes.len() as u32).to_le_bytes());
        let mut name = name.as_bytes().to_vec();
        name.resize(32, 0);
        list.extend(name);
        list.extend(TIME.to_le_bytes());
        data.extend(*bytes);
    }
    let mut archive = b"VPVP\x02\0\0\0".to_vec();
    archive.extend((16 + data.len() as u32).to_le_bytes());
    archive.extend((rows.len() as u32).to_le_bytes());
    archive.extend(data);
    archive.extend(list);
    archive
}

/// Where row `index` starts in `archive`.
fn row_at(archive: &[u8], index: usize) -> usize {
    u32::from_le_bytes(archive[8..12].try_into().unwrap()) as usize + index * 44
}

#[test]
fn an_archive_opens_with_its_folders_and_dates() {
    let snapshot = direct("sample.vp");
    assert_eq!(snapshot.capabilities.format.id, "freespace-vp");
    assert_eq!(detail(&snapshot, None, "Version").unwrap(), "2");
    holds_the_inputs_in(&snapshot, "data/");
    unverified(&snapshot);
    let checks = detail(&snapshot, None, "Checks").unwrap();
    assert!(checks.contains("no checksum"), "{checks}");

    let (_folder, snapshot) = opened(&archive(&[
        ("data", b""),
        ("a.txt", b"a"),
        ("maps", b""),
        ("b.txt", b"bb"),
        ("..", b""),
        ("maps", b""),
        ("c.txt", b"ccc"),
        ("..", b""),
        ("..", b""),
        ("d.txt", b"dddd"),
    ]));
    assert_eq!(
        names(&snapshot),
        [
            "data/",
            "data/a.txt",
            "data/maps/",
            "data/maps/b.txt",
            "data/maps/c.txt",
            "d.txt"
        ]
    );
    let file = entry(&snapshot, "data/maps/c.txt");
    assert_eq!(file.modified_time.utc_seconds, Some(TIME.into()));
    assert_eq!(file.modified.as_deref(), Some("2001-09-09 01:46:40"));
    assert_eq!(read(&snapshot, file.id).unwrap(), b"ccc");
}

#[test]
fn a_compressed_file_is_named_and_the_others_are_read() {
    let (_folder, snapshot) = opened(&archive(&[
        ("data", b""),
        ("a.pof", b"LZ41 and more"),
        ("b.txt", b"LZ4"),
    ]));
    assert_eq!(read(&snapshot, 2).unwrap(), b"LZ4");
    let verdicts = verdicts(&snapshot);
    assert!(
        verdicts[1].contains("compressed for FreeSpace Open"),
        "{verdicts:?}"
    );
    assert!(snapshot.entries[1].warnings[0].contains("compressed for FreeSpace Open"));
}

#[test]
fn another_version_is_refused_by_name_and_a_text_is_none() {
    let mut bytes = archive(&[("a.txt", b"a")]);
    bytes[4] = 3;
    let error = refused(&bytes);
    assert!(
        matches!(&error, ArchiveError::Unsupported(text) if text.contains("version 3 of VP")),
        "{error:?}"
    );
    let error = refused(b"VPVP is the start of a text and of nothing else.");
    assert!(
        matches!(&error, ArchiveError::Unsupported(text) if !text.contains("of VP")),
        "{error:?}"
    );
}

#[test]
fn a_place_outside_the_archive_is_damage_of_that_file() {
    let good = archive(&[("a.txt", b"a"), ("b.txt", b"b")]);
    let row = row_at(&good, 0);
    // The second place and size overflow 32 bits together.
    for place in [[4, 1], [u32::MAX, u32::MAX], [good.len() as u32, 1]] {
        let mut bytes = good.clone();
        bytes[row..row + 8].copy_from_slice(&place.map(u32::to_le_bytes).concat());
        let (_folder, snapshot) = opened(&bytes);
        assert!(snapshot.warnings[0].contains("the data of 1 file"));
        let report = test(&snapshot);
        assert_eq!(report.damaged, 1, "{report:?}");
        assert_eq!(read(&snapshot, 1).unwrap(), b"b");
    }
}

#[test]
fn a_list_that_is_cut_or_too_long_is_refused() {
    let whole = archive(&[("a.txt", b"a"), ("b.txt", b"b")]);
    for bytes in [
        super::bytes("bad-vp-offset.vp"),
        whole[..whole.len() - 1].to_vec(),
        whole[..14].to_vec(),
        {
            let mut bytes = whole.clone();
            bytes[12..16].fill(0xff);
            bytes
        },
        {
            // The list would be in the header.
            let mut bytes = whole.clone();
            bytes[8..12].copy_from_slice(&4_u32.to_le_bytes());
            bytes
        },
    ] {
        let error = refused(&bytes);
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{error:?}"
        );
    }
}

#[test]
fn folders_that_do_not_agree_end_the_list_with_a_warning() {
    let (_folder, snapshot) = opened(&archive(&[("a.txt", b"a"), ("..", b""), ("b.txt", b"b")]));
    assert_eq!(names(&snapshot), ["a.txt"]);
    assert!(
        snapshot.warnings[0].contains("row 2 of its list closes a folder that is not open"),
        "{:?}",
        snapshot.warnings
    );
    assert!(matches!(
        refused(&archive(&[("..", b"")])),
        ArchiveError::InvalidArchive(_)
    ));
    // A folder without an end is not damage: the list ends there.
    let (_folder, snapshot) = opened(&archive(&[("data", b""), ("a.txt", b"a")]));
    assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);

    let (_folder, snapshot) = opened(&archive(&[("deep", b"" as &[u8]); 100]));
    assert_eq!(snapshot.entries.len(), 64);
    assert!(snapshot.warnings[0].contains("too many folders"));
}

#[test]
fn hostile_and_repeated_names_stay_in_the_folder() {
    for name in ["../up.txt", "/root.txt", "..\\up.txt", "C:\\up.txt"] {
        let (_folder, snapshot) = opened(&archive(&[(name, b"a")]));
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{name}: {error:?}"
        );
    }
    let (_folder, snapshot) = opened(&archive(&[("a.txt", b"a"), ("a.txt", b"b")]));
    assert_eq!(read(&snapshot, 0).unwrap(), b"a");
    assert_eq!(read(&snapshot, 1).unwrap(), b"b");
    let error = extract_refusal(&snapshot);
    assert!(
        matches!(error, ArchiveError::PathCollision { .. }),
        "{error:?}"
    );
}

#[test]
fn cancel_works_inside_a_large_file() {
    let large = vec![7; 3 << 20];
    let (_folder, snapshot) = opened(&archive(&[("large.bin", &large)]));
    cancel_inside(&snapshot, 0, 100_000);
}

#[test]
fn changed_bytes_are_refused_or_read_within_the_limits() {
    let original = bytes("sample.vp");
    let list = row_at(&original, 0);
    assert!(change_bytes(&original, (0..16).chain(list..original.len())) > 0);
}
