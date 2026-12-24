//! ACE archives that a script wrote with every kind of block. ACE 2.0 and
//! acefile unpack them to the files whose digests are in
//! `tests/fixtures/ace/manifest.txt`. Archives built here have hostile names,
//! wrong lengths and blocks that no program writes.

use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::bits::Tree;
use super::format::crc32;
use super::lz77::DICTIONARY;
use crate::archive::members::test_support::{
    Folder, cancel_inside, change_bytes, copy, detail, entry, extract_refusal, leaves_out, names,
    not_recognized_in_fixtures, open_with, opened, read, refused, test,
};
use crate::archive::members::{CHUNK, hex};
use crate::archive::registry::{open_archive_for_preview, preview_entry};
use crate::archive::{
    ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSnapshot, CancellationToken,
    DecoderMemory, EntryKind, FilenameChoice, FilenameEncoding, FilenamePolicy, OpenProgressSink,
    PasswordEvidence, PasswordStatus, StreamLimits, TestOutcome,
};

mod blocks;
mod volumes;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/ace")
        .join(name)
}

fn direct(name: &str) -> ArchiveSnapshot {
    open_with(&fixture(name), &ArchiveLimits::default()).unwrap()
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

const SOLID: u16 = 0x8000;
const PASSWORD: u16 = 0x4000;
const VOLUME: u16 = 0x0800;
const AFTER: u16 = 0x2000;
const BEFORE: u16 = 0x1000;

fn header(body: &[u8]) -> Vec<u8> {
    let crc = crc32(body) as u16;
    let size = u16::try_from(body.len()).unwrap();
    [&crc.to_le_bytes()[..], &size.to_le_bytes(), body].concat()
}

fn main_header(flags: u16, volume: u8) -> Vec<u8> {
    let mut body = vec![0];
    body.extend_from_slice(&(0x100 | flags).to_le_bytes());
    body.extend_from_slice(b"**ACE**\x14\x14\x02");
    body.push(volume);
    body.extend_from_slice(&[0xa3, 0x20, 0x43, 0x2a]);
    body.extend_from_slice(&[0; 9]);
    header(&body)
}

/// A file as its header describes it.
#[derive(Clone)]
struct Member<'a> {
    name: &'a [u8],
    packed: &'a [u8],
    method: u8,
    size: u64,
    crc: u32,
    flags: u16,
    attributes: u32,
}

impl<'a> Member<'a> {
    fn stored(name: &'a [u8], data: &'a [u8]) -> Self {
        Self::packed(name, 0, data, data)
    }

    fn packed(name: &'a [u8], method: u8, packed: &'a [u8], plain: &[u8]) -> Self {
        Self {
            name,
            packed,
            method,
            size: plain.len() as u64,
            crc: crc32(plain),
            flags: 0,
            attributes: 0x20,
        }
    }

    fn folder(name: &'a [u8]) -> Self {
        Self {
            attributes: 0x10,
            ..Self::stored(name, b"")
        }
    }

    fn body(&self, wide: bool) -> Vec<u8> {
        let mut body = vec![if wide { 3 } else { 1 }];
        let flags = self.flags | 1 | if wide { 4 } else { 0 };
        body.extend_from_slice(&flags.to_le_bytes());
        for size in [self.packed.len() as u64, self.size] {
            let bytes = size.to_le_bytes();
            body.extend_from_slice(if wide { &bytes } else { &bytes[..4] });
        }
        body.extend_from_slice(&[0xa3, 0x20, 0x43, 0x2a]);
        body.extend_from_slice(&self.attributes.to_le_bytes());
        body.extend_from_slice(&self.crc.to_le_bytes());
        body.extend_from_slice(&[self.method, 3, 12, 0, 0, 0]);
        body.extend_from_slice(&u16::try_from(self.name.len()).unwrap().to_le_bytes());
        body.extend_from_slice(self.name);
        body
    }

    fn bytes(&self) -> Vec<u8> {
        let wide = u32::try_from(self.size).is_err();
        [header(&self.body(wide)), self.packed.to_vec()].concat()
    }
}

