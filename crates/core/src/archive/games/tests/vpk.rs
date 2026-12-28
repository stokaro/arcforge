//! Valve VPK.

use std::path::PathBuf;

use md5::{Digest, Md5};

use super::*;
use crate::archive::members::test_support::{
    cancel_inside, change_bytes, copy, detail, entry, extract_refusal, opened, refused,
    repeated_path_is_renamed,
};
use crate::archive::registry::builtin_registry;
use crate::archive::source::{
    OpenRequest, SidecarPolicy, SidecarReference, TraversalBudget, TraversalLimits,
};
use crate::archive::{
    ArchiveError, CancellationToken, EntryAccess, FilenamePolicy, IntegrityMode, SkipReason,
    StreamLimits, test_archive,
};

const HERE: u16 = 0x7fff;

/// One file of a list, with where its data is.
struct File {
    folder: &'static [u8],
    name: &'static [u8],
    extension: &'static [u8],
    head: Vec<u8>,
    part: u16,
    offset: u32,
    length: u32,
    crc32: u32,
}

impl File {
    /// A file with all of its data after the list, at `offset`.
    fn here(name: &'static [u8], offset: u32, data: &[u8]) -> Self {
        Self {
            folder: b"dir",
            name,
            extension: b"txt",
            head: Vec::new(),
            part: HERE,
            offset,
            length: data.len() as u32,
            crc32: crc32fast::hash(data),
        }
    }
}

fn list(files: &[File]) -> Vec<u8> {
    let mut list = Vec::new();
    for file in files {
        for text in [file.extension, file.folder, file.name] {
            list.extend(text);
            list.push(0);
        }
        list.extend(file.crc32.to_le_bytes());
        list.extend((file.head.len() as u16).to_le_bytes());
        list.extend(file.part.to_le_bytes());
        list.extend(file.offset.to_le_bytes());
        list.extend(file.length.to_le_bytes());
        list.extend([0xff, 0xff]);
        list.extend(&file.head);
        // The ends of the names in the folder and of the folders.
        list.extend([0, 0]);
    }
    list.push(0);
    list
}

fn version_1(files: &[File], data: &[u8]) -> Vec<u8> {
    let list = list(files);
    let mut bytes = vec![0x34, 0x12, 0xaa, 0x55, 1, 0, 0, 0];
    bytes.extend((list.len() as u32).to_le_bytes());
    bytes.extend(list);
    bytes.extend(data);
    bytes
}

/// A row of checksums: the file, the kind, the range and the hash.
struct Row(u16, u16, u32, u32, [u8; 16]);

fn version_2(files: &[File], data: &[u8], rows: &[Row], signature: &[u8]) -> Vec<u8> {
    let list = list(files);
    let mut section = Vec::new();
    for Row(part, kind, offset, length, hash) in rows {
        section.extend(part.to_le_bytes());
        section.extend(kind.to_le_bytes());
        section.extend(offset.to_le_bytes());
        section.extend(length.to_le_bytes());
        section.extend(hash);
    }
    let mut bytes = vec![0x34, 0x12, 0xaa, 0x55, 2, 0, 0, 0];
    for length in [list.len(), data.len(), section.len(), 48, signature.len()] {
        bytes.extend((length as u32).to_le_bytes());
    }
    bytes.extend(&list);
    bytes.extend(data);
    bytes.extend(&section);
    bytes.extend(Md5::digest(&list));
    bytes.extend(Md5::digest(&section));
    let whole = Md5::digest(&bytes);
    bytes.extend(whole);
    bytes.extend(signature);
    bytes
}

fn md5(bytes: &[u8]) -> [u8; 16] {
    Md5::digest(bytes).into()
}

fn invalid(error: &ArchiveError) -> bool {
    matches!(error, ArchiveError::InvalidArchive(_))
}

