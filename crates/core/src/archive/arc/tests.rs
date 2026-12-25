//! ARC archives made by arc 5.21 and by a script that writes the methods it
//! no longer writes, and archives built here for the rest: hostile names,
//! wrong lengths, comments of PKPAK and PAK, folders of ARC 6.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use delharc::crc::Crc16;
use sha2::{Digest, Sha256};

use super::decode::MEMORY;
use crate::archive::members::test_support::{
    Folder, cancel_inside, change_bytes, copy, detail, entry, extract_refusal, leaves_out, names,
    not_recognized_in_fixtures, open_with, opened, read, refused, test,
};
use crate::archive::registry::{open_archive_for_preview, preview_entry};
use crate::archive::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSnapshot,
    CancellationToken, DecoderMemory, EntryKind, ExtractionLimits, ExtractionSelection,
    ExtractionStatus, FilenameChoice, FilenameEncoding, FilenamePolicy, OpenProgressSink,
    PasswordEvidence, PasswordStatus, StreamLimits, TestOutcome, extract_archive,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/arc")
        .join(name)
}

fn direct(name: &str) -> ArchiveSnapshot {
    open_with(&fixture(name), &ArchiveLimits::default())
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn crc16(data: &[u8]) -> u16 {
    let mut crc = Crc16::default();
    crc.digest(data);
    crc.sum16()
}

/// A file of an archive, with the fields a test changes.
#[derive(Clone)]
struct Member<'a> {
    method: u8,
    name: &'a [u8],
    date: u16,
    time: u16,
    crc: u16,
    size: u32,
    packed: &'a [u8],
}

impl<'a> Member<'a> {
    fn stored(name: &'a [u8], data: &'a [u8]) -> Self {
        Self::packed(name, 2, data, data)
    }

    fn packed(name: &'a [u8], method: u8, packed: &'a [u8], plain: &[u8]) -> Self {
        Self {
            method,
            name,
            // 24 December 2026, 13:14:16.
            date: 0x5d98,
            time: 0x69c8,
            crc: crc16(plain),
            size: u32::try_from(plain.len()).unwrap(),
            packed,
        }
    }

    fn bytes(&self) -> Vec<u8> {
        let mut bytes = vec![0x1a, self.method];
        let mut name = self.name.to_vec();
        name.resize(13, 0);
        bytes.extend_from_slice(&name);
        let packed = u32::try_from(self.packed.len()).unwrap();
        bytes.extend_from_slice(&packed.to_le_bytes());
        for field in [self.date, self.time, self.crc] {
            bytes.extend_from_slice(&field.to_le_bytes());
        }
        if self.method != 1 {
            bytes.extend_from_slice(&self.size.to_le_bytes());
        }
        bytes.extend_from_slice(self.packed);
        bytes
    }
}

const END: [u8; 2] = [0x1a, 0];

fn archive(members: &[Member]) -> Vec<u8> {
    let mut bytes: Vec<u8> = members.iter().flat_map(Member::bytes).collect();
    bytes.extend_from_slice(&END);
    bytes
}

fn invalid_archive(error: &ArchiveError) -> bool {
    matches!(error, ArchiveError::InvalidArchive(_))
}

/// What a file that does not decode gives while no password is known.
fn damaged_or_encrypted(error: &ArchiveError) -> bool {
    matches!(error, ArchiveError::DamagedOrEncrypted { .. })
}

