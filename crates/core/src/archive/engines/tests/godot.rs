//! Godot PCK.

use md5::Md5;

use super::*;
use crate::archive::installers::tests::program;

/// A file of a PCK that is built here.
#[derive(Clone, Copy)]
struct File<'a> {
    path: &'a str,
    data: &'a [u8],
    flags: u32,
    md5: bool,
}

fn file<'a>(path: &'a str, data: &'a [u8]) -> File<'a> {
    File {
        path,
        data,
        flags: 0,
        md5: true,
    }
}

/// A PCK that is written from `start` on, as Godot writes it: before
/// version 3 the list is first and offsets count from the file, and later
/// the list is last.
fn pck_at(start: usize, version: u32, flags: u32, files: &[File<'_>]) -> Vec<u8> {
    let mut list = (files.len() as u32).to_le_bytes().to_vec();
    let mut data = Vec::new();
    for file in files {
        let padded = file.path.len().next_multiple_of(4);
        list.extend((padded as u32).to_le_bytes());
        list.extend(file.path.as_bytes());
        list.resize(list.len() + padded - file.path.len(), 0);
        list.extend((data.len() as u64).to_le_bytes());
        list.extend((file.data.len() as u64).to_le_bytes());
        let md5 = <Md5 as md5::Digest>::digest(file.data);
        list.extend(if file.md5 { md5.into() } else { [0; 16] });
        if version > 1 {
            list.extend(file.flags.to_le_bytes());
        }
        data.extend(file.data);
    }
    let mut bytes = b"GDPC".to_vec();
    for word in [version, 4, 6, 1] {
        bytes.extend(word.to_le_bytes());
    }
    if version == 1 {
        bytes.extend([0; 64]);
        // The offsets of the first version count from the file.
        let base = start + bytes.len() + list.len();
        let mut at = 4;
        for file in files {
            at += 4 + file.path.len().next_multiple_of(4);
            let offset = u64::from_le_bytes(list[at..at + 8].try_into().unwrap());
            change_at(&mut list, at, &(offset + base as u64).to_le_bytes());
            at += 32;
        }
        return [bytes, list, data].concat();
    }
    bytes.extend(flags.to_le_bytes());
    if version == 2 {
        let base = bytes.len() + 8 + 64 + list.len();
        let base = if flags & 2 == 0 { start + base } else { base };
        bytes.extend((base as u64).to_le_bytes());
        bytes.extend([0; 64]);
        return [bytes, list, data].concat();
    }
    let base = bytes.len() + 16 + 64;
    bytes.extend((base as u64).to_le_bytes());
    bytes.extend(((base + data.len()) as u64).to_le_bytes());
    bytes.extend([0; 64]);
    [bytes, data, list].concat()
}

fn pck(files: &[File<'_>]) -> Vec<u8> {
    pck_at(0, 3, 2, files)
}

/// `program` with a PCK after it, its length and the signature.
fn exported(program: &[u8], version: u32) -> Vec<u8> {
    let files = [file("a.txt", b"first"), file("b/c.txt", b"second")];
    let pck = pck_at(program.len(), version, 0, &files);
    [
        program,
        &pck,
        &(pck.len() as u64).to_le_bytes(),
        b"GDPC".as_slice(),
    ]
    .concat()
}

#[test]
fn files_written_by_godot_are_read_and_their_md5_is_compared() {
    for (name, pck, engine) in [
        ("godot3.6.pck", "1", "3.6."),
        ("godot4.0.pck", "2", "4.0."),
        ("godot4.4.1.pck", "2", "4.4.1"),
        ("godot4.6.pck", "3", "4.6."),
        ("godot4.8.pck", "4", "4.8."),
    ] {
        let snapshot = direct(name);
        assert_eq!(snapshot.capabilities.format.id, "godot-pck");
        holds_what_is_recorded(&snapshot, name);
        // The packer of Godot 3 writes zeros in place of each MD5.
        if name == "godot3.6.pck" {
            none_checked(&snapshot);
        } else {
            all_verified(&snapshot);
        }
        assert_eq!(detail(&snapshot, None, "PCK version").unwrap(), pck);
        let version = detail(&snapshot, None, "Godot version").unwrap();
        assert!(version.starts_with(engine), "{name}: {version}");
        assert_eq!(snapshot.session.unlisted_part(), None);
        assert!(snapshot.warnings.is_empty());
    }
}

#[test]
fn an_encrypted_list_is_refused_and_an_encrypted_file_says_so() {
    let error = open_with(
        &fixture("godot4.6-encrypted.pck"),
        &ArchiveLimits::default(),
    );
    let error = error.unwrap_err();
    assert!(
        matches!(&error, ArchiveError::Unsupported(reason) if reason.contains("its list of files is encrypted")),
        "{error:?}"
    );
    let secret = File {
        flags: 1,
        ..file("secret.gd", b"0123456789abcdef")
    };
    let (_folder, snapshot) = opened(&pck(&[file("open.txt", b"open"), secret]));
    let id = entry(&snapshot, "secret.gd").id;
    assert!(entry(&snapshot, "secret.gd").encrypted);
    assert!(!entry(&snapshot, "open.txt").encrypted);
    let error = read(&snapshot, id).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::Unsupported(reason) if reason.contains("The key is not in the PCK")),
        "{error:?}"
    );
    let report = test(&snapshot);
    assert!(matches!(
        verdict(&report, &snapshot, "secret.gd"),
        EntryVerdict::Unsupported { .. }
    ));
    assert!(matches!(
        verdict(&report, &snapshot, "open.txt"),
        EntryVerdict::Verified { bytes: 4 }
    ));
}