fn archive_with(main: Vec<u8>, members: &[Member]) -> Vec<u8> {
    let members = members.iter().map(Member::bytes);
    std::iter::once(main).chain(members).flatten().collect()
}

fn archive(members: &[Member]) -> Vec<u8> {
    archive_with(main_header(0, 0), members)
}

fn invalid_archive(error: &ArchiveError) -> bool {
    matches!(error, ArchiveError::InvalidArchive(_))
}

fn password(text: &str) -> ArchivePassword {
    ArchivePassword::new(text.into()).unwrap()
}

fn unlocked(snapshot: &ArchiveSnapshot, text: &str) -> Result<(), ArchiveError> {
    snapshot.unlock_for_extraction(
        &password(text),
        None,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
    )
}

/// Every file of `snapshot` is one that ACE 2.0 unpacked from `name`.
fn matches_manifest(snapshot: &ArchiveSnapshot, name: &str) {
    let manifest = std::fs::read_to_string(fixture("manifest.txt")).unwrap();
    let mut rows = 0;
    for entry in &snapshot.entries {
        if entry.is_directory {
            continue;
        }
        let bytes = read(snapshot, entry.id).unwrap();
        let line = format!(
            "entry {name} {} {} {}",
            bytes.len(),
            digest(&bytes),
            entry.name.shown()
        );
        assert!(manifest.lines().any(|row| row == line), "{line}");
        assert_eq!(entry.crc32, crc32fast::hash(&bytes));
        rows += 1;
    }
    let start = format!("entry {name} ");
    let listed = manifest.lines().filter(|row| row.starts_with(&start));
    assert_eq!(rows, listed.count(), "{name}");
}

#[test]
fn ace_every_kind_of_block_is_what_ace_unpacks() {
    let snapshot = direct("blocks.ace");
    assert_eq!(snapshot.capabilities.format.id, "ace");
    assert_eq!(snapshot.capabilities.provider, "ace-rs");
    assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    matches_manifest(&snapshot, "blocks.ace");
    for (name, codec) in [
        ("TEXT/ACE1.TXT", "ace1"),
        ("TEXT/ACE2.TXT", "ace2"),
        ("SOUND/LOW.RAW", "ace2"),
        ("STORED.BIN", "stored"),
    ] {
        let entry = entry(&snapshot, name);
        assert_eq!(entry.container.codec.as_deref(), Some(codec), "{name}");
        assert_eq!(entry.modified.as_deref(), Some("2001-02-03 04:05:06"));
        assert_eq!(entry.kind, EntryKind::File);
    }
    let folder = entry(&snapshot, "SOUND/");
    assert_eq!(folder.kind, EntryKind::Directory);
    let report = test(&snapshot);
    assert_eq!(report.outcome, TestOutcome::Verified, "{report:?}");
    assert_eq!((report.unverified, report.damaged), (0, 0));
}

#[test]
fn ace_info_shows_what_the_headers_say() {
    let snapshot = direct("blocks.ace");
    let archive = |label| detail(&snapshot, None, label);
    assert_eq!(archive("Needs ACE version").as_deref(), Some("2.0"));
    assert_eq!(archive("Host system").as_deref(), Some("MS-DOS"));
    assert_eq!(archive("Created").as_deref(), Some("2001-02-03 04:05:06"));
    assert_eq!(archive("Methods").as_deref(), Some("ace1, ace2, stored"));
    assert_eq!(archive("Solid"), None);
    let properties = snapshot.session.metadata_properties(None);
    assert_eq!(
        properties.decoded_comment.as_deref(),
        Some("Made by make_ace.py\r\n")
    );
    assert_eq!(properties.header_encrypted, Some(false));
    assert_eq!(properties.volume_count, Some(1));
    let table = entry(&snapshot, "TABLE.BIN").id;
    let of_file = |label| detail(&snapshot, Some(table), label);
    assert_eq!(of_file("Method").as_deref(), Some("2 (ACE 2)"));
    assert_eq!(of_file("Dictionary").as_deref(), Some("4,096 KiB"));
    assert_eq!(of_file("Attributes").as_deref(), Some("archive"));
    let properties = snapshot.session.metadata_properties(Some(table));
    assert_eq!(properties.decoded_comment.as_deref(), Some("One block"));

    let solid = direct("solid.ace");
    assert_eq!(detail(&solid, None, "Solid").as_deref(), Some("Yes"));
    let third = entry(&solid, "THIRD.TXT").id;
    assert_eq!(
        detail(&solid, Some(third), "Decoded before it").as_deref(),
        Some("7,500 bytes of a solid archive")
    );
}