#[test]
fn arc_methods_1_to_9_decode_what_other_programs_packed() {
    let manifest = std::fs::read_to_string(fixture("manifest.txt")).unwrap();
    for (name, methods) in [
        (
            "crunched.arc",
            &[
                ("empty.dat", 2),
                ("mixed.txt", 8),
                ("noise.bin", 2),
                ("runs.bin", 3),
                ("skew.bin", 4),
                ("text.txt", 8),
            ][..],
        ),
        ("squashed.arc", &[("mixed.txt", 9), ("text.txt", 9)]),
        ("stored.arc", &[("empty.dat", 2), ("text.txt", 2)]),
        (
            "method1.arc",
            &[("text.txt", 1), ("noise.bin", 1), ("mixed.txt", 1)],
        ),
        (
            "method5.arc",
            &[("text.txt", 5), ("noise.bin", 5), ("mixed.txt", 5)],
        ),
        (
            "method6.arc",
            &[("text.txt", 6), ("noise.bin", 6), ("mixed.txt", 6)],
        ),
        (
            "method7.arc",
            &[("text.txt", 7), ("noise.bin", 7), ("mixed.txt", 7)],
        ),
    ] {
        let snapshot = direct(name);
        assert_eq!(snapshot.capabilities.format.id, "arc", "{name}");
        assert_eq!(snapshot.capabilities.provider, "arc-rs", "{name}");
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
        assert_eq!(snapshot.entries.len(), methods.len(), "{name}");
        let mut total = 0;
        for (listed, &(file, method)) in snapshot.entries.iter().zip(methods) {
            let what = format!("{name} {file}");
            assert_eq!(listed.name.shown(), file, "{what}");
            assert_eq!(
                detail(&snapshot, Some(listed.id), "Method"),
                Some(method.to_string()),
                "{what}"
            );
            assert_eq!(listed.kind, EntryKind::File);
            assert_eq!(listed.modified.as_deref(), Some("2001-02-03 04:05:06"));
            let bytes = read(&snapshot, listed.id).unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(bytes.len() as u64, listed.size, "{what}");
            total += listed.size;
            let digest = format!("{:x}", Sha256::digest(&bytes));
            let line = format!("entry {name} {} {digest} {file}", bytes.len());
            assert!(manifest.lines().any(|row| row == line), "{line}");
        }
        let report = test(&snapshot);
        assert!(
            matches!(report.outcome, TestOutcome::Verified),
            "{name}: {report:?}"
        );
        assert_eq!(report.bytes_verified, total, "{name}");
        assert_eq!(report.unverified, 0, "{name}");
    }
    assert_eq!(
        detail(&direct("crunched.arc"), None, "Methods").as_deref(),
        Some("crunched, packed, squeezed, stored")
    );
}

#[test]
fn arc_methods_of_pak_are_named_and_other_files_are_read() {
    let (_folder, snapshot) = opened(&archive(&[
        Member::packed(b"CRUSHED", 10, b"\x01\x02", b"12345"),
        Member::packed(b"DISTILLE.D", 11, b"\x01\x02", b"12345"),
        Member::packed(b"LATER", 12, b"\x01\x02", b"12345"),
        Member::stored(b"GOOD", b"good"),
    ]));
    for (id, reason) in [
        (0, "method 10 (Crushed of PAK"),
        (1, "method 11 (Distilled of PAK)"),
        (2, "method 12"),
    ] {
        let error = read(&snapshot, id).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::Unsupported(text) if text.contains(reason)),
            "{error:?}"
        );
        assert!(
            snapshot.entries[id as usize].warnings[0].contains(reason),
            "{:?}",
            snapshot.entries[id as usize].warnings
        );
        assert!(snapshot.session.extraction_skip(id).is_some());
    }
    assert_eq!(read(&snapshot, 3).unwrap(), b"good");
    let report = test(&snapshot);
    assert_eq!(report.damaged, 0, "{report:?}");
}

#[test]
fn arc_needs_more_than_its_first_byte() {
    // FreeArc uses the same extension.
    let mut free = b"ArC\x01".to_vec();
    free.resize(600, 0);
    // Matroska, a file that ends with DOS's end of file, a printer job.
    let mut video = b"\x1a\x45\xdf\xa3\x01\x00\x00\x00".to_vec();
    video.resize(600, 0);
    // A header with a name, whose data ends where no other header starts.
    let mut alone = Member::stored(b"NAME.TXT", b"0123456789").bytes();
    alone.extend_from_slice(b"text after it");
    let mut unnamed = archive(&[Member::stored(b"A", b"1")]);
    unnamed[2] = 1;
    for bytes in [
        &free[..],
        &video,
        &alone,
        &unnamed,
        &[0x1a; 600],
        &END,
        b"\x1a\x02",
        b"\x1a",
        b"",
    ] {
        let error = refused(bytes);
        assert!(
            !format!("{error}").contains("ARC archive"),
            "{bytes:02x?}: {error}"
        );
    }
    not_recognized_in_fixtures(&super::ArcProvider, &["arc"]);
}

