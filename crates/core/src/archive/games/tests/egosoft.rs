//! Catalogs and packed files of Egosoft's X games.

use std::io::Write;
use std::path::Path;

use md5::{Digest as _, Md5};

use super::*;
use crate::archive::members::hex;
use crate::archive::members::test_support::{
    cancel_inside, change_bytes, detail, entry, extract_refusal, opened, refused,
};
use crate::archive::registry::builtin_registry;
use crate::archive::source::{
    OpenRequest, SidecarPolicy, SidecarReference, TraversalBudget, TraversalLimits,
};
use crate::archive::{ArchiveError, CancellationToken, FilenamePolicy};

const TIME: u32 = 946_684_800;

/// The masked list of X2 and X3, which its own text is, too.
fn masked(text: &[u8]) -> Vec<u8> {
    let bytes = text.iter().enumerate();
    bytes
        .map(|(at, byte)| byte ^ 0xdb_u8.wrapping_add(at as u8))
        .collect()
}

/// A catalog of X2 and X3 and its data.
fn old(files: &[(&str, &[u8])]) -> [Vec<u8>; 2] {
    let mut list = String::from("another name.dat\n");
    let mut data = Vec::new();
    for (path, bytes) in files {
        list.push_str(&format!("{path} {}\n", bytes.len()));
        data.extend(bytes.iter().map(|byte| byte ^ 0x33));
    }
    [masked(list.as_bytes()), data]
}

/// A catalog of X4 and its data.
fn new(files: &[(&str, &[u8])]) -> [Vec<u8>; 2] {
    let mut list = String::new();
    let mut data = Vec::new();
    for (path, bytes) in files {
        let sum = hex(&Md5::digest(bytes));
        list.push_str(&format!("{path} {} {TIME} {sum}\n", bytes.len()));
        data.extend(*bytes);
    }
    [list.into_bytes(), data]
}

fn write(folder: &Folder, [list, data]: &[Vec<u8>; 2]) -> PathBuf {
    folder.write("01.dat", data);
    folder.write("01.cat", list)
}

fn open(path: &Path) -> Result<ArchiveSnapshot, ArchiveError> {
    open_with(path, &ArchiveLimits::default())
}

fn open_pair(pair: &[Vec<u8>; 2]) -> (Folder, ArchiveSnapshot) {
    let folder = Folder::new();
    let snapshot = open(&write(&folder, pair)).unwrap();
    (folder, snapshot)
}

/// `body` in a gzip stream that is masked with `mask`.
fn packed(body: &[u8], mask: u8) -> Vec<u8> {
    let builder = flate2::GzBuilder::new().mtime(TIME);
    let mut encoder = builder.write(Vec::new(), flate2::Compression::default());
    encoder.write_all(body).unwrap();
    let mut packed = vec![0xc8];
    packed.extend(encoder.finish().unwrap());
    packed.iter().map(|byte| byte ^ mask).collect()
}

#[test]
fn catalogs_of_both_kinds_open_with_their_data() {
    let snapshot = direct("x3.cat");
    assert_eq!(snapshot.capabilities.format.id, "egosoft-cat");
    assert_eq!(detail(&snapshot, None, "Games").unwrap(), "X2 and X3");
    // Another name than the one that is read.
    let named = detail(&snapshot, None, "Data file named in the catalog");
    assert_eq!(named.unwrap(), "01.dat");
    holds_the_inputs(&snapshot);
    unverified(&snapshot);

    let snapshot = direct("x4.cat");
    assert_eq!(snapshot.capabilities.format.id, "egosoft-cat");
    assert_eq!(
        detail(&snapshot, None, "Games").unwrap(),
        "X Rebirth and X4"
    );
    holds_the_inputs(&snapshot);
    all_verified(&snapshot);
    let file = entry(&snapshot, "text/readme.txt");
    assert_eq!(file.modified_time.utc_seconds, Some(TIME.into()));
    let place = detail(&snapshot, Some(file.id), "Data starts at").unwrap();
    assert_eq!(place, "byte 0 of “x4.dat”");
}