#[test]
fn ace_a_comment_that_is_damaged_does_not_stop_the_archive() {
    let mut body = main_header(2, 0)[4..].to_vec();
    body.extend_from_slice(&[3, 0, 0xff, 0xff, 0xff]);
    let member = Member::stored(b"A.TXT", b"text").bytes();
    let (_folder, snapshot) = opened(&[header(&body), member].concat());
    assert_eq!(
        snapshot.warnings,
        ["The comment of the archive is damaged and is not shown."]
    );
    assert_eq!(read(&snapshot, 0).unwrap(), b"text");
}

/// A comment of 162 bytes with its length, which unpacks to 32,767: three
/// times one letter, and matches of the greatest length.
fn long_comment() -> Vec<u8> {
    let start = [
        0xa0, 0x00, 0x02, 0x1b, 0xff, 0xff, 0x7b, 0xef, 0xbd, 0x48, 0xbd, 0xf7, 0x9e, 0xfe, 0x98,
        0xde, 0x7b, 0xef, 0xff, 0xff, 0xff, 0x7f,
    ];
    let end = [0x00, 0x00, 0xe0, 0xff];
    let mut packed = start.to_vec();
    packed.resize(162 - end.len(), 0xff);
    packed.extend(end);
    packed
}

/// Every file can have a comment that unpacks to 200 times its size.
#[test]
fn ace_comments_are_held_as_they_are_packed() {
    let packed = long_comment();
    let mut bytes = main_header(0, 0);
    for name in [b"A.TXT", b"B.TXT"] {
        let member = Member {
            flags: 2,
            ..Member::stored(name, b"text")
        };
        let comment = if name == b"A.TXT" {
            &packed[..]
        } else {
            &[3, 0, 0xff, 0xff, 0xff]
        };
        bytes.extend(header(&[&member.body(false)[..], comment].concat()));
        bytes.extend(b"text");
    }
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(snapshot.entries[0].raw_comment_hex, hex(&packed[2..]));
    let properties = snapshot.session.metadata_properties(Some(0));
    assert_eq!(properties.decoded_comment.unwrap(), "a".repeat(32_767));
    assert_eq!(detail(&snapshot, Some(0), "Comment"), None);
    let properties = snapshot.session.metadata_properties(Some(1));
    assert_eq!(properties.decoded_comment, None);
    assert_eq!(
        detail(&snapshot, Some(1), "Comment").as_deref(),
        Some("Damaged, not shown")
    );
    assert_eq!(read(&snapshot, 1).unwrap(), b"text");
}

/// Reads the files of `snapshot` in `order` in one pass.
fn in_order(snapshot: &ArchiveSnapshot, order: &[u64]) -> Vec<Vec<u8>> {
    let policy = FilenamePolicy::default();
    let limits = StreamLimits::user_started();
    let token = CancellationToken::new();
    let mut stream = snapshot
        .session
        .begin_stream(&policy, &limits, &token)
        .unwrap();
    let files = order.iter().map(|&id| {
        let mut bytes = Vec::new();
        stream.copy_entry(id, &mut bytes, &mut |_| {}).unwrap();
        bytes
    });
    let files = files.collect();
    stream.finish().unwrap();
    files
}