#[test]
fn both_versions_open_with_folders_and_numbered_files() {
    for (name, version) in [("v1_dir.vpk", "1"), ("v2_dir.vpk", "2")] {
        let snapshot = direct(name);
        assert_eq!(snapshot.capabilities.format.id, "vpk");
        holds_the_inputs(&snapshot);
        all_verified(&snapshot);
        assert_eq!(detail(&snapshot, None, "Version").unwrap(), version);
        let big = entry(&snapshot, "data/big.bin").id;
        // The first ten bytes of each file are in the list.
        assert_eq!(
            detail(&snapshot, Some(big), "Bytes kept in the list of files").unwrap(),
            "10"
        );
        let place = detail(&snapshot, Some(big), "Data starts at").unwrap();
        let part = name.replace("dir", "001");
        assert!(place.ends_with(&format!("of “{part}”")), "{place}");
        cancel_inside(&snapshot, big, 1);
        assert_eq!(
            snapshot
                .session
                .metadata_properties(None)
                .volume_count
                .unwrap(),
            3
        );
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    }
}

#[test]
fn the_data_can_follow_the_list() {
    let snapshot = direct("single.vpk");
    holds_the_inputs(&snapshot);
    all_verified(&snapshot);
}

/// The list is of use without the data.
#[test]
fn a_missing_numbered_file_does_not_stop_the_list() {
    let folder = copied(&["v1_dir.vpk", "v1_000.vpk"]);
    let path = folder.write("v1_dir.vpk", &bytes("v1_dir.vpk"));
    let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
    assert_eq!(snapshot.entries.len(), 4);
    let missing = "its data is in “v1_001.vpk”, which is missing";
    let [warning] = snapshot.warnings.as_slice() else {
        panic!("{:?}", snapshot.warnings);
    };
    assert_eq!(
        warning,
        "2 files are listed and cannot be read, because their data is not there: “v1_001.vpk”. Put what is missing in the folder of this file and open it again."
    );
    let mut there = 0;
    for entry in &snapshot.entries {
        let Err(error) = snapshot.check_entry(EntryAccess::Extract, entry.id) else {
            there += 1;
            read(&snapshot, entry.id).unwrap();
            assert!(entry.warnings.is_empty());
            continue;
        };
        assert_eq!(error, ArchiveError::Unsupported(missing.into()));
        assert_eq!(read(&snapshot, entry.id).unwrap_err(), error);
        assert_eq!(
            entry.warnings,
            [format!("ArcForge cannot read this file: {missing}.")]
        );
        assert_eq!(
            snapshot.session.extraction_skip(entry.id),
            Some(SkipReason::NotRead)
        );
    }
    assert_eq!(there, 2);
    let mut found = verdicts(&snapshot);
    found.sort();
    assert_eq!(found, [missing, missing, "verified", "verified"]);
    assert_eq!(test(&snapshot).outcome, TestOutcome::Unverified);

    // The file is there now.
    folder.write("v1_001.vpk", &bytes("v1_001.vpk"));
    let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
    holds_the_inputs(&snapshot);
}

/// The App Sandbox lets ArcForge read the list, and not its folder. The files
/// may well be there, so nothing says that they are missing, and the window can
/// ask for the folder (#639).
#[cfg(target_os = "macos")]
#[test]
fn numbered_files_in_a_folder_that_may_not_be_read_are_not_called_missing() {
    use std::os::unix::fs::PermissionsExt as _;

    let folder = copied(&["v1_dir.vpk", "v1_000.vpk", "v1_001.vpk"]);
    let path = folder.write("v1_dir.vpk", &bytes("v1_dir.vpk"));
    let place = path.parent().unwrap();
    let mode =
        |mode| std::fs::set_permissions(place, std::fs::Permissions::from_mode(mode)).unwrap();
    assert!(
        !open_with(&path, &ArchiveLimits::default())
            .unwrap()
            .folder_refused()
    );

    mode(0o300);
    let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
    mode(0o700);
    assert!(snapshot.folder_refused());
    assert_eq!(snapshot.entries.len(), 4);
    let said = format!("{:?} {:?}", snapshot.warnings, snapshot.entries);
    assert!(
        said.contains("Allow it, and open the file again."),
        "{said}"
    );
    assert!(!said.contains("is missing"), "{said}");

    let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
    assert!(!snapshot.folder_refused());
    holds_the_inputs(&snapshot);
}