#[test]
fn arc_a_damaged_archive_is_known_by_its_name() {
    let folder = Folder::new();
    let whole = std::fs::read(fixture("method5.arc")).unwrap();
    let path = folder.write("OLD.ARC", &whole[..200]);
    let snapshot = open_with(&path, &ArchiveLimits::default());
    // The first file is cut, so there is nothing to list.
    let snapshot = snapshot.unwrap();
    assert_eq!(snapshot.capabilities.format.id, "arc");
    assert!(names(&snapshot).is_empty());
    let damage = snapshot.session.damage().unwrap();
    assert!(damage.contains("goes on past the end"), "{damage}");
    // With another name nothing says what it is.
    let path = folder.write("old.bin", &whole[..200]);
    open_with(&path, &ArchiveLimits::default()).unwrap_err();
}

#[test]
fn arc_names_follow_the_chosen_encoding() {
    // "Привет" in CP866.
    let bytes = archive(&[Member::stored(b"\x8f\xe0\xa8\xa2\xa5\xe2.TXT", b"1")]);
    let (_folder, snapshot) = opened(&bytes);
    assert!(
        snapshot
            .capabilities
            .supports(ArchiveCapability::ReinterpretNames)
    );
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::Cp866),
            ..FilenameChoice::default()
        },
        ..FilenamePolicy::default()
    };
    let entries = snapshot
        .session
        .reinterpret(
            &policy,
            &CancellationToken::new(),
            &OpenProgressSink::default(),
        )
        .unwrap();
    assert_eq!(entries[0].name.shown(), "Привет.TXT");
    let first = &snapshot.entries[0];
    assert_eq!(first.modified.as_deref(), Some("2026-12-24 13:14:16"));
    assert_eq!(first.modified_time.utc_seconds, None);
    assert!(first.modified_time.dos_seconds.is_some());
}

/// A record of PKPAK, filled up with spaces.
fn record(text: &[u8]) -> Vec<u8> {
    let mut record = text.to_vec();
    record.resize(32, b' ');
    record
}

#[test]
fn arc_shows_the_comments_of_pkpak() {
    let files = [Member::stored(b"A", b"1"), Member::stored(b"B", b"2")];
    let plain = archive(&files);
    let with = |records: &[Vec<u8>], descriptor: usize, filler: usize| {
        let mut bytes = plain.clone();
        for record in records {
            bytes.extend_from_slice(record);
        }
        bytes.extend_from_slice(b"PK\xaa\x55");
        let at = u32::try_from(plain.len() + descriptor * 32).unwrap();
        bytes.extend_from_slice(&at.to_le_bytes());
        bytes.resize(bytes.len() + filler, 0x1a);
        opened(&bytes)
    };
    let comment = |snapshot: &ArchiveSnapshot, id| {
        snapshot
            .session
            .metadata_properties(id)
            .decoded_comment
            .unwrap_or_default()
    };
    let both = [
        record(b"All of it"),
        record(b"\x01  \0"),
        record(b"the first"),
        record(b"the second"),
    ];
    for filler in [0, 50] {
        let (_folder, snapshot) = with(&both, 1, filler);
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
        assert_eq!(comment(&snapshot, None), "All of it");
        assert_eq!(comment(&snapshot, Some(0)), "the first");
        assert_eq!(comment(&snapshot, Some(1)), "the second");
    }
    let (_folder, snapshot) = with(&[record(b"All of it"), record(b"   \0")], 1, 0);
    assert_eq!(comment(&snapshot, None), "All of it");
    assert_eq!(comment(&snapshot, Some(0)), "");
    let files = [record(b"\x01   "), record(b""), record(b"second")];
    let (_folder, snapshot) = with(&files, 0, 0);
    assert_eq!(comment(&snapshot, None), "");
    assert_eq!(comment(&snapshot, Some(0)), "");
    assert_eq!(comment(&snapshot, Some(1)), "second");
    // A place outside the comments is none.
    let (_folder, snapshot) = with(&both, 40, 0);
    assert_eq!(comment(&snapshot, None), "");
    assert!(snapshot.warnings[0].contains("bytes after the archive"));
}