#[test]
fn ace_a_solid_archive_is_read_in_any_order() {
    let snapshot = direct("solid.ace");
    matches_manifest(&snapshot, "solid.ace");
    // Entry 2 is a folder.
    let alone: Vec<_> = (0..5)
        .map(|id| read(&snapshot, id).unwrap_or_default())
        .collect();
    for order in [
        [0, 1, 3, 4, 4],
        [4, 3, 1, 0, 0],
        [1, 0, 4, 4, 3],
        [3, 4, 0, 1, 3],
    ] {
        let expected: Vec<_> = order.iter().map(|&id| alone[id as usize].clone()).collect();
        assert_eq!(in_order(&snapshot, &order), expected, "{order:?}");
    }
    assert_eq!(test(&snapshot).outcome, TestOutcome::Verified);
}

/// A file that does not repeat bytes of the damaged one is right, and its
/// CRC-32 says so.
#[test]
fn ace_damage_in_a_solid_archive_is_named_and_later_files_are_tried() {
    let mut bytes = std::fs::read(fixture("solid.ace")).unwrap();
    let at = bytes.windows(9).position(|name| name == b"FIRST.TXT");
    bytes[at.unwrap() + 700] ^= 0x10;
    let (_folder, snapshot) = opened(&bytes);
    let whole = direct("solid.ace");
    let error = read(&snapshot, 0).unwrap_err();
    assert!(invalid_archive(&error), "{error:?}");
    // The sound in it repeats nothing.
    assert_eq!(read(&snapshot, 1).unwrap(), read(&whole, 1).unwrap());
    let error = read(&snapshot, 3).unwrap_err().to_string();
    assert!(error.contains("“FIRST.TXT” before this file"), "{error}");
    let report = test(&snapshot);
    assert!(report.damaged >= 2, "{report:?}");
    assert!(report.bytes_verified >= 1500, "{report:?}");
}

/// The files after a damaged one go on from it. Starting again for each of
/// them would decode the whole archive as often as it has damaged files.
#[test]
fn ace_a_solid_archive_is_decoded_once_after_damage() {
    let data = vec![b'a'; 5000];
    let names: Vec<String> = (0..50).map(|number| format!("{number}")).collect();
    let member = |name| Member {
        flags: SOLID,
        ..Member::stored(name, &data)
    };
    let mut members: Vec<_> = names.iter().map(|name| member(name.as_bytes())).collect();
    let good = 49;
    for member in &mut members[..good] {
        member.crc ^= 1;
    }
    let (_folder, snapshot) = opened(&archive_with(main_header(SOLID, 0), &members));
    let policy = FilenamePolicy::default();
    let limits = StreamLimits::user_started();
    let token = CancellationToken::new();
    let mut stream = snapshot
        .session
        .begin_stream(&policy, &limits, &token)
        .unwrap();
    for id in 0..members.len() as u64 {
        let mut output = Vec::new();
        let result = stream.copy_entry(id, &mut output, &mut |_| {});
        if id == good as u64 {
            result.unwrap();
            assert_eq!(output, data);
        } else {
            assert!(invalid_archive(&result.unwrap_err()));
            assert!(stream.resume_after_entry_error());
        }
    }
    let totals = stream.finish().unwrap();
    assert_eq!(totals.bytes_discarded, 0);
    assert!(totals.bytes_read < 2 * 50 * 5000, "{totals:?}");
    let damaged: Vec<_> = (0..good as u64).collect();
    leaves_out(&snapshot, &damaged);
}