/// The user names a file that is elsewhere, as `--sidecar` does.
#[test]
fn a_numbered_file_can_be_given() {
    let folder = copied(&["v1_dir.vpk", "v1_000.vpk"]);
    let elsewhere = Folder::new();
    let chosen = elsewhere.write("data", &bytes("v1_001.vpk"));
    let path = folder.write("v1_dir.vpk", &bytes("v1_dir.vpk"));
    let mut sidecars = SidecarPolicy::siblings_of(&path);
    sidecars.approve(&SidecarReference::Stored("v1_001.vpk".into()), chosen);
    let (policy, limits) = (FilenamePolicy::default(), ArchiveLimits::default());
    let budget = TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.sidecars = Some(&sidecars);
    let snapshot = builtin_registry().open_request(&path, &request).unwrap();
    holds_the_inputs(&snapshot);
}

/// The names come from the name of the opened file. Windows, where these
/// games run, does not tell the case apart.
#[test]
fn numbered_files_are_found_by_the_name_of_the_opened_file() {
    for (list, parts) in [
        ("pak01.vpk", ["pak01_000.vpk", "pak01_001.vpk"]),
        ("PAK01_DIR.VPK", ["pak01_000.vpk", "Pak01_001.VPK"]),
        ("é_dir.vpk", ["é_000.vpk", "é_001.vpk"]),
        ("list", ["list_000.vpk", "list_001.vpk"]),
    ] {
        let folder = Folder::new();
        let path = folder.write(list, &bytes("v2_dir.vpk"));
        folder.write(parts[0], &bytes("v2_000.vpk"));
        folder.write(parts[1], &bytes("v2_001.vpk"));
        let snapshot = open_with(&path, &ArchiveLimits::default())
            .unwrap_or_else(|error| panic!("{list}: {error}"));
        assert!(snapshot.warnings.is_empty(), "{list}");
        holds_the_inputs(&snapshot);
    }
}

#[test]
fn many_missing_files_are_counted() {
    let files: Vec<File> = (0..40)
        .map(|part| File {
            part,
            ..File::here(b"one", 0, b"data")
        })
        .collect();
    let (_folder, snapshot) = opened(&version_1(&files, b""));
    let [warning] = snapshot.warnings.as_slice() else {
        panic!("{:?}", snapshot.warnings);
    };
    assert!(warning.starts_with("40 files are listed"), "{warning}");
    assert!(
        warning.contains("“test_009.vpk” and 30 more. "),
        "{warning}"
    );
}

/// The file is there, but the data of an entry is not in it.
#[test]
fn a_range_outside_its_file_is_damage_of_that_entry() {
    let data = b"some data";
    let files = [
        File::here(b"good", 0, data),
        File::here(b"after", 4, data),
        File {
            offset: u32::MAX,
            length: u32::MAX,
            ..File::here(b"far", 0, data)
        },
    ];
    let (_folder, snapshot) = opened(&version_1(&files, data));
    assert_eq!(read(&snapshot, 0).unwrap(), data);
    let reason = "invalid VPK archive: its data lies outside the file that has it";
    assert_eq!(
        read(&snapshot, 1).unwrap_err(),
        ArchiveError::InvalidArchive(reason.into())
    );
    let report = test(&snapshot);
    assert_eq!((report.verified, report.damaged), (1, 2));
    assert_eq!(report.entries[2].verdict.reason().unwrap(), reason);
}

#[test]
fn a_cut_numbered_file_loses_only_what_was_in_the_cut() {
    let folder = copied(&["v1_dir.vpk", "v1_000.vpk"]);
    let part = bytes("v1_001.vpk");
    folder.write("v1_001.vpk", &part[..part.len() - 1]);
    let path = folder.write("v1_dir.vpk", &bytes("v1_dir.vpk"));
    let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
    let report = test(&snapshot);
    assert_eq!((report.verified, report.damaged), (3, 1));
    assert_eq!(report.outcome, TestOutcome::Damaged);
}