/// A record of PAK.
fn pak_record(kind: u8, file: u16, text: &[u8]) -> Vec<u8> {
    let mut record = vec![0xfe, kind];
    record.extend_from_slice(&file.to_le_bytes());
    record.extend_from_slice(&u32::try_from(text.len()).unwrap().to_le_bytes());
    record.extend_from_slice(text);
    record
}

#[test]
fn arc_shows_the_comments_and_folders_of_pak() {
    let plain = archive(&[Member::stored(b"A", b"1"), Member::stored(b"B", b"2")]);
    let mut bytes = plain.clone();
    bytes.extend(pak_record(1, 0, b"All of it"));
    bytes.extend(pak_record(1, 2, b"the second"));
    bytes.extend(pak_record(2, 2, b"DOS\\UTIL"));
    bytes.extend(pak_record(3, 1, b"\x01\x02"));
    // A file that is not there.
    bytes.extend(pak_record(2, 9, b"NONE"));
    bytes.extend_from_slice(&[0xfe, 0]);
    let (_folder, snapshot) = opened(&bytes);
    assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    assert_eq!(names(&snapshot), ["A", "DOS/UTIL/B"]);
    let comment = |id| snapshot.session.metadata_properties(id).decoded_comment;
    assert_eq!(comment(None).as_deref(), Some("All of it"));
    assert_eq!(comment(Some(0)), None);
    assert_eq!(comment(Some(1)).as_deref(), Some("the second"));

    // Records that are cut off leave what is before them.
    let mut cut = plain;
    cut.extend(pak_record(1, 0, b"All of it"));
    cut.extend_from_slice(&pak_record(1, 1, b"cut off here")[..12]);
    let (_folder, snapshot) = opened(&cut);
    let comment = snapshot.session.metadata_properties(None).decoded_comment;
    assert_eq!(comment.as_deref(), Some("All of it"));
    assert!(snapshot.warnings[0].contains("12 bytes after the archive"));
}

/// Each record made the name longer, so many of them took hours.
#[test]
fn arc_a_file_has_one_folder_of_pak() {
    let mut bytes = archive(&[Member::stored(b"A", b"1"), Member::stored(b"B", b"2")]);
    bytes.extend(pak_record(2, 1, b""));
    bytes.extend(pak_record(2, 1, b"FIRST"));
    for _ in 0..200_000 {
        bytes.extend(pak_record(2, 1, b"x"));
    }
    bytes.extend(pak_record(2, 2, b"OTHER\\"));
    bytes.extend_from_slice(&[0xfe, 0]);
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(names(&snapshot), ["FIRST/A", "OTHER/B"]);
}