#[test]
fn the_entries_of_a_patch_and_of_a_sparse_pck_say_what_they_are() {
    let with = |path, flags| File {
        flags,
        ..file(path, b"")
    };
    let (_folder, snapshot) = opened(&pck(&[
        with("gone.txt", 2),
        with("changed.res", 4),
        with("new.txt", 8),
    ]));
    for (name, reason) in [
        ("gone.txt", "removes the file"),
        ("changed.res", "only the changes"),
        ("new.txt", "does not know (0x8)"),
    ] {
        let error = read(&snapshot, entry(&snapshot, name).id).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::Unsupported(text) if text.contains(reason)),
            "{error:?}"
        );
    }
    for version in [2, 3, 4] {
        let bytes = pck_at(0, version, 4 | 2, &[file("a.txt", b"beside")]);
        let (_folder, snapshot) = opened(&bytes);
        let error = read(&snapshot, 0).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::Unsupported(text) if text.contains("beside it")),
            "{error:?}"
        );
        assert!(detail(&snapshot, None, "Files").is_some());
    }
}

#[test]
fn a_pck_at_the_end_of_a_program_opens_in_place_of_the_program() {
    let linux = [b"\x7fELF\x02\x01\x01".as_slice(), &[0; 57]].concat();
    for front in [program(b"code"), linux] {
        for version in 1..=4 {
            let bytes = exported(&front, version);
            let (_folder, snapshot) = opened(&bytes);
            assert_eq!(snapshot.capabilities.format.id, "godot-pck", "{version}");
            assert_eq!(names(&snapshot), ["a.txt", "b/c.txt"]);
            assert_eq!(read(&snapshot, 1).unwrap(), b"second");
            all_verified(&snapshot);
            assert_eq!(
                detail(&snapshot, None, "PCK starts at").unwrap(),
                format!("byte {}", front.len())
            );
            assert!(snapshot.session.unlisted_part().is_some());
        }
    }
}

#[test]
fn a_pck_in_a_signed_program_is_found_by_its_section() {
    // An export names the section of the PCK. The signature is after it.
    let mut front = program(b"code");
    let unsigned = exported(&front, 4);
    let section = 0x58 + 0xe0;
    let (at, size) = (front.len() as u32, (unsigned.len() - front.len()) as u32);
    change_at(&mut front, section, b"pck\0\0\0\0\0");
    change_at(&mut front, section + 16, &size.to_le_bytes());
    change_at(&mut front, section + 20, &at.to_le_bytes());
    let mut signed = unsigned;
    change_at(&mut signed, 0, &front);
    signed.extend([0x30; 64]);
    let (_folder, snapshot) = opened(&signed);
    assert_eq!(snapshot.capabilities.format.id, "godot-pck");
    assert_eq!(read(&snapshot, 0).unwrap(), b"first");
    // A section with another name, or one that lies outside the file, is no
    // PCK.
    for (at, value) in [(section, b"pckx".as_slice()), (section + 18, &[0xff])] {
        let mut bytes = signed.clone();
        change_at(&mut bytes, at, value);
        let folder = Folder::new();
        let path = folder.write("test", &bytes);
        let format = open_with(&path, &ArchiveLimits::default())
            .map(|snapshot| snapshot.capabilities.format.id);
        assert_ne!(format.ok().as_deref(), Some("godot-pck"));
    }
}

#[test]
fn a_program_with_a_wrong_length_has_no_pck() {
    let whole = exported(&program(b""), 3);
    let length = whole.len() - 12;
    for value in [0, 1, whole.len() as u64, u64::MAX] {
        let mut bytes = whole.clone();
        change_at(&mut bytes, length, &value.to_le_bytes());
        let folder = Folder::new();
        let path = folder.write("test", &bytes);
        if let Ok(snapshot) = open_with(&path, &ArchiveLimits::default()) {
            assert_ne!(snapshot.capabilities.format.id, "godot-pck", "{value}");
        }
    }
}

#[test]
fn a_file_without_an_md5_is_read_and_reported_as_not_checked() {
    let plain = File {
        md5: false,
        ..file("plain.txt", b"nothing to compare")
    };
    let (_folder, snapshot) = opened(&pck(&[plain, file("summed.txt", b"sum")]));
    let report = test(&snapshot);
    assert_eq!((report.verified, report.unverified), (1, 1));
    assert!(entry(&snapshot, "plain.txt").container.checksums.is_empty());
    // It can be read where it is, and the other one cannot, because reading
    // it there would not compare the MD5.
    assert!(snapshot.session.entry_window(0).unwrap().is_some());
    assert!(snapshot.session.entry_window(1).unwrap().is_none());
}

