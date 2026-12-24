//! Maps of Quake, GoldSrc and the Source engine.

use super::*;
use crate::archive::ArchiveError;
use crate::archive::members::test_support::{
    cancel_inside, change_bytes, detail, entry, extract_refusal, opened, refused,
};

const ENTITIES: &[u8] = b"{\n\"classname\" \"worldspawn\"\n}\n\0";

/// A Quake or GoldSrc map with the lumps `given`, in the order of their
/// numbers, and what follows them.
fn old(version: u32, given: &[(usize, &[u8])], after: &[u8]) -> Vec<u8> {
    let (mut table, mut data) = (Vec::new(), Vec::new());
    for index in 0..15 {
        let lump = given.iter().find(|(number, _)| *number == index);
        let lump = lump.map_or(&[][..], |(_, bytes)| bytes);
        table.extend((124 + data.len() as u32).to_le_bytes());
        table.extend((lump.len() as u32).to_le_bytes());
        data.extend(lump);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    [&version.to_le_bytes()[..], &table, &data, after].concat()
}

/// A lump of a Source map: its number, version, mark and bytes.
type Lump<'a> = (usize, u32, u32, &'a [u8]);

fn source_rows(given: &[Lump<'_>]) -> (Vec<[u32; 4]>, Vec<u8>) {
    let (mut rows, mut data) = (vec![[0; 4]; 64], Vec::new());
    for &(index, version, mark, bytes) in given {
        rows[index] = [1036 + data.len() as u32, bytes.len() as u32, version, mark];
        data.extend(bytes);
    }
    (rows, data)
}

fn source_map(rows: &[[u32; 4]], data: &[u8]) -> Vec<u8> {
    let mut bytes = b"VBSP\x14\0\0\0".to_vec();
    bytes.extend(rows.iter().flatten().flat_map(|word| word.to_le_bytes()));
    bytes.extend(7_u32.to_le_bytes());
    bytes.extend(data);
    bytes
}

fn source(given: &[Lump<'_>]) -> Vec<u8> {
    let (rows, data) = source_rows(given);
    source_map(&rows, &data)
}

#[test]
fn a_map_lists_its_lumps_under_names_that_say_what_they_are() {
    let snapshot = direct("goldsrc.bsp");
    assert_eq!(snapshot.capabilities.format.id, "bsp");
    assert_eq!(names(&snapshot), ["00-entities.txt"]);
    assert_eq!(detail(&snapshot, None, "Version").unwrap(), "30 (GoldSrc)");
    let text = read(&snapshot, 0).unwrap();
    assert!(text.starts_with(b"{\n\"classname\" \"worldspawn\""));

    let snapshot = direct("source.bsp");
    assert_eq!(names(&snapshot), ["00-entities.txt", "40-pakfile.zip"]);
    assert_eq!(detail(&snapshot, None, "Version").unwrap(), "20 (Source)");
    assert_eq!(detail(&snapshot, None, "Map revision").unwrap(), "1");
    assert!(read(&snapshot, 1).unwrap().starts_with(b"PK\x03\x04"));
}

#[test]
fn every_lump_of_both_kinds_has_a_name_of_its_own() {
    let planes = [1; 40];
    let rows = [2; 6720];
    let mut given: Vec<(usize, &[u8])> = (2..15).map(|index| (index, &rows[..])).collect();
    given.extend([(0, ENTITIES), (1, &planes[..])]);
    let (_folder, snapshot) = opened(&old(29, &given, b""));
    assert_eq!(detail(&snapshot, None, "Version").unwrap(), "29 (Quake)");
    let listed = names(&snapshot);
    assert_eq!(listed.len(), 15);
    assert_eq!(listed[1], "01-planes.lmp");
    assert_eq!(listed[14], "14-models.lmp");
    assert_eq!(read(&snapshot, 1).unwrap(), planes);

    let lump = [3; 5];
    let given: Vec<Lump<'_>> = (0..64).map(|index| (index, 0, 0, &lump[..])).collect();
    let (_folder, snapshot) = opened(&source(&given));
    let listed = names(&snapshot);
    assert_eq!(listed.len(), 64);
    // The same number is another lump in another version of the engine.
    assert_eq!(listed[22], "22.lmp");
    assert_eq!(listed[35], "35-gamelump.lmp");
    assert_eq!(listed[40], "40-pakfile.zip");
    assert_eq!(listed[63], "63-disp-multiblend.lmp");
}

/// Reading a lump proves its size and nothing else.
#[test]
fn a_test_says_that_there_is_no_checksum() {
    let snapshot = direct("source.bsp");
    unverified(&snapshot);
    let checks = detail(&snapshot, None, "Checks").unwrap();
    assert!(checks.contains("no checksum"), "{checks}");
}

#[test]
fn swapped_entities_and_planes_keep_their_names() {
    let planes = [1; 20];
    let (_folder, snapshot) = opened(&old(30, &[(0, &planes), (1, ENTITIES)], b""));
    assert_eq!(names(&snapshot), ["00-planes.lmp", "01-entities.txt"]);
    assert_eq!(read(&snapshot, 1).unwrap(), ENTITIES);
}

fn added(rows: &[(&str, u32, u32)], data: &[u8]) -> Vec<u8> {
    let mut bytes = b"BSPX".to_vec();
    bytes.extend((rows.len() as u32).to_le_bytes());
    for (name, at, size) in rows {
        let mut name = name.as_bytes().to_vec();
        name.resize(24, 0);
        bytes.extend(name);
        bytes.extend(at.to_le_bytes());
        bytes.extend(size.to_le_bytes());
    }
    bytes.extend(data);
    bytes
}

#[test]
fn lumps_that_a_compiler_adds_behind_the_others_are_listed() {
    let end = old(29, &[(0, ENTITIES)], b"").len() as u32;
    let rows = [
        ("BRUSHLIST", end + 8 + 64, 4),
        ("../../RGB", end + 8 + 64, 5000),
    ];
    let bytes = old(29, &[(0, ENTITIES)], &added(&rows, b"list"));
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(
        names(&snapshot),
        [
            "00-entities.txt",
            "bspx/BRUSHLIST.lmp",
            "bspx/../../RGB.lmp"
        ]
    );
    assert_eq!(read(&snapshot, 1).unwrap(), b"list");
    let error = read(&snapshot, 2).unwrap_err();
    assert!(
        matches!(error, ArchiveError::InvalidArchive(_)),
        "{error:?}"
    );
    let error = extract_refusal(&snapshot);
    assert!(
        matches!(error, ArchiveError::UnsafeEntryPath { .. }),
        "{error:?}"
    );

    // The rows are cut, and the number is not one of a map.
    let (_folder, snapshot) = opened(&bytes[..bytes.len() - 40]);
    assert_eq!(names(&snapshot).len(), 1);
    assert!(snapshot.warnings[0].contains("added lumps is cut short"));
    let mut many = old(29, &[(0, ENTITIES)], b"BSPX");
    many.extend(u32::MAX.to_le_bytes());
    let (_folder, snapshot) = opened(&many);
    assert_eq!(names(&snapshot).len(), 1);
    assert!(snapshot.warnings[0].contains("4294967295"));
}

#[test]
fn two_added_lumps_with_one_name_are_both_listed() {
    let end = old(29, &[(0, ENTITIES)], b"").len() as u32;
    let rows = [("SAME", end + 72, 1), ("SAME", end + 73, 1)];
    let (_folder, snapshot) = opened(&old(29, &[(0, ENTITIES)], &added(&rows, b"ab")));
    assert_eq!(read(&snapshot, 1).unwrap(), b"a");
    assert_eq!(read(&snapshot, 2).unwrap(), b"b");
    let error = extract_refusal(&snapshot);
    assert!(
        matches!(error, ArchiveError::PathCollision { .. }),
        "{error:?}"
    );
}

/// The first four bytes are a small number, so the table has to agree.
#[test]
fn a_file_that_only_starts_like_a_map_is_none() {
    let good = old(30, &[(0, ENTITIES), (1, &[0; 40])], b"");
    let change = |at: usize, value: u32| {
        let mut bytes = good.clone();
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        bytes
    };
    let mut far = old(30, &[(0, ENTITIES)], b"");
    far[4..8].copy_from_slice(&4000_u32.to_le_bytes());
    for (bytes, reason) in [
        (change(0, 31), "another version"),
        (change(4, 100), "a lump in the header"),
        (far, "nothing after the header"),
        (change(8, 60), "lumps that overlap"),
        (change(8, 0), "no entities"),
        (change(16, 39), "half a plane"),
        (good[..100].to_vec(), "half a header"),
        ([&[30, 0, 0, 0][..], &[0; 600]].concat(), "zeros"),
        (b"VBSP is the format of a map.".to_vec(), "a text"),
    ] {
        let error = refused(&bytes);
        assert!(
            matches!(&error, ArchiveError::Unsupported(text) if !text.contains("map")),
            "{reason}: {error:?}"
        );
    }
    opened(&good);
}

#[test]
fn a_compressed_lump_is_unpacked_to_the_size_in_the_table() {
    let snapshot = direct("source-lzma.bsp");
    let lump = entry(&snapshot, "00-entities.txt");
    assert_eq!(lump.size, ENTITIES.len() as u64);
    assert_eq!(lump.container.codec.as_deref(), Some("lzma"));
    assert_eq!(read(&snapshot, 0).unwrap(), ENTITIES);
    unverified(&snapshot);
}

/// Every one of these is damage of one lump, and the ZIP is still read.
#[test]
fn a_compressed_lump_whose_header_does_not_fit_is_damaged() {
    let good = bytes("source-lzma.bsp");
    // The size in the table, the name, the size, the packed size, the
    // properties, and the data.
    for (at, unread) in [
        (8 + 12, false),
        (1036, true),
        (1036 + 4, false),
        (1036 + 8 + 1, false),
        (1036 + 12, false),
        (1036 + 17 + 6, false),
    ] {
        let mut changed = good.clone();
        changed[at] ^= 0xff;
        let (_folder, snapshot) = opened(&changed);
        let error = read(&snapshot, 0).unwrap_err();
        assert!(
            match &error {
                ArchiveError::Unsupported(text) => unread && text.contains("does not know"),
                ArchiveError::InvalidArchive(_) => !unread,
                _ => false,
            },
            "{at}: {error:?}"
        );
        assert!(read(&snapshot, 1).unwrap().starts_with(b"PK"), "{at}");
    }
}

/// The window that a lump asks for counts only as far as the lump is long.
#[test]
fn a_large_window_takes_no_more_memory_than_the_lump() {
    let mut huge = bytes("source-lzma.bsp");
    huge[1036 + 13..1036 + 17].fill(0xff);
    let (_folder, snapshot) = opened(&huge);
    assert_eq!(read(&snapshot, 0).unwrap(), ENTITIES);
}

#[test]
fn a_lump_with_an_unknown_mark_is_named_and_the_others_are_read() {
    let (_folder, snapshot) = opened(&source(&[
        (0, 0, 0, ENTITIES),
        (1, 7, 0, &[0; 20]),
        (3, 0, 0xffff, b"what is this"),
    ]));
    assert_eq!(read(&snapshot, 0).unwrap(), ENTITIES);
    assert_eq!(detail(&snapshot, Some(1), "Lump version").unwrap(), "7");
    let verdicts = verdicts(&snapshot);
    assert!(verdicts[2].contains("does not know"), "{verdicts:?}");
}

#[test]
fn the_table_order_of_left_4_dead_2_is_refused_by_name() {
    let (mut rows, data) = source_rows(&[(0, 0, 0, ENTITIES), (7, 1, 0, b"faces")]);
    for row in &mut rows {
        *row = [row[2], row[0], row[1], row[3]];
    }
    let error = refused(&source_map(&rows, &data));
    assert!(
        matches!(&error, ArchiveError::Unsupported(text) if text.contains("Left 4 Dead 2")),
        "{error:?}"
    );
}

#[test]
fn a_cut_map_keeps_the_lumps_before_the_cut() {
    let whole = source(&[(0, 0, 0, ENTITIES), (7, 1, 0, b"faces")]);
    let (_folder, snapshot) = opened(&whole[..whole.len() - 1]);
    assert_eq!(read(&snapshot, 0).unwrap(), ENTITIES);
    let error = read(&snapshot, 1).unwrap_err();
    assert!(
        matches!(error, ArchiveError::InvalidArchive(_)),
        "{error:?}"
    );
    assert!(snapshot.warnings[0].contains("damaged"));

    let whole = old(29, &[(0, ENTITIES), (1, &[1; 40])], b"");
    let (_folder, snapshot) = opened(&whole[..whole.len() - 1]);
    assert_eq!(read(&snapshot, 0).unwrap(), ENTITIES);
    assert!(read(&snapshot, 1).is_err());
    assert!(snapshot.warnings[0].contains("cut short"));

    for cut in [1036, 700] {
        let error = refused(&source(&[(0, 0, 0, ENTITIES)])[..cut]);
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{error:?}"
        );
    }
    // A place that no file has.
    let mut far = source(&[(0, 0, 0, ENTITIES), (1, 0, 0, &[0; 20])]);
    far[8 + 16..8 + 24].fill(0xff);
    let (_folder, snapshot) = opened(&far);
    assert!(read(&snapshot, 1).is_err());
}

#[test]
fn cancel_works_inside_a_large_lump() {
    let large = vec![b'{'; 3 << 20];
    let (_folder, snapshot) = opened(&source(&[(0, 0, 0, &large)]));
    cancel_inside(&snapshot, 0, 100_000);
}

#[test]
fn changed_and_cut_maps_are_refused_or_read_within_the_limits() {
    assert!(change_bytes(&bytes("goldsrc.bsp"), 0..124) > 0);
    assert!(change_bytes(&bytes("source.bsp"), (0..1036).step_by(3)) > 0);
    assert!(change_bytes(&bytes("source-lzma.bsp"), 1036..1036 + 17) > 0);
}