#[test]
fn arc_lists_the_folders_of_arc_6() {
    let mut inner = Member::stored(b"DEEP.TXT", b"deep").bytes();
    inner.extend_from_slice(&[0x1a, 31]);
    let mut folder = Member::packed(b"SUB", 30, &inner, b"").bytes();
    folder.extend(Member::stored(b"NEAR.TXT", b"near").bytes());
    folder.extend_from_slice(&[0x1a, 31]);
    let records = Member::packed(b"", 20, b"\x07\0\0abc\0", b"");
    let members = [
        records,
        Member::packed(b"TOP", 30, &folder, b""),
        Member::stored(b"LAST.TXT", b"last"),
    ];
    let (_folder, snapshot) = opened(&archive(&members));
    assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    assert_eq!(
        names(&snapshot),
        [
            "TOP/",
            "TOP/SUB/",
            "TOP/SUB/DEEP.TXT",
            "TOP/NEAR.TXT",
            "LAST.TXT"
        ]
    );
    assert_eq!(snapshot.entries[1].kind, EntryKind::Directory);
    for (id, data) in [(2, b"deep"), (3, b"near"), (4, b"last")] {
        assert_eq!(read(&snapshot, id).unwrap(), data);
    }
    assert_eq!(
        detail(&snapshot, None, "Records of ARC 6").as_deref(),
        Some("1, not read")
    );

    // Damage inside a folder does not reach what comes after it.
    let mut broken = folder.clone();
    let at = broken.len() - 4 - 29 - 2;
    broken[at] = 0;
    let members = [
        Member::packed(b"TOP", 30, &broken, b""),
        Member::stored(b"LAST.TXT", b"last"),
    ];
    let (_folder, snapshot) = opened(&archive(&members));
    assert_eq!(
        names(&snapshot),
        ["TOP/", "TOP/SUB/", "TOP/SUB/DEEP.TXT", "LAST.TXT"]
    );
    let damage = snapshot.session.damage().unwrap();
    assert!(damage.contains("in the folder “TOP/”"), "{damage}");

    // Folders inside one another have a limit.
    let mut nested = Vec::new();
    for _ in 0..70 {
        nested = Member::packed(b"F", 30, &nested, b"").bytes();
    }
    let error = refused(&[&nested[..], &END].concat());
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
}

#[test]
fn arc_dangerous_names_are_not_extracted() {
    for name in [
        b"..\\EVIL".as_slice(),
        b"../EVIL",
        b"A\\..\\..\\EVIL",
        b"\\EVIL",
        b"/EVIL",
        b"C:\\EVIL",
    ] {
        let (_folder, snapshot) = opened(&archive(&[Member::stored(name, b"1")]));
        // The file can still be read.
        assert_eq!(read(&snapshot, 0).unwrap(), b"1");
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{name:?}: {error:?}"
        );
    }
}

#[test]
fn arc_lengths_past_the_end_stop_the_list_with_a_reason() {
    let good = Member::stored(b"GOOD", b"good").bytes();
    let long = Member::stored(b"LONG", b"0123456789").bytes();
    let with = |more: &[u8]| [&good[..], more].concat();
    for (bytes, reason) in [
        (with(&long[..long.len() - 5]), "goes on past the end"),
        (with(&long[..20]), "is cut short"),
        (with(b"other bytes, no header"), "does not start with"),
        (
            with(b"\x1a\x82 of another program, Spark"),
            "not one of ARC",
        ),
        (good.clone(), "without its end mark"),
    ] {
        let folder = Folder::new();
        let path = folder.write("OLD.ARC", &bytes);
        let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
        assert_eq!(names(&snapshot), ["GOOD"], "{reason}");
        assert_eq!(read(&snapshot, 0).unwrap(), b"good");
        let damage = snapshot.session.damage().unwrap();
        assert!(damage.contains(reason), "{reason}: {damage}");
        assert!(snapshot.warnings[0].contains(reason), "{reason}");
        let report = test(&snapshot);
        assert!(
            matches!(report.outcome, TestOutcome::Damaged),
            "{reason}: {report:?}"
        );
    }
    // Bytes after the end mark are named and no damage.
    let (_folder, snapshot) = opened(&with(b"\x1a\0more"));
    assert_eq!(snapshot.session.damage(), None);
    assert!(
        snapshot.warnings[0].contains("4 bytes after the archive"),
        "{:?}",
        snapshot.warnings
    );
}

