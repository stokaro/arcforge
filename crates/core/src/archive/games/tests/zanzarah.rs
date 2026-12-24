//! Zanzarah PAK, which has no signature.

use super::*;
use crate::archive::ArchiveError;
use crate::archive::members::test_support::{
    cancel_inside, change_bytes, detail, extract_refusal, opened, refused,
};

const FIRST: [u8; 4] = [1, 1, 0, 0];
const LAST: [u8; 4] = [2, 2, 0, 0];

/// An archive whose blocks have the bytes given for them.
fn blocks(files: &[(&[u8], Vec<u8>)]) -> Vec<u8> {
    let (mut table, mut data) = (Vec::new(), Vec::new());
    for (name, block) in files {
        table.extend((name.len() as u32).to_le_bytes());
        table.extend(*name);
        table.extend((data.len() as u32).to_le_bytes());
        table.extend((block.len() as u32).to_le_bytes());
        data.extend(block);
    }
    let count = (files.len() as u32).to_le_bytes();
    [&[0; 4][..], &count, &table, &data].concat()
}

fn archive(files: &[(&str, &[u8])]) -> Vec<u8> {
    let files: Vec<(&[u8], Vec<u8>)> = files
        .iter()
        .map(|(name, data)| (name.as_bytes(), [&FIRST, *data, &LAST].concat()))
        .collect();
    blocks(&files)
}

#[test]
fn an_archive_opens_by_its_list_whatever_its_name() {
    let snapshot = direct("zanzarah.pak");
    assert_eq!(snapshot.capabilities.format.id, "zanzarah");
    holds_the_inputs(&snapshot);
    unverified(&snapshot);
    let checks = detail(&snapshot, None, "Checks").unwrap();
    assert!(checks.contains("no checksum"), "{checks}");
    // The file here is named "test".
    let (_folder, snapshot) = opened(&bytes("zanzarah.pak"));
    assert_eq!(snapshot.capabilities.format.id, "zanzarah");
}

/// One block without the number at its end shows that it belongs to the files.
#[test]
fn the_number_at_the_end_is_cut_only_when_every_block_has_it() {
    let (_folder, snapshot) = opened(&archive(&[("a", b"one"), ("b", b"")]));
    assert_eq!(read(&snapshot, 0).unwrap(), b"one");
    assert_eq!(read(&snapshot, 1).unwrap(), b"");

    let (_folder, snapshot) = opened(&blocks(&[
        (b"a", [&FIRST[..], b"one", &LAST].concat()),
        (b"b", [&FIRST[..], b"two"].concat()),
        (b"c", FIRST.to_vec()),
    ]));
    assert_eq!(read(&snapshot, 0).unwrap(), b"one\x02\x02\0\0");
    assert_eq!(read(&snapshot, 1).unwrap(), b"two");
    assert_eq!(read(&snapshot, 2).unwrap(), b"");
}

#[test]
fn a_block_that_does_not_start_as_the_others_is_damaged() {
    let (_folder, snapshot) = opened(&blocks(&[
        (b"a", [&FIRST[..], b"one"].concat()),
        (b"b", b"other".to_vec()),
    ]));
    assert_eq!(read(&snapshot, 0).unwrap(), b"one");
    let error = read(&snapshot, 1).unwrap_err();
    assert!(
        matches!(error, ArchiveError::InvalidArchive(_)),
        "{error:?}"
    );
}

/// Many files start with zeros. The format is taken only when all of its list
/// fits and the first block starts as it must.
#[test]
fn a_file_whose_list_does_not_fit_is_none() {
    let good = archive(&[("..\\a.txt", b"one"), ("..\\b.txt", b"two")]);
    let change = |at: usize, value: u32| {
        let mut bytes = good.clone();
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        bytes
    };
    let table = 8 + 2 * (12 + 8);
    for (bytes, reason) in [
        (change(0, 1), "a first number that is not zero"),
        (change(4, 0), "no files"),
        (change(4, 3), "more rows than there are"),
        (change(4, u32::MAX), "more rows than the file can have"),
        (change(8, 0), "a path without a length"),
        (change(8, 2000), "a long path"),
        (change(12, 0x0101_0101), "a path that is no text"),
        (change(8 + 12, u32::MAX), "a place outside the file"),
        (change(8 + 16, u32::MAX), "a size outside the file"),
        (change(8 + 16, 3), "a block shorter than its mark"),
        (change(table, 0), "a first block without the mark"),
        (good[..good.len() - 1].to_vec(), "a cut file"),
        (vec![0; 4096], "zeros"),
    ] {
        let error = refused(&bytes);
        assert!(
            matches!(error, ArchiveError::Unsupported(_)),
            "{reason}: {error:?}"
        );
    }
    opened(&good);
}

/// The paths of the games start with one step up, which is not a part of the
/// name. A second one is what it looks like.
#[test]
fn hostile_and_repeated_names_stay_in_the_folder() {
    // Archives of other programs have the other separator.
    let files: [(&str, &[u8]); 2] = [("..\\Data\\a.txt", b"a"), ("../Data/b.txt", b"b")];
    let (_folder, snapshot) = opened(&archive(&files));
    assert_eq!(names(&snapshot), ["Data/a.txt", "Data/b.txt"]);
    for name in ["..\\..\\up.txt", "/root.txt", "C:\\up.txt"] {
        let (_folder, snapshot) = opened(&archive(&[(name, b"a")]));
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{name}: {error:?}"
        );
    }
    let (_folder, snapshot) = opened(&archive(&[("a.txt", b"a"), ("..\\a.txt", b"b")]));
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
    let original = bytes("zanzarah.pak");
    assert!(change_bytes(&original, 0..180) > 0);
}