#[test]
fn ace_files_with_a_password_are_read_with_it_only() {
    let locked = direct("locked.ace");
    assert_eq!(names(&locked), ["LOCKED.TXT", "STORED.TXT", "OPEN.TXT"]);
    let encrypted: Vec<_> = locked.entries.iter().map(|entry| entry.encrypted).collect();
    assert_eq!(encrypted, [true, true, false]);
    assert_eq!(
        detail(&locked, None, "Encrypted files").as_deref(),
        Some("2")
    );
    assert_eq!(locked.password_status(), PasswordStatus::Missing);
    // The other file needs none.
    assert_eq!(read(&locked, 2).unwrap().len(), 700);
    let error = read(&locked, 0).unwrap_err();
    assert!(
        matches!(error, ArchiveError::PasswordRequired { entry_id: Some(0) }),
        "{error:?}"
    );

    // ACE has nothing to check a password with but the CRC-32 of a file.
    locked
        .unlock(&password("Secret"), Some(0), &CancellationToken::new())
        .unwrap();
    for id in [0, 1] {
        let error = read(&locked, id).unwrap_err();
        let ArchiveError::WrongPassword { entry_id, evidence } = error else {
            panic!("{error:?}");
        };
        assert_eq!(entry_id, Some(id));
        assert_eq!(evidence, PasswordEvidence::Checksum);
    }
    assert!(unlocked(&locked, "wrong").is_err());
    unlocked(&locked, "secret").unwrap();
    matches_manifest(&locked, "locked.ace");
    assert_eq!(locked.password_status(), PasswordStatus::Checked);
    assert_eq!(test(&locked).outcome, TestOutcome::Verified);
}

/// The data that a file repeats can be in one before it that is encrypted.
#[test]
fn ace_a_solid_file_after_one_with_a_password_needs_it_too() {
    let locked = Member {
        flags: PASSWORD | SOLID,
        ..Member::stored(b"LOCKED", &[7; 16])
    };
    let after = Member {
        flags: SOLID,
        ..Member::stored(b"AFTER", b"after")
    };
    let main = main_header(SOLID, 0);
    let first = Member::stored(b"FIRST", b"first");
    let (_folder, snapshot) = opened(&archive_with(main, &[first, locked, after]));
    assert_eq!(read(&snapshot, 0).unwrap(), b"first");
    assert!(!snapshot.entries[2].encrypted);
    for id in [1, 2] {
        let error = read(&snapshot, id).unwrap_err();
        assert!(
            matches!(error, ArchiveError::PasswordRequired { .. }),
            "{error:?}"
        );
    }
}

#[test]
fn ace_is_recognized_by_a_checked_main_header() {
    let good = archive(&[Member::stored(b"A.TXT", b"text")]);
    let folder = Folder::new();
    let limits = ArchiveLimits::default();
    // The name does not matter.
    for name in ["a.ace", "a.bin", "none"] {
        let snapshot = open_with(&folder.write(name, &good), &limits).unwrap();
        assert_eq!(snapshot.capabilities.format.id, "ace", "{name}");
    }
    // A header that is damaged is named as one.
    let mut bad = good.clone();
    bad[20] ^= 1;
    let error = open_with(&folder.write("bad.ace", &bad), &limits).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("the main header does not match its CRC"),
        "{error}"
    );
    // The signature elsewhere, or a file that only starts like an archive.
    for bytes in [
        &b"**ACE** is a text"[..],
        b"0123456**ACE** is a text",
        b"\0\0\x1b\0\x01\0\0**ACE**0123456789012345678901234567890",
        &good[..13],
    ] {
        let error = refused(bytes);
        assert!(!invalid_archive(&error), "{error:?}");
    }
}

#[test]
fn ace_takes_no_other_fixture() {
    not_recognized_in_fixtures(&super::AceProvider, &["ace", "c00", "c01"]);
}

#[test]
fn ace_names_follow_the_chosen_encoding() {
    let bytes = archive(&[
        Member::stored(b"F\x81R\\\x84\\\x94.TXT", b"text"),
        Member::folder(b"F\x81R"),
    ]);
    let (_folder, snapshot) = opened(&bytes);
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::Cp437),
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
    assert_eq!(entries[0].name.shown(), "FüR/ä/ö.TXT");
    assert_eq!(entries[1].name.shown(), "FüR/");
}

#[test]
fn ace_dangerous_names_are_not_extracted() {
    for name in [
        &b"..\\A.TXT"[..],
        b"DIR\\..\\..\\A.TXT",
        b"\\A.TXT",
        b"/A.TXT",
        b"C:\\A.TXT",
        b"C:A.TXT",
        b"\\\\SERVER\\SHARE\\A.TXT",
        b"A\0B",
        b"",
    ] {
        let (_folder, snapshot) = opened(&archive(&[Member::stored(name, b"text")]));
        assert_eq!(read(&snapshot, 0).unwrap(), b"text");
        let error = extract_refusal(&snapshot);
        assert!(
            !matches!(error, ArchiveError::Io(_)),
            "{}: {error:?}",
            String::from_utf8_lossy(name)
        );
    }
}