#[test]
fn arc_a_file_must_match_its_size_and_crc() {
    let stored = |name| Member::stored(name, b"good");
    let (_folder, snapshot) = opened(&archive(&[
        Member {
            crc: 1,
            ..stored(b"CRC")
        },
        Member {
            size: 5,
            ..stored(b"SHORT")
        },
        Member {
            size: 3,
            ..stored(b"LONG")
        },
        stored(b"GOOD"),
    ]));
    // A password can be why the first one is wrong. The others are stored
    // with two sizes, which no password changes.
    let error = read(&snapshot, 0).unwrap_err();
    assert!(damaged_or_encrypted(&error), "{error:?}");
    for id in 1..3 {
        let error = read(&snapshot, id).unwrap_err();
        assert!(invalid_archive(&error), "{id}: {error:?}");
    }
    assert_eq!(read(&snapshot, 3).unwrap(), b"good");
    let report = test(&snapshot);
    assert_eq!(report.damaged, 3, "{report:?}");
    assert_eq!(report.bytes_verified, 4, "{report:?}");
    let report = leaves_out(&snapshot, &[0, 1, 2]);
    assert!(
        report.warnings[0].ends_with(", or it has a password that was not given."),
        "{:?}",
        report.warnings
    );
}

/// ARC does not mark files with a password. When no file can be read, the
/// extraction asks for one, and nothing is left behind.
#[test]
fn arc_an_extraction_without_a_right_file_asks_for_a_password() {
    let wrong = Member {
        crc: 1,
        ..Member::stored(b"WRONG", b"data")
    };
    let empty = Member::stored(b"EMPTY", b"");
    let (folder, snapshot) = opened(&archive(&[wrong, empty]));
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &folder.path().join("out"),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Failed, "{report:?}");
    let error = report.error.as_ref().unwrap();
    assert!(damaged_or_encrypted(error), "{error:?}");
    assert_eq!(report.unread(), 0, "{report:?}");
    assert_eq!(report.completed_entries, [1]);
    assert!(!folder.path().join("out/WRONG").exists());
}

#[test]
fn arc_a_file_with_a_password_is_read_once_it_is_given() {
    let digest = |bytes: &[u8]| format!("{:x}", Sha256::digest(bytes));
    let mixed = "d32c38223e006c1977f554d66282e5883390cf18eb8b8e2c8cfd7e0a0a29187d";
    let text = "05cd6342d22c3a57bcc2977728065fbba2baf0478c138e885210c408eaca22d3";
    let snapshot = direct("garbled.arc");
    assert_eq!(names(&snapshot), ["mixed.txt", "text.txt"]);
    // The archive does not say which file has one.
    assert!(!snapshot.entries.iter().any(|entry| entry.encrypted));
    assert_eq!(snapshot.password_status(), PasswordStatus::Unmarked);
    assert_eq!(detail(&snapshot, None, "Password"), None);
    assert_eq!(digest(&read(&snapshot, 1).unwrap()), text);
    assert!(!snapshot.may_need_password(0) && !snapshot.may_need_password(1));
    let error = read(&snapshot, 0).unwrap_err();
    assert!(damaged_or_encrypted(&error), "{error:?}");
    let message = error.to_string();
    assert!(message.contains("damaged") && message.contains("password"));
    assert!(snapshot.may_need_password(0) && !snapshot.may_need_password(1));
    snapshot.password_was_asked();
    assert!(!snapshot.may_need_password(0));
    let report = test(&snapshot);
    assert_eq!(report.damaged, 1, "{report:?}");

    let limits = StreamLimits::user_started();
    let token = CancellationToken::new();
    let given = |text: &str| ArchivePassword::new(text.into()).unwrap();
    snapshot.unlock(&given("wrong"), Some(0), &token).unwrap();
    assert_eq!(snapshot.password_status(), PasswordStatus::Unchecked);
    for error in [
        read(&snapshot, 0).unwrap_err(),
        copy(&snapshot, 0, &limits, &token, &mut io::sink()).unwrap_err(),
    ] {
        assert!(
            matches!(
                error,
                ArchiveError::WrongPassword {
                    entry_id: Some(0),
                    evidence: PasswordEvidence::Checksum,
                }
            ),
            "{error:?}"
        );
    }
    // A file without a password is read as before.
    assert_eq!(digest(&read(&snapshot, 1).unwrap()), text);
    assert_eq!(snapshot.password_status(), PasswordStatus::Unchecked);

    // The programs of the time wrote the password in capitals.
    for password in ["secret", "SECRET", "Secret"] {
        snapshot.unlock(&given(password), None, &token).unwrap();
        assert_eq!(digest(&read(&snapshot, 0).unwrap()), mixed, "{password}");
        assert_eq!(digest(&read(&snapshot, 1).unwrap()), text, "{password}");
        assert_eq!(snapshot.password_status(), PasswordStatus::Checked);
    }
    let report = test(&snapshot);
    assert_eq!(report.outcome, TestOutcome::Verified, "{report:?}");
    snapshot.forget_password();
    assert!(read(&snapshot, 0).is_err());
}