#[test]
fn paths_with_spaces_and_line_ends_of_windows_are_read() {
    let files: [(&str, &[u8]); 3] = [
        ("a b/c d.xml", b"one"),
        ("types\\T Ships.pck", b""),
        ("last 12 34", b"two"),
    ];
    for mut pair in [old(&files), new(&files)] {
        let (_folder, snapshot) = open_pair(&pair);
        assert_eq!(
            names(&snapshot),
            ["a b/c d.xml", "types/T Ships.pck", "last 12 34"]
        );
        assert_eq!(read(&snapshot, 2).unwrap(), b"two");
        if pair[0].starts_with(b"a b") {
            let text = String::from_utf8(pair[0].clone()).unwrap();
            pair[0] = text.replace('\n', "\r\n").into_bytes();
            let (_folder, snapshot) = open_pair(&pair);
            assert_eq!(read(&snapshot, 2).unwrap(), b"two");
            all_verified(&snapshot);
        }
    }
}

/// Files that end in `.cat` belong to many programs. One is a catalog only
/// when all of its lines are.
#[test]
fn a_file_with_another_line_is_no_catalog() {
    let [list, data] = new(&[("a.xml", b"one"), ("b.xml", b"two")]);
    let text = String::from_utf8(list).unwrap();
    let line = |line: &str| format!("{text}{line}\n").into_bytes();
    let sum = "0".repeat(32);
    for (list, reason) in [
        (line("c.xml 3 1"), "no MD5"),
        (
            line(&format!("c.xml 3 1 {}", "0".repeat(31))),
            "a short MD5",
        ),
        (
            line(&format!("c.xml 3 1 {}g", "0".repeat(31))),
            "an MD5 of other letters",
        ),
        (line(&format!("c.xml -3 1 {sum}")), "a size below zero"),
        (line(&format!("c.xml +3 1 {sum}")), "a size with a sign"),
        (line(&format!("3 1 {sum}")), "no path"),
        (
            line(&format!("c\u{1}.xml 3 1 {sum}")),
            "a path that is no text",
        ),
        (
            line(&format!("c.xml {} 1 {sum}", u64::MAX)),
            "sizes past 64 bits",
        ),
        (b"0\x82\x1a\x05\x06\x09".to_vec(), "a catalog of Windows"),
        (b"cat: \"a program\"\n".to_vec(), "a text"),
        (Vec::new(), "nothing"),
        (
            masked(b"01.dat\na.xml 3\nb.xml\n"),
            "a masked line without a size",
        ),
        (
            masked(b"01.dat\na.xml 3x\n"),
            "a masked line with another size",
        ),
        (
            masked(b"01.txt\na.xml 3\n"),
            "a masked list with another first line",
        ),
    ] {
        let folder = Folder::new();
        let error = open(&write(&folder, &[list, data.clone()])).unwrap_err();
        assert!(
            matches!(error, ArchiveError::Unsupported(_)),
            "{reason}: {error:?}"
        );
    }
    // The first line fits, and the rest is something else and has no end.
    let folder = Folder::new();
    let long = [text.as_bytes(), &[b'x'; 3 << 20]].concat();
    let error = open(&write(&folder, &[long, data.clone()])).unwrap_err();
    assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
    // A list of files with their MD5 that another program wrote.
    let folder = Folder::new();
    let path = folder.write("files.txt", text.as_bytes());
    assert!(matches!(open(&path), Err(ArchiveError::Unsupported(_))));
}

/// The name in the first line never chooses a file.
#[test]
fn a_missing_data_file_is_asked_for_by_the_name_of_the_catalog() {
    let files: [(&str, &[u8]); 1] = [("a.xml", b"one")];
    for pair in [old(&files), new(&files)] {
        let folder = Folder::new();
        folder.write("another name.dat", &pair[1]);
        let path = folder.write("01.CAT", &pair[0]);
        let error = open(&path).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::MissingSidecar { kind, reference, .. }
                if kind == "data file" && reference == "01.dat"),
            "{error:?}"
        );
        // The user has it in another folder and with another name.
        let elsewhere = Folder::new();
        let chosen = elsewhere.write("data", &pair[1]);
        let mut sidecars = SidecarPolicy::siblings_of(&path);
        sidecars.approve(&SidecarReference::Stored("01.dat".into()), chosen);
        let (policy, limits) = (FilenamePolicy::default(), ArchiveLimits::default());
        let budget = TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
        let mut request = OpenRequest::new(&policy, &limits, &budget);
        request.sidecars = Some(&sidecars);
        let snapshot = builtin_registry().open_request(&path, &request).unwrap();
        assert_eq!(read(&snapshot, 0).unwrap(), b"one");
        // Whatever the case of its name.
        folder.write("01.Dat", &pair[1]);
        assert_eq!(read(&open(&path).unwrap(), 0).unwrap(), b"one");
    }
}