#[test]
fn a_changed_byte_of_data_is_found_by_its_crc_32() {
    let folder = copied(&["v1_dir.vpk", "v1_000.vpk"]);
    let mut part = bytes("v1_001.vpk");
    part[0] ^= 1;
    folder.write("v1_001.vpk", &part);
    let path = folder.write("v1_dir.vpk", &bytes("v1_dir.vpk"));
    let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
    let report = test(&snapshot);
    assert_eq!((report.verified, report.damaged), (3, 1));
    let damaged = report.entries.iter().find(|entry| entry.verdict.damaged());
    assert_eq!(
        damaged.unwrap().verdict.reason().unwrap(),
        "invalid VPK archive: the CRC-32 of a file does not match"
    );
}

#[test]
fn a_name_without_a_folder_or_an_extension_is_read() {
    let data = b"x";
    let part = |folder, name, extension| File {
        folder,
        name,
        extension,
        ..File::here(b"", 0, data)
    };
    let files = [
        part(b" ", b"plain", b" "),
        part(b" ", b"plain", b"txt"),
        part(b"a/b", b"c.d", b" "),
        part(b"a", b" ", b"gitignore"),
        part(b"a\\b", b"mixed", b"txt"),
    ];
    let (_folder, snapshot) = opened(&version_1(&files, data));
    assert_eq!(
        names(&snapshot),
        [
            "plain",
            "plain.txt",
            "a/b/c.d",
            "a/.gitignore",
            "a/b/mixed.txt"
        ]
    );
}

#[test]
fn hostile_and_repeated_names_stay_in_the_folder() {
    let data = b"x";
    for folder in [
        b"..".as_slice(),
        b"../../up",
        b"/etc",
        b"C:/Windows",
        b"..\\up",
    ] {
        let file = File {
            folder: Box::leak(folder.to_vec().into_boxed_slice()),
            ..File::here(b"name", 0, data)
        };
        let (_folder, snapshot) = opened(&version_1(&[file], data));
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{error:?}"
        );
    }
    let files = [File::here(b"same", 0, data), File::here(b"same", 0, data)];
    let (_folder, snapshot) = opened(&version_1(&files, data));
    assert_eq!(names(&snapshot), ["dir/same.txt", "dir/same.txt"]);
    assert_eq!(snapshot.entries[1].warnings.len(), 1);
    repeated_path_is_renamed(&snapshot, "dir/same (1).txt");
}

#[test]
fn a_damaged_list_keeps_what_was_read() {
    let data = b"data";
    let files = [File::here(b"one", 0, data), File::here(b"two", 0, data)];
    let whole = version_1(&files, data);
    let second = whole
        .windows(4)
        .position(|text| text == b"two\0")
        .expect("the name is there");
    // The end mark of the second record.
    let mut changed = whole.clone();
    changed[second + 4 + 16] = 0;
    let (_folder, snapshot) = opened(&changed);
    assert_eq!(names(&snapshot), ["dir/one.txt"]);
    let damage = snapshot.session.damage().unwrap();
    assert!(
        damage.starts_with("the list of files ends early: "),
        "{damage}"
    );
    assert_eq!(test(&snapshot).outcome, TestOutcome::Damaged);
    // The extension of the second one: the list seems to end there.
    let mut changed = whole.clone();
    changed[second - b"txt\0dir\0".len()] = 0;
    let (_folder, snapshot) = opened(&changed);
    assert_eq!(names(&snapshot), ["dir/one.txt"]);
    let damage = snapshot.session.damage().unwrap();
    assert!(damage.contains("it can lack files"), "{damage}");
    // Nothing is left of a list that is damaged at its first file.
    let mut changed = whole.clone();
    changed[12 + "txt\0dir\0one\0".len() + 16] = 0;
    assert!(invalid(&refused(&changed)));
}