#[test]
fn arc_cancel_stops_while_a_password_is_tried() {
    let plain = vec![b'A'; 8 << 20];
    let garbled: Vec<u8> = plain
        .iter()
        .zip(b"SECRET".iter().cycle())
        .map(|(byte, key)| byte ^ key)
        .collect();
    let (_folder, snapshot) = opened(&archive(&[Member::packed(b"STORED", 2, &garbled, &plain)]));
    let token = CancellationToken::new();
    let password = ArchivePassword::new("secret".into()).unwrap();
    snapshot.unlock(&password, None, &token).unwrap();
    // Once while the password is compared, and once while the file is written.
    cancel_inside(&snapshot, 0, 1 << 20);
    let limits = StreamLimits::user_started();
    let policy = FilenamePolicy::default();
    let mut stream = snapshot
        .session
        .begin_stream(&policy, &limits, &token)
        .unwrap();
    let mut output = Vec::new();
    let error = stream
        .copy_entry(0, &mut output, &mut |_| token.cancel())
        .unwrap_err();
    assert!(matches!(error, ArchiveError::Cancelled), "{error:?}");
    assert!(output.is_empty());
}

/// The packed bytes of text.txt with each method.
fn packed_texts() -> Vec<(u8, Vec<u8>)> {
    ["crunched.arc", "squashed.arc"]
        .into_iter()
        .chain(["method5.arc", "method6.arc", "method7.arc"])
        .map(|name| {
            let snapshot = direct(name);
            let text = entry(&snapshot, "text.txt");
            let at = usize::try_from(text.local_header_offset).unwrap();
            let bytes = std::fs::read(fixture(name)).unwrap();
            let packed = usize::try_from(text.compressed_size).unwrap();
            (bytes[at + 1], bytes[at + 29..at + 29 + packed].to_vec())
        })
        .collect()
}

#[test]
fn arc_a_declared_size_larger_than_the_data_ends_as_damage() {
    for (method, packed) in packed_texts() {
        let huge = Member {
            size: u32::MAX,
            ..Member::packed(b"HUGE", method, &packed, b"")
        };
        let (_folder, snapshot) = opened(&archive(&[huge]));
        let began = Instant::now();
        let error = copy(
            &snapshot,
            0,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut io::sink(),
        )
        .unwrap_err();
        assert!(damaged_or_encrypted(&error), "method {method}: {error:?}");
        assert!(began.elapsed() < Duration::from_secs(20), "method {method}");
    }
}

#[test]
fn arc_bad_codes_and_trees_are_damage() {
    // A first code that names no byte, a code from nowhere, 17 bits, a tree
    // of 257 branches, a branch that is not there, and a value of no byte.
    for (method, packed) in [
        (5, &b"\x00\x10\x00"[..]),
        (6, b"\x04\x00\x05"),
        (8, b"\x11\x00\x00"),
        (8, b"\x0c\xff\xff"),
        (8, b""),
        (9, b"\xff\xff\xff"),
        (4, b"\x01\x01\x00\x00"),
        (4, b"\x01\x00\x05\x00\x05\x00\xff"),
        (4, b"\x01\x00\x00\x80\x00\x80\xff"),
        (4, b"\x01\x00\x00"),
        (4, b"\x00\x00\xff"),
        (3, b"A"),
    ] {
        let member = Member {
            size: 100,
            ..Member::packed(b"BAD", method, packed, b"")
        };
        let (_folder, snapshot) = opened(&archive(&[member]));
        let error = read(&snapshot, 0).unwrap_err();
        assert!(
            damaged_or_encrypted(&error) || packed.is_empty() && invalid_archive(&error),
            "{method} {packed:02x?}: {error:?}"
        );
    }
}