#[test]
fn changed_data_is_damaged_and_the_next_file_is_still_read() {
    let mut bytes = pck(&[file("a.txt", b"first"), file("b.txt", b"second")]);
    let at = bytes.windows(5).position(|part| part == b"first").unwrap();
    bytes[at] ^= 1;
    let (_folder, snapshot) = opened(&bytes);
    let report = test(&snapshot);
    assert!(
        matches!(verdict(&report, &snapshot, "a.txt"), EntryVerdict::Damaged { reason } if reason.contains("MD5"))
    );
    assert!(matches!(
        verdict(&report, &snapshot, "b.txt"),
        EntryVerdict::Verified { bytes: 6 }
    ));
}

#[test]
fn wrong_numbers_are_refused_before_the_list_is_read() {
    let good = pck(&[file("a.txt", b"first")]);
    let list = good.len() - (4 + 4 + 8 + 8 + 8 + 16 + 4);
    let with = |at: usize, value: &[u8]| {
        let mut bytes = good.clone();
        change_at(&mut bytes, at, value);
        bytes
    };
    for (what, bytes) in [
        ("a count", with(list, &u32::MAX.to_le_bytes())),
        ("a path length", with(list + 4, &u32::MAX.to_le_bytes())),
        ("a list offset", with(32, &u64::MAX.to_le_bytes())),
        ("a list outside", with(32, &(1_u64 << 40).to_le_bytes())),
        ("a file offset", with(list + 16, &u64::MAX.to_le_bytes())),
        ("a cut list", good[..good.len() - 1].to_vec()),
    ] {
        let error = refused(&bytes);
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{what}: {error:?}"
        );
    }
    let error = refused(&with(4, &5_u32.to_le_bytes()));
    assert!(
        matches!(&error, ArchiveError::Unsupported(reason) if reason.contains("version 5")),
        "{error:?}"
    );
    // A place or a size that is wrong is damage of that file only.
    for (at, value) in [
        (24, u64::MAX),
        (list + 24, good.len() as u64),
        (list + 24, u64::MAX),
    ] {
        let (_folder, snapshot) = opened(&with(at, &value.to_le_bytes()));
        assert!(matches!(
            copy_error(&snapshot),
            ArchiveError::InvalidArchive(_)
        ));
    }
}

/// Why the first file cannot be copied, without a limit on its size.
fn copy_error(snapshot: &ArchiveSnapshot) -> ArchiveError {
    crate::archive::members::test_support::copy(
        snapshot,
        0,
        &crate::archive::StreamLimits::user_started(),
        &crate::archive::CancellationToken::new(),
        &mut std::io::sink(),
    )
    .unwrap_err()
}

#[test]
fn a_list_stays_within_the_limits_of_the_open() {
    let files = [file("a", b""), file("b", b""), file("c", b"")];
    let folder = Folder::new();
    let path = folder.write("test", &pck(&files));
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

#[test]
fn dangerous_and_repeated_names_do_not_leave_the_folder() {
    for path in [
        "../evil.txt",
        "res://../evil.txt",
        "/evil.txt",
        "C:/evil.txt",
        "user://evil.txt",
        "a//b.txt",
        "",
    ] {
        let (_folder, snapshot) = opened(&pck(&[file(path, b"evil")]));
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{path}: {error:?}"
        );
    }
    let (_folder, snapshot) = opened(&pck(&[file("a.txt", b"1"), file("res://a.txt", b"2")]));
    assert_eq!(names(&snapshot), ["a.txt", "a.txt"]);
    assert!(snapshot.entries[1].warnings[0].contains("also occurs at entry 0"));
    assert!(matches!(
        extract_refusal(&snapshot),
        ArchiveError::PathCollision { .. }
    ));
    assert_eq!(read(&snapshot, 1).unwrap(), b"2");
}

#[test]
fn cancel_stops_inside_a_large_file() {
    let large = vec![7; 3 << 20];
    let (_folder, snapshot) = opened(&pck(&[file("large.bin", &large)]));
    cancel_inside(&snapshot, 0, 1 << 20);
}

#[test]
fn cut_and_changed_files_do_not_panic() {
    for name in ["godot3.6.pck", "godot4.0.pck", "godot4.8.pck"] {
        let whole = std::fs::read(fixture(name)).unwrap();
        let folder = Folder::new();
        for length in (0..whole.len()).step_by(37) {
            let path = folder.write("cut", &whole[..length]);
            if let Ok(snapshot) = open_with(&path, &ArchiveLimits::default()) {
                assert!(!matches!(test(&snapshot).outcome, TestOutcome::Verified));
            }
        }
        let list = whole.len() - 300..whole.len();
        assert!(change_bytes(&whole, (0..360).chain(list)) > 0);
    }
}