#[test]
fn ace_lengths_past_the_end_stop_the_list_with_a_reason() {
    let first = Member::stored(b"FIRST.TXT", b"first");
    let second = Member::stored(b"SECOND.TXT", b"second");
    let whole = archive(&[first.clone(), second.clone()]);
    let two = archive(std::slice::from_ref(&first)).len();
    for (cut, reason) in [
        (whole.len() - 1, "goes on past the end of the archive"),
        (two + 20, "is cut short"),
        (two + 3, "is cut short"),
    ] {
        let (_folder, snapshot) = opened(&whole[..cut]);
        assert_eq!(names(&snapshot), ["FIRST.TXT"], "{cut}");
        assert!(
            snapshot.warnings[0].contains(reason),
            "{:?}",
            snapshot.warnings
        );
        assert_eq!(read(&snapshot, 0).unwrap(), b"first");
        let report = test(&snapshot);
        assert_ne!(report.outcome, TestOutcome::Verified, "{report:?}");
    }
    // A header that is damaged.
    let mut bytes = whole.clone();
    bytes[two + 12] ^= 1;
    let (_folder, snapshot) = opened(&bytes);
    assert!(snapshot.warnings[0].contains("does not match its CRC"));
    // Sizes of 64 bits.
    for (packed, size) in [(u64::MAX, 5), (6, u64::MAX)] {
        let mut body = second.body(true);
        body[3..11].copy_from_slice(&packed.to_le_bytes());
        body[11..19].copy_from_slice(&size.to_le_bytes());
        let mut bytes = archive(std::slice::from_ref(&first));
        bytes.extend_from_slice(&header(&body));
        bytes.extend_from_slice(b"second");
        let (_folder, snapshot) = opened(&bytes);
        assert_eq!(read(&snapshot, 0).unwrap(), b"first");
        if packed == 6 {
            assert_eq!(snapshot.entries[1].size, u64::MAX);
            let mut output = Vec::new();
            let limits = StreamLimits::user_started();
            let token = CancellationToken::new();
            let error = copy(&snapshot, 1, &limits, &token, &mut output).unwrap_err();
            assert!(!matches!(error, ArchiveError::Io(_)), "{error:?}");
            assert!(output.len() <= 6);
        } else {
            assert_eq!(snapshot.entries.len(), 1);
        }
    }
}

#[test]
fn ace_sizes_of_64_bits_are_read() {
    let member = Member::stored(b"WIDE.TXT", b"wide");
    let bytes = [
        main_header(0, 0),
        header(&member.body(true)),
        b"wide".to_vec(),
    ];
    let (_folder, snapshot) = opened(&bytes.concat());
    assert_eq!(names(&snapshot), ["WIDE.TXT"]);
    assert_eq!(read(&snapshot, 0).unwrap(), b"wide");
}

#[test]
fn ace_other_records_and_bytes_after_the_archive_are_named() {
    let record = |kind: u8, flags: u16, data: &[u8]| {
        let mut body = vec![kind];
        body.extend_from_slice(&flags.to_le_bytes());
        if flags & 1 != 0 {
            body.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
            if flags & 4 != 0 {
                body.extend_from_slice(&[0; 4]);
            }
        }
        [header(&body), data.to_vec()].concat()
    };
    let bytes = [
        main_header(0x6000, 0),
        record(2, 1, b"recovery"),
        Member::stored(b"A.TXT", b"text").bytes(),
        record(5, 5, b"recovery too"),
        record(9, 1, b"later"),
        record(10, 0, b""),
        Member::stored(b"B.TXT", b"more").bytes(),
        vec![0; 100],
    ]
    .concat();
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(names(&snapshot), ["A.TXT", "B.TXT"]);
    assert_eq!(read(&snapshot, 1).unwrap(), b"more");
    let archive = |label| detail(&snapshot, None, label);
    assert_eq!(
        archive("Recovery record").as_deref(),
        Some("20 bytes, not used")
    );
    assert_eq!(archive("Other records").as_deref(), Some("2, not read"));
    assert_eq!(archive("Locked").as_deref(), Some("Yes"));
    assert_eq!(
        snapshot.warnings,
        [format!(
            "The file has 100 bytes after the archive ends at {}, which are no part of it.",
            bytes.len() - 100
        )]
    );
}