#[test]
fn arc_runs_repeat_a_byte_and_escape_their_marker() {
    let packed = b"A\x90\x05\x90\x00B\x90\x01C";
    let plain = b"AAAAA\x90BC";
    let (_folder, snapshot) = opened(&archive(&[Member::packed(b"R", 3, packed, plain)]));
    assert_eq!(read(&snapshot, 0).unwrap(), plain);
}

#[test]
fn arc_limits_stop_the_list_and_the_output() {
    let path = fixture("crunched.arc");
    for limits in [
        ArchiveLimits {
            max_entries: 1,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 100,
            ..ArchiveLimits::default()
        },
    ] {
        let error = open_with(&path, &limits).unwrap_err();
        assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    }
    let snapshot = direct("crunched.arc");
    let id = entry(&snapshot, "mixed.txt").id;
    let mut output = Vec::new();
    let limits = StreamLimits {
        max_entry_bytes: 5630,
        ..StreamLimits::user_started()
    };
    let error = copy(
        &snapshot,
        id,
        &limits,
        &CancellationToken::new(),
        &mut output,
    )
    .unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    assert!(output.len() <= 5630);

    let limits = ArchiveLimits {
        decoder_memory: DecoderMemory::Background(16 * 1024),
        ..ArchiveLimits::default()
    };
    let policy = FilenamePolicy::default();
    let cancel = CancellationToken::new();
    assert!(matches!(
        snapshot.session.preview(id, &policy, &limits, &cancel),
        Err(ArchiveError::MemoryNeeded { .. })
    ));
    assert!(snapshot.session.copy_workspace(id).unwrap() >= MEMORY);
}

#[test]
fn arc_cancel_stops_inside_one_file() {
    const SIZE: usize = 32 << 20;
    let plain = vec![b'A'; SIZE];
    // Runs of 255 letters, the largest that the format has.
    let runs = b"A\x90\xff".repeat(SIZE / 255 + 1);
    for member in [
        Member::stored(b"STORED", &plain),
        Member::packed(b"PACKED", 3, &runs, &plain),
    ] {
        let (_folder, snapshot) = opened(&archive(&[member]));
        cancel_inside(&snapshot, 0, 1 << 20);
    }
}

#[test]
fn arc_a_packed_file_respects_the_output_limit() {
    const SIZE: usize = 8 << 20;
    let runs = b"A\x90\xff".repeat(SIZE / 255 + 1);
    let plain = vec![b'A'; SIZE];
    let (_folder, snapshot) = opened(&archive(&[Member::packed(b"BOMB", 3, &runs, &plain)]));
    let limits = ArchiveLimits {
        max_preview_bytes: 1 << 20,
        ..ArchiveLimits::default()
    };
    let error = preview_entry(&snapshot, 0, &limits, &CancellationToken::new()).unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
}

#[test]
fn arc_opens_without_a_private_copy_for_a_preview() {
    let snapshot = open_archive_for_preview(
        &fixture("squashed.arc"),
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(snapshot.capabilities.provider, "arc-rs");
}

/// Each fixture with single bytes changed: the first header, and a sample of
/// the data.
#[test]
fn arc_changed_bytes_never_panic_or_hang() {
    let mut opened = 0;
    for (name, step) in [
        ("crunched.arc", 911),
        ("squashed.arc", 911),
        ("method5.arc", 1511),
        ("method7.arc", 1511),
    ] {
        let original = std::fs::read(fixture(name)).unwrap();
        let positions = (0..original.len()).filter(|at| *at < 40 || at % step == 0);
        opened += change_bytes(&original, positions);
    }
    assert!(opened > 100, "only {opened} copies opened");
}