#[test]
fn a_cut_or_unknown_header_is_refused() {
    let whole = bytes("single.vpk");
    for length in [4, 7, 8, 11, 12, 27, 28, 40] {
        let error = refused(&whole[..length]);
        assert!(invalid(&error), "{length}: {error:?}");
    }
    for version in [0_u32, 3, 0x1_0002] {
        let mut other = whole.clone();
        other[4..8].copy_from_slice(&version.to_le_bytes());
        assert_eq!(
            refused(&other),
            ArchiveError::Unsupported(format!(
                "This is version {version} of VPK, and ArcForge reads versions 1 and 2."
            ))
        );
    }
    // A list that is longer than the file.
    let mut other = whole.clone();
    other[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(invalid(&refused(&other)));
}

/// The end of the file has the checksums, so a cut there is not found by the
/// files.
#[test]
fn a_cut_version_2_says_so() {
    let whole = bytes("single.vpk");
    let (_folder, snapshot) = opened(&whole[..whole.len() - 1]);
    holds_the_inputs(&snapshot);
    let damage = snapshot.session.damage().unwrap();
    assert!(damage.starts_with("it is cut short: "), "{damage}");
    assert_eq!(test(&snapshot).outcome, TestOutcome::Damaged);
}

#[test]
fn an_overlong_name_is_refused() {
    let file = File {
        folder: Box::leak(vec![b'a'; 5000].into_boxed_slice()),
        ..File::here(b"name", 0, b"x")
    };
    assert!(invalid(&refused(&version_1(&[file], b"x"))));
}

#[test]
fn the_limit_of_a_background_open_applies_to_the_count() {
    let files = [File::here(b"one", 0, b"x"), File::here(b"two", 0, b"x")];
    let folder = Folder::new();
    let path = folder.write("two.vpk", &version_1(&files, b"x"));
    let limits = ArchiveLimits {
        max_entries: 1,
        ..ArchiveLimits::default()
    };
    let error = open_with(&path, &limits).unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
}

/// Two files and the rows of their data, with a signature.
fn signed(change: impl FnOnce(&mut Vec<Row>)) -> Vec<u8> {
    let data = b"first and second";
    let files = [
        File::here(b"one", 0, &data[..6]),
        File::here(b"two", 6, &data[6..]),
    ];
    let mut rows = vec![
        Row(HERE, 0, 0, 6, md5(&data[..6])),
        Row(HERE, 0, 6, 10, md5(&data[6..])),
    ];
    change(&mut rows);
    version_2(&files, data, &rows, b"signature")
}

#[test]
fn a_test_compares_the_rows_and_the_md5_of_the_file() {
    let (_folder, snapshot) = opened(&signed(|_| {}));
    all_verified(&snapshot);
    let checks = snapshot.session.checks().join(" ");
    for part in [
        "The CRC-32 of each file is compared when it is read.",
        "Opening compares the MD5 of the list of files and of the list of checksums.",
        "A test of the whole archive compares the MD5 of 2 blocks of data and the MD5 of the file with the list, too.",
        "Not compared: the signature.",
    ] {
        assert!(checks.contains(part), "{checks}");
    }
    // Each file has the right CRC-32, and a row does not fit its data.
    let (_folder, snapshot) = opened(&signed(|rows| rows[1].4[0] ^= 1));
    let report = test(&snapshot);
    assert_eq!((report.verified, report.damaged), (2, 0));
    assert_eq!(report.outcome, TestOutcome::Damaged);
    let damage = report.archive_damage.unwrap();
    assert!(
        damage.starts_with("the MD5 of the block of data at byte "),
        "{damage}"
    );
    // A row outside the data, and one of a file that nothing needs.
    let (_folder, snapshot) = opened(&signed(|rows| rows[0].3 = u32::MAX));
    assert!(test(&snapshot).archive_damage.is_some());
    let (_folder, snapshot) = opened(&signed(|rows| rows[0].0 = 3));
    all_verified(&snapshot);
    // The last checksum is of the whole file before it.
    let mut bytes = signed(|_| {});
    let sum = bytes.len() - "signature".len() - 1;
    bytes[sum] ^= 1;
    let (_folder, snapshot) = opened(&bytes);
    let damage = test(&snapshot).archive_damage.unwrap();
    assert!(damage.starts_with("the MD5 of the first "), "{damage}");
}

/// A test of some of the files reads nothing else.
#[test]
fn only_a_test_of_the_whole_archive_compares_the_rows() {
    let (_folder, snapshot) = opened(&signed(|rows| rows[1].4[0] ^= 1));
    let run = |selected: &[u64], mode| {
        test_archive(
            &snapshot,
            &selected.iter().copied().collect(),
            mode,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap()
        .archive_damage
    };
    assert_eq!(run(&[0, 1], IntegrityMode::Test), None);
    assert_eq!(run(&[], IntegrityMode::Sha256), None);
    assert!(run(&[], IntegrityMode::Test).is_some());
}

#[test]
fn a_test_can_be_canceled_while_it_compares_the_rows() {
    let (_folder, snapshot) = opened(&signed(|_| {}));
    let token = CancellationToken::new();
    let total: u64 = snapshot.entries.iter().map(|entry| entry.size).sum();
    let result = test_archive(
        &snapshot,
        &Default::default(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &token,
        &mut |step| {
            if step.bytes_done > total {
                token.cancel();
            }
        },
    );
    assert_eq!(result.unwrap_err(), ArchiveError::Cancelled);
}

/// Newer files have rows of BLAKE3, which are not taken for an MD5.
#[test]
fn rows_with_another_hash_are_counted_and_not_compared() {
    let (_folder, snapshot) = opened(&signed(|rows| {
        rows[1].1 = 1;
        rows[1].4 = [0; 16];
    }));
    all_verified(&snapshot);
    let checks = snapshot.session.checks().join(" ");
    assert!(
        checks
            .contains("Not compared: 1 block of data with a hash that is not MD5, the signature."),
        "{checks}"
    );
}

#[test]
fn a_change_of_the_list_is_found_by_its_md5() {
    let mut bytes = signed(|_| {});
    let at = bytes.windows(4).position(|text| text == b"one\0").unwrap();
    bytes[at] = b'O';
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(names(&snapshot)[0], "dir/One.txt");
    assert_eq!(
        snapshot.session.damage().unwrap(),
        "the MD5 of the list of files does not match"
    );
    assert_eq!(
        snapshot.warnings,
        ["The archive is damaged: the MD5 of the list of files does not match."]
    );
}

/// Only the files that an entry needs are looked at after it, and all of
/// them at the end.
#[test]
fn a_numbered_file_that_changes_during_a_test_is_noticed() {
    let folder = copied(&["v1_000.vpk", "v1_001.vpk"]);
    let path: PathBuf = folder.write("v1_dir.vpk", &bytes("v1_dir.vpk"));
    let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
    let mut longer = bytes("v1_001.vpk");
    longer.push(0);
    folder.write("v1_001.vpk", &longer);
    let result = copy(
        &snapshot,
        0,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut Vec::new(),
    );
    assert_eq!(result.unwrap_err(), ArchiveError::SourceChanged);
}

#[test]
fn changed_bytes_are_refused_or_read_within_the_limits() {
    let original = bytes("single.vpk");
    let list = 28 + u32::from_le_bytes(original[8..12].try_into().unwrap()) as usize;
    let opened = change_bytes(&original, 0..list);
    assert!(opened > 0);
}

#[test]
fn output_is_limited_and_cancel_works_inside_a_large_file() {
    let large = vec![7; 3 << 20];
    let file = File::here(b"large", 0, &large);
    let (_folder, snapshot) = opened(&version_1(&[file], &large));
    let limits = StreamLimits {
        max_entry_bytes: large.len() as u64 - 1,
        ..StreamLimits::user_started()
    };
    let mut output = Vec::new();
    let error = copy(
        &snapshot,
        0,
        &limits,
        &CancellationToken::new(),
        &mut output,
    );
    assert!(
        matches!(error, Err(ArchiveError::LimitExceeded(_))),
        "{error:?}"
    );
    assert!(output.is_empty());
    cancel_inside(&snapshot, 0, 100_000);
}