#[test]
fn data_that_is_cut_belongs_to_the_files_at_the_end() {
    let files: [(&str, &[u8]); 3] = [("a", b"one"), ("b", b"two"), ("c", b"three")];
    for mut pair in [old(&files), new(&files)] {
        pair[1].truncate(8);
        let (_folder, snapshot) = open_pair(&pair);
        assert!(
            snapshot.warnings[0].contains("the data of 1 file is not all in “01.dat”"),
            "{:?}",
            snapshot.warnings
        );
        assert_eq!(read(&snapshot, 1).unwrap(), b"two");
        assert!(read(&snapshot, 2).is_err());
        assert_eq!(test(&snapshot).damaged, 1);
        // More data than the list has is not an error of a file.
        pair[1].resize(20, 0);
        let (_folder, snapshot) = open_pair(&pair);
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
        let more = snapshot.session.unlisted_part().unwrap();
        assert!(more.starts_with("9 bytes at the end of “01.dat”"), "{more}");
    }
}

#[test]
fn a_changed_byte_does_not_match_the_md5() {
    let mut pair = new(&[("a", b"one"), ("b", b"two")]);
    pair[1][4] ^= 1;
    let (_folder, snapshot) = open_pair(&pair);
    assert_eq!(read(&snapshot, 0).unwrap(), b"one");
    let error = read(&snapshot, 1).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::InvalidArchive(text) if text.contains("MD5")),
        "{error:?}"
    );
    // An MD5 of zeros stands for none.
    let zero = "0".repeat(32);
    let list = format!("a 3 1 {zero}\nb 0 0 {zero}\n").into_bytes();
    let (_folder, snapshot) = open_pair(&[list, b"one".to_vec()]);
    let checks = detail(&snapshot, None, "Checks").unwrap();
    assert!(checks.starts_with("1 file has no MD5."), "{checks}");
    assert_eq!(read(&snapshot, 0).unwrap(), b"one");
    let meaning = detail(&snapshot, Some(1), "Meaning").unwrap();
    assert!(meaning.contains("remove a file"), "{meaning}");
}

/// A long list is read in pieces, and a line can lie in two of them.
#[test]
fn a_long_list_is_read_whole() {
    let paths: Vec<String> = (0..20_000)
        .map(|n| format!("folder/file {n}.xml"))
        .collect();
    let files: Vec<(&str, &[u8])> = paths
        .iter()
        .map(|path| (path.as_str(), &b"x"[..]))
        .collect();
    for pair in [old(&files), new(&files)] {
        assert!(pair[0].len() > 400_000);
        let (_folder, snapshot) = open_pair(&pair);
        assert_eq!(names(&snapshot), paths);
        assert_eq!(read(&snapshot, 19_999).unwrap(), b"x");
    }
}

#[test]
fn hostile_and_repeated_names_stay_in_the_folder() {
    for name in ["../up.txt", "/root.txt", "..\\up.txt", "C:\\up.txt"] {
        let (_folder, snapshot) = open_pair(&old(&[(name, b"a")]));
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{name}: {error:?}"
        );
    }
    let (_folder, snapshot) = open_pair(&new(&[("a", b"a"), ("a", b"b")]));
    assert_eq!(read(&snapshot, 1).unwrap(), b"b");
    let error = extract_refusal(&snapshot);
    assert!(
        matches!(error, ArchiveError::PathCollision { .. }),
        "{error:?}"
    );
}