#[test]
fn ace_a_file_must_match_its_size_and_crc() {
    let mut wrong_crc = Member::stored(b"A.TXT", b"text");
    wrong_crc.crc ^= 1;
    let mut short = Member::stored(b"A.TXT", b"text");
    short.size = 5;
    // ACE pads the data of a stored file with a password, so more packed
    // data than the size is no damage by itself.
    let mut long = Member::stored(b"A.TXT", b"text");
    long.size = 3;
    for member in [wrong_crc, short, long] {
        let (_folder, snapshot) = opened(&archive(&[member, Member::stored(b"B", b"good")]));
        let error = read(&snapshot, 0).unwrap_err();
        assert!(invalid_archive(&error), "{error:?}");
        assert_eq!(read(&snapshot, 1).unwrap(), b"good");
        let report = test(&snapshot);
        assert_eq!((report.damaged, report.bytes_verified), (1, 4));
    }
}

/// ACE 2.0 writes an empty file without packed data and with the CRC-32 of no
/// bytes.
#[test]
fn ace_an_empty_file_is_checked_too() {
    let mut wrong_crc = Member::stored(b"A.TXT", b"");
    wrong_crc.crc = 0x1234_5678;
    let mut with_data = Member::stored(b"A.TXT", b"");
    with_data.packed = b"data";
    for member in [wrong_crc, with_data] {
        let (_folder, snapshot) = opened(&archive(&[member, Member::stored(b"B", b"")]));
        let error = read(&snapshot, 0).unwrap_err();
        assert!(invalid_archive(&error), "{error:?}");
        assert_eq!(read(&snapshot, 1).unwrap(), b"");
        assert_eq!(test(&snapshot).damaged, 1);
    }
}

#[test]
fn ace_unknown_methods_are_refused_by_name() {
    let mut later = Member::stored(b"LATER", b"later");
    later.method = 3;
    let (_folder, snapshot) = opened(&archive(&[later, Member::stored(b"B", b"good")]));
    assert_eq!(
        snapshot.entries[0].warnings,
        ["Not read: the file uses ACE method 3, and ArcForge reads methods 0 to 2."]
    );
    assert!(read(&snapshot, 0).is_err());
    assert_eq!(read(&snapshot, 1).unwrap(), b"good");
}

#[test]
fn ace_limits_stop_the_list_and_the_output() {
    let path = fixture("blocks.ace");
    for limits in [
        ArchiveLimits {
            max_entries: 1,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_read_bytes: 24,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 300,
            ..ArchiveLimits::default()
        },
    ] {
        let error = open_with(&path, &limits).unwrap_err();
        assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    }
    let snapshot = direct("blocks.ace");
    let id = entry(&snapshot, "TEXT/ACE1.TXT").id;
    for limits in [
        StreamLimits {
            max_entry_bytes: 5999,
            ..StreamLimits::user_started()
        },
        StreamLimits {
            max_total_bytes: 5999,
            ..StreamLimits::user_started()
        },
    ] {
        let mut output = Vec::new();
        let token = CancellationToken::new();
        let error = copy(&snapshot, id, &limits, &token, &mut output).unwrap_err();
        assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
        assert!(output.len() <= 5999);
    }
}