/// The games keep no name in a packed file. Its kind shows in what it holds.
#[test]
fn a_packed_file_opens_with_the_name_the_games_give_it() {
    let snapshot = direct("masked.pck");
    assert_eq!(snapshot.capabilities.format.id, "egosoft-pck");
    assert_eq!(names(&snapshot), ["masked.txt"]);
    assert_eq!(read(&snapshot, 0).unwrap(), input("text/readme.txt"));
    all_verified(&snapshot);

    // A program that packs for the games can leave the name in the stream.
    let mut encoder = flate2::GzBuilder::new()
        .filename("inside.xml")
        .write(vec![0xc8], flate2::Compression::default());
    encoder.write_all(b"text").unwrap();
    let named: Vec<u8> = encoder.finish().unwrap().iter().map(|b| b ^ 9).collect();
    let (_folder, snapshot) = opened(&named);
    assert_eq!(read(&snapshot, 0).unwrap(), b"text");

    let binary = [&b"BOB1"[..], &[0; 100]].concat();
    let folder = Folder::new();
    for (name, body, expected) in [
        (
            "0001-L044.pck",
            &b"\xef\xbb\xbf<?xml version=\"1.0\"?>"[..],
            "0001-L044.xml",
        ),
        ("TShips.PCK", b"// a table\r\n1;2;\r\n", "TShips.txt"),
        ("sky.pck", b"DDS |\0\0\0", "sky.dds"),
        ("ship.pbd", b"/ a model", "ship.bod"),
        ("ship.pbb", &binary, "ship.bob"),
        ("other.pck", &binary, "other.pck.out"),
        ("plain", b"text", "plain.out"),
    ] {
        for bytes in [
            packed(body, 0x5a),
            packed(body, 0),
            packed(body, 0)[1..].to_vec(),
        ] {
            let snapshot = open(&folder.write(name, &bytes)).unwrap();
            assert_eq!(names(&snapshot), [expected], "{name}");
            assert_eq!(read(&snapshot, 0).unwrap(), body);
            let time = snapshot.entries[0].modified_time.utc_seconds;
            assert_eq!(time, Some(TIME.into()));
            all_verified(&snapshot);
        }
    }
}

#[test]
fn a_packed_file_that_is_cut_or_changed_is_damaged() {
    let good = packed(&input("data/big.bin"), 0x77);
    let mut changed = good.clone();
    changed[1000] ^= 0x10;
    let mut sum = good.clone();
    let at = sum.len() - 8;
    sum[at] ^= 1;
    for bytes in [changed, sum, good[..good.len() - 20].to_vec()] {
        let (_folder, snapshot) = opened(&bytes);
        assert!(read(&snapshot, 0).is_err());
        assert_eq!(test(&snapshot).damaged, 1);
    }
    let error = refused(&good[..20]);
    assert!(
        matches!(error, ArchiveError::InvalidArchive(_)),
        "{error:?}"
    );
    // Only the first bytes decide, and these are not those of a stream.
    for (at, bit) in [(1, 1), (2, 1), (3, 1), (4, 0x20)] {
        let mut other = good.clone();
        other[at] ^= bit;
        assert!(matches!(refused(&other), ArchiveError::Unsupported(_)));
    }
}

#[test]
fn cancel_works_inside_a_large_file() {
    let large = vec![7; 3 << 20];
    let (_folder, snapshot) = open_pair(&old(&[("large.bin", &large)]));
    cancel_inside(&snapshot, 0, 100_000);
    let (_folder, snapshot) = opened(&packed(&large, 0x5a));
    cancel_inside(&snapshot, 0, 100_000);
}

#[test]
fn changed_bytes_are_refused_or_read_within_the_limits() {
    let original = packed(&input("text/readme.txt"), 0x5a);
    assert!(change_bytes(&original, 0..original.len()) > 0);
    // Every byte of a list, with the data beside it.
    for name in ["x3", "x4"] {
        let folder = Folder::new();
        folder.write("01.dat", &bytes(&format!("{name}.dat")));
        let list = bytes(&format!("{name}.cat"));
        let mut opened = 0;
        for at in 0..list.len() {
            for mask in [1, 0x80, 0xff] {
                let mut list = list.clone();
                list[at] ^= mask;
                if let Ok(snapshot) = open(&folder.write("01.cat", &list)) {
                    test(&snapshot);
                    opened += 1;
                }
            }
        }
        assert!(opened > 0);
    }
}