/// The dictionary of 4 MiB is asked for before it is taken, and a small file
/// needs less.
#[test]
fn ace_the_decoder_asks_for_its_memory() {
    let data = vec![b'a'; 3 << 20];
    let main = main_header(SOLID, 0);
    let member = |name| Member {
        flags: SOLID,
        ..Member::stored(name, &data)
    };
    let (_folder, snapshot) = opened(&archive_with(main, &[member(b"A"), member(b"B")]));
    for (id, memory, enough) in [
        (0, 3 << 20, false),
        (0, 4 << 20, true),
        (1, DICTIONARY as u64, false),
        (1, 5 << 20, true),
    ] {
        let limits = StreamLimits {
            decoder_memory: DecoderMemory::Background(memory),
            ..StreamLimits::user_started()
        };
        let token = CancellationToken::new();
        let result = copy(&snapshot, id, &limits, &token, &mut io::sink());
        match result {
            Ok(()) => assert!(enough, "{id} {memory}"),
            Err(error) => {
                assert!(!enough, "{id} {memory}: {error:?}");
                assert!(
                    matches!(error, ArchiveError::MemoryNeeded { .. }),
                    "{error:?}"
                );
            }
        }
    }
}

/// A file of ACE 2 can hold a picture, which needs its rows in memory, also
/// when a later file of the solid archive is read.
#[test]
fn ace_memory_for_a_picture_counts_for_the_files_after_it() {
    let member = |name, method| Member {
        flags: SOLID,
        ..Member::packed(name, method, b"data", b"data")
    };
    let limits = StreamLimits {
        decoder_memory: DecoderMemory::Background(8 + 4 * CHUNK as u64),
        ..StreamLimits::user_started()
    };
    for (method, enough) in [(0, true), (1, true), (2, false)] {
        let members = [member(b"A", method), member(b"B", 0)];
        let (_folder, snapshot) = opened(&archive_with(main_header(SOLID, 0), &members));
        let token = CancellationToken::new();
        let result = copy(&snapshot, 1, &limits, &token, &mut io::sink());
        let needed = matches!(result, Err(ArchiveError::MemoryNeeded { .. }));
        assert_eq!(needed, !enough, "{method}: {result:?}");
    }
}

#[test]
fn ace_cancel_stops_inside_one_file_and_before_a_solid_one() {
    let data = vec![b'a'; 8 << 20];
    let main = main_header(SOLID, 0);
    let member = |name| Member {
        flags: SOLID,
        ..Member::stored(name, &data)
    };
    let (_folder, snapshot) = opened(&archive_with(main, &[member(b"A"), member(b"B")]));
    cancel_inside(&snapshot, 0, 1 << 20);
    // The file before the wanted one gives no output, only progress.
    let token = CancellationToken::new();
    let policy = FilenamePolicy::default();
    let limits = StreamLimits::user_started();
    let mut stream = snapshot
        .session
        .begin_stream(&policy, &limits, &token)
        .unwrap();
    let mut output = Vec::new();
    let error = stream
        .copy_entry(1, &mut output, &mut |_| token.cancel())
        .unwrap_err();
    assert!(matches!(error, ArchiveError::Cancelled), "{error:?}");
    assert!(output.is_empty());
}

#[test]
fn ace_opens_without_a_private_copy_for_a_preview() {
    let limits = ArchiveLimits::default();
    let token = CancellationToken::new();
    let snapshot = open_archive_for_preview(
        &fixture("solid.ace"),
        &FilenamePolicy::default(),
        &limits,
        &token,
    )
    .unwrap();
    assert_eq!(snapshot.capabilities.provider, "ace-rs");
    let id = entry(&snapshot, "THIRD.TXT").id;
    let preview = preview_entry(&snapshot, id, &limits, &token).unwrap();
    assert_eq!(preview.bytes, read(&direct("solid.ace"), id).unwrap());
}

#[test]
fn ace_changed_bytes_never_panic_or_hang() {
    let mut opened = 0;
    for name in ["blocks.ace", "solid.ace", "locked.ace", "parts.c00"] {
        let original = std::fs::read(fixture(name)).unwrap();
        let positions = (0..original.len()).filter(|at| *at < 120 || at % 47 == 0);
        opened += change_bytes(&original, positions);
    }
    assert!(opened > 100, "only {opened} copies opened");
}
