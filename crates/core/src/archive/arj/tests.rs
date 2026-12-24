//! ARJ archives made by ARJ 3.10, and archives built here for what that
//! program does not write: hostile names, wrong lengths, other hosts.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use super::decode::unpack;
use super::format::{Start, start};
use crate::archive::members::test_support::{
    Folder, cancel_inside, change_bytes, copy, detail, entry, extract_refusal, names, open_with,
    opened, read, refused, test,
};
use crate::archive::members::window::WINDOW;
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{
    ArchiveProvider, SignatureRank, open_archive_for_preview, preview_entry,
};
use crate::archive::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSnapshot,
    CancellationToken, DecoderMemory, EntryKind, FilenameChoice, FilenameEncoding, FilenamePolicy,
    OpenProgressSink, PasswordEvidence, PasswordStatus, StreamLimits, TestOutcome,
    UnsupportedLayout,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/arj")
        .join(name)
}

const GARBLED: u8 = 0x01;
const VOLUME: u8 = 0x04;
const PATHSYM: u8 = 0x10;

/// A header with its CRC-32, and `extended` headers after it.
fn header(fixed: &[u8], name: &[u8], comment: &[u8], extended: &[&[u8]]) -> Vec<u8> {
    let mut body = fixed.to_vec();
    for text in [name, comment] {
        body.extend_from_slice(text);
        body.push(0);
    }
    let mut bytes = vec![0x60, 0xea];
    bytes.extend_from_slice(&u16::try_from(body.len()).unwrap().to_le_bytes());
    bytes.extend_from_slice(&body);
    bytes.extend_from_slice(&crc32fast::hash(&body).to_le_bytes());
    for data in extended {
        bytes.extend_from_slice(&u16::try_from(data.len()).unwrap().to_le_bytes());
        bytes.extend_from_slice(data);
        bytes.extend_from_slice(&crc32fast::hash(data).to_le_bytes());
    }
    bytes.extend_from_slice(&[0, 0]);
    bytes
}

/// A file of an archive, with the fields a test changes.
#[derive(Clone)]
struct Member<'a> {
    name: &'a [u8],
    comment: &'a [u8],
    version: u8,
    host: u8,
    flags: u8,
    method: u8,
    kind: u8,
    modifier: u8,
    time: u32,
    size: u32,
    crc: u32,
    mode: u16,
    packed: &'a [u8],
    extended: Vec<&'a [u8]>,
}

impl<'a> Member<'a> {
    fn stored(name: &'a [u8], data: &'a [u8]) -> Self {
        Self::packed(name, 0, data, data)
    }

    fn packed(name: &'a [u8], method: u8, packed: &'a [u8], plain: &[u8]) -> Self {
        Self {
            name,
            comment: b"",
            version: 1,
            host: 0,
            flags: 0,
            method,
            kind: 0,
            modifier: 0,
            time: 0,
            size: u32::try_from(plain.len()).unwrap(),
            crc: crc32fast::hash(plain),
            mode: 0,
            packed,
            extended: Vec::new(),
        }
    }

    fn folder(name: &'a [u8]) -> Self {
        Self {
            kind: 3,
            ..Self::stored(name, b"")
        }
    }

    fn header(&self) -> Vec<u8> {
        let mut fixed = [0_u8; 34];
        fixed[..7].copy_from_slice(&[
            34,
            11,
            self.version,
            self.host,
            self.flags,
            self.method,
            self.kind,
        ]);
        fixed[7] = self.modifier;
        fixed[8..12].copy_from_slice(&self.time.to_le_bytes());
        let packed = u32::try_from(self.packed.len()).unwrap();
        fixed[12..16].copy_from_slice(&packed.to_le_bytes());
        fixed[16..20].copy_from_slice(&self.size.to_le_bytes());
        fixed[20..24].copy_from_slice(&self.crc.to_le_bytes());
        fixed[26..28].copy_from_slice(&self.mode.to_le_bytes());
        header(&fixed, self.name, self.comment, &self.extended)
    }
}

fn main_header(flags: u8, comment: &[u8]) -> Vec<u8> {
    let mut fixed = [0_u8; 34];
    fixed[..7].copy_from_slice(&[34, 11, 1, 0, flags, 0, 2]);
    // 24 December 2026, 13:14:16.
    fixed[8..12].copy_from_slice(&0x5d98_69c8_u32.to_le_bytes());
    header(&fixed, b"TEST.ARJ", comment, &[])
}

const END: [u8; 4] = [0x60, 0xea, 0, 0];

fn archive_with(main: Vec<u8>, members: &[Member]) -> Vec<u8> {
    let mut bytes = main;
    for member in members {
        bytes.extend(member.header());
        bytes.extend_from_slice(member.packed);
    }
    bytes.extend_from_slice(&END);
    bytes
}

fn archive(members: &[Member]) -> Vec<u8> {
    archive_with(main_header(0, b""), members)
}

fn direct(name: &str) -> ArchiveSnapshot {
    open_with(&fixture(name), &ArchiveLimits::default())
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn invalid_archive(error: &ArchiveError) -> bool {
    matches!(error, ArchiveError::InvalidArchive(_))
}

#[test]
fn arj_methods_1_to_4_decode_what_arj_packed() {
    for (name, codec) in [
        ("method1.arj", "arj1"),
        ("method2.arj", "arj2"),
        ("method3.arj", "arj3"),
        ("method4.arj", "arj4"),
    ] {
        let snapshot = direct(name);
        assert_eq!(snapshot.capabilities.format.id, "arj", "{name}");
        assert_eq!(snapshot.capabilities.provider, "arj-rs", "{name}");
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
        let listed: Vec<_> = snapshot
            .entries
            .iter()
            .map(|entry| (entry.name.shown(), entry.size))
            .collect();
        assert_eq!(
            listed,
            [
                ("text.txt".to_owned(), 5631),
                ("noise.bin".to_owned(), 2056),
                ("empty.dat".to_owned(), 0)
            ],
            "{name}"
        );
        let text = entry(&snapshot, "text.txt");
        assert_eq!(text.container.codec.as_deref(), Some(codec), "{name}");
        assert_eq!(text.kind, EntryKind::File);
        assert_eq!(text.posix_permissions, Some(0o644));
        assert_eq!(text.modified.as_deref(), Some("2001-02-03 04:05:06"));
        assert_eq!(text.modified_time.utc_seconds, Some(981_173_106));
        let read: Vec<_> = (0..3).map(|id| read(&snapshot, id).unwrap()).collect();
        let manifest = std::fs::read_to_string(fixture("manifest.txt")).unwrap();
        for (bytes, file) in read.iter().zip(["text.txt", "noise.bin", "empty.dat"]) {
            let digest = format!("{:x}", Sha256::digest(bytes));
            let line = format!("entry {name} {} {digest} {file}", bytes.len());
            assert!(manifest.lines().any(|row| row == line), "{line}");
        }
        let report = test(&snapshot);
        assert!(
            matches!(report.outcome, TestOutcome::Verified),
            "{name}: {report:?}"
        );
        assert_eq!(report.bytes_verified, 5631 + 2056, "{name}");
        assert_eq!(report.unverified, 0, "{name}");
    }
}

#[test]
fn arj_info_shows_what_the_headers_say() {
    let snapshot = direct("method1.arj");
    assert_eq!(
        detail(&snapshot, None, "Original name").as_deref(),
        Some("method1.arj")
    );
    assert_eq!(
        detail(&snapshot, None, "Host system").as_deref(),
        Some("Unix")
    );
    assert_eq!(
        detail(&snapshot, None, "Methods").as_deref(),
        Some("arj1, stored")
    );
    assert!(
        detail(&snapshot, None, "Checks")
            .unwrap()
            .contains("each header with its CRC-32")
    );
    assert_eq!(detail(&snapshot, Some(0), "Method").as_deref(), Some("1"));
    assert_eq!(detail(&snapshot, Some(0), "Mode").as_deref(), Some("644"));
}

#[test]
fn arj_dos_entries_keep_their_time_attributes_and_comments() {
    let file = Member {
        comment: b"the plan",
        time: 0x5d98_69c8,
        mode: 0x21,
        extended: vec![b"skipped"],
        ..Member::stored(b"DIR\\PLAN.TXT", b"plan")
    };
    let bytes = archive_with(
        main_header(0, b"All plans"),
        &[
            Member {
                time: 0x5d98_69c8,
                ..Member::folder(b"DIR")
            },
            file,
        ],
    );
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(names(&snapshot), ["DIR/", "DIR/PLAN.TXT"]);
    assert_eq!(snapshot.entries[0].kind, EntryKind::Directory);
    let plan = &snapshot.entries[1];
    assert_eq!(plan.modified.as_deref(), Some("2026-12-24 13:14:16"));
    assert_eq!(plan.modified_time.utc_seconds, None);
    assert!(plan.modified_time.dos_seconds.is_some());
    assert_eq!(plan.posix_permissions, None);
    assert_eq!(read(&snapshot, 1).unwrap(), b"plan");
    let properties = snapshot.session.metadata_properties(Some(1));
    assert_eq!(properties.decoded_comment.as_deref(), Some("the plan"));
    assert_eq!(
        detail(&snapshot, Some(1), "Attributes").as_deref(),
        Some("read-only, archive")
    );
    assert_eq!(
        detail(&snapshot, Some(1), "Extended headers").as_deref(),
        Some("1, not read")
    );
    let properties = snapshot.session.metadata_properties(None);
    assert_eq!(properties.decoded_comment.as_deref(), Some("All plans"));
    assert_eq!(
        detail(&snapshot, None, "Created").as_deref(),
        Some("2026-12-24 13:14:16")
    );
}

#[test]
fn arj_names_follow_the_chosen_encoding() {
    // "Привет" in CP866, with the separator of DOS.
    let bytes = archive(&[Member::stored(b"D\\\x8f\xe0\xa8\xa2\xa5\xe2", b"1")]);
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
    assert_eq!(entries[0].name.shown(), "D/Привет");
}

#[test]
fn arj_a_backslash_separates_unless_the_archive_says_otherwise() {
    let slashes = Member {
        flags: PATHSYM,
        host: 2,
        ..Member::stored(b"dir/a\\b", b"1")
    };
    let (_folder, snapshot) = opened(&archive(&[slashes, Member::stored(b"DIR\\A", b"2")]));
    // A backslash is shown escaped.
    assert_eq!(names(&snapshot), [r"dir/a\\b", "DIR/A"]);
}

#[test]
fn arj_is_recognized_by_a_checked_main_header() {
    let bytes = archive(&[]);
    assert_eq!(start(&bytes), Start::Checked);
    assert_eq!(start(b""), Start::No);
    assert_eq!(start(&[0x60, 0xea]), Start::No);
    assert_eq!(start(&END), Start::No);
    let checked = bytes.len() - END.len() - 2;
    for at in 0..checked {
        let mut other = bytes.clone();
        other[at] ^= 0x40;
        // A larger header than detection reads is checked when it opens.
        let found = start(&other);
        let size = at == 2 || at == 3;
        assert!(found == Start::No || size, "a changed byte at {at}");
        refused(&other);
    }
    // A local header has the same shape and is no start of an archive.
    let file = Member::stored(b"A", b"x").header();
    assert_eq!(start(&file), Start::No);

    // The comment goes on past what detection reads.
    let long = archive_with(main_header(0, &[b'x'; 900]), &[Member::stored(b"A", b"1")]);
    assert_eq!(start(&long[..512]), Start::Longer);
    let provider = super::ArjProvider;
    assert_eq!(provider.signature_rank(&long[..512]), SignatureRank::Weak);
    assert_eq!(provider.signature_rank(&bytes), SignatureRank::Usual);
    let (_folder, snapshot) = opened(&long);
    assert_eq!(snapshot.capabilities.format.id, "arj");
    let mut broken = long;
    broken[600] ^= 1;
    refused(&broken);
}

/// `data` as ARJ garbles it: `modifier` is a byte of the file's header.
fn garble(data: &[u8], password: &[u8], modifier: u8) -> Vec<u8> {
    data.iter()
        .zip(password.iter().cycle())
        .map(|(byte, key)| byte ^ key.wrapping_add(modifier))
        .collect()
}

#[test]
fn arj_garbled_files_are_read_with_their_password_only() {
    let garbled = direct("garbled.arj");
    assert_eq!(names(&garbled), ["text.txt"]);
    assert!(garbled.entries[0].encrypted);
    assert!(garbled.session.extraction_skip(0).is_none());
    assert_eq!(garbled.password_status(), PasswordStatus::Missing);
    let password = |snapshot: &ArchiveSnapshot| detail(snapshot, None, "Password");
    assert_eq!(password(&garbled).as_deref(), Some("Not given"));

    // Without a password.
    let missing = |error: ArchiveError| {
        assert!(
            matches!(error, ArchiveError::PasswordRequired { entry_id: Some(0) }),
            "{error:?}"
        );
    };
    missing(read(&garbled, 0).unwrap_err());
    let limits = StreamLimits::user_started();
    let token = CancellationToken::new();
    let mut output = Vec::new();
    missing(copy(&garbled, 0, &limits, &token, &mut output).unwrap_err());
    assert!(output.is_empty());
    let report = test(&garbled);
    assert_eq!((report.damaged, report.bytes_verified), (0, 0));

    // With a wrong one. ARJ has nothing to check it with but the CRC-32.
    let wrong = |error: ArchiveError| {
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
    };
    let given = |text: &str| ArchivePassword::new(text.into()).unwrap();
    garbled.unlock(&given("Secret"), Some(0), &token).unwrap();
    assert_eq!(garbled.password_status(), PasswordStatus::Unchecked);
    wrong(read(&garbled, 0).unwrap_err());
    wrong(copy(&garbled, 0, &limits, &token, &mut io::sink()).unwrap_err());
    wrong(
        garbled
            .unlock_for_extraction(&given("wrong"), None, &limits, &token)
            .unwrap_err(),
    );

    // With the right one.
    garbled
        .unlock_for_extraction(&given("secret"), None, &limits, &token)
        .unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(read(&garbled, 0).unwrap())),
        "05cd6342d22c3a57bcc2977728065fbba2baf0478c138e885210c408eaca22d3"
    );
    assert_eq!(garbled.password_status(), PasswordStatus::Checked);
    assert_eq!(test(&garbled).outcome, TestOutcome::Verified);
    garbled.forget_password();
    missing(read(&garbled, 0).unwrap_err());
}

#[test]
fn arj_garbles_each_method_with_a_key_from_its_header() {
    let password = "a longer Пароль";
    let packed = std::fs::read(fixture("method4.arj")).unwrap();
    let source = direct("method4.arj");
    let text = &source.entries[0];
    let packed_size = usize::try_from(text.compressed_size).unwrap();
    let plain = read(&source, 0).unwrap();
    // The data of the first file follows its header.
    let at = packed
        .windows(9)
        .position(|bytes| bytes == b"text.txt\0")
        .unwrap()
        + 9
        + 1
        + 4
        + 2;
    let members = [0_u8, 0x35, 0xff].map(|modifier| {
        (
            modifier,
            garble(&packed[at..at + packed_size], password.as_bytes(), modifier),
            garble(b"stored", password.as_bytes(), modifier),
        )
    });
    let list: Vec<Member> = members
        .iter()
        .flat_map(|(modifier, text, stored)| {
            [
                Member {
                    flags: GARBLED,
                    modifier: *modifier,
                    ..Member::packed(b"TEXT", 4, text, &plain)
                },
                Member {
                    flags: GARBLED,
                    modifier: *modifier,
                    ..Member::packed(b"STORED", 0, stored, b"stored")
                },
            ]
        })
        .chain([
            Member::stored(b"OPEN", b"open"),
            // A file without data needs no password.
            Member {
                flags: GARBLED,
                ..Member::stored(b"EMPTY", b"")
            },
        ])
        .collect();
    let (_folder, snapshot) = opened(&archive(&list));
    assert_eq!(read(&snapshot, 6).unwrap(), b"open");
    assert_eq!(read(&snapshot, 7).unwrap(), b"");
    let password = ArchivePassword::new(password.into()).unwrap();
    let limits = StreamLimits::user_started();
    let token = CancellationToken::new();
    snapshot
        .unlock_for_extraction(&password, None, &limits, &token)
        .unwrap();
    for id in 0..6 {
        let expected = if id % 2 == 0 { &plain[..] } else { b"stored" };
        assert!(read(&snapshot, id).unwrap() == expected, "{id}");
    }
    let report = test(&snapshot);
    assert_eq!(report.outcome, TestOutcome::Verified, "{report:?}");
}

#[test]
fn arj_files_encrypted_with_gost_are_named_and_others_are_read() {
    let mut main = [0_u8; 34];
    main[..7].copy_from_slice(&[34, 11, 1, 0, 0, 0, 2]);
    for version in [2, 3, 4] {
        main[28] = version;
        let (_folder, mixed) = opened(&archive_with(
            header(&main, b"TEST.ARJ", b"", &[]),
            &[
                Member {
                    flags: GARBLED,
                    ..Member::stored(b"SECRET", b"12345")
                },
                Member::stored(b"OPEN", b"open"),
            ],
        ));
        assert!(mixed.entries[0].encrypted);
        let password = ArchivePassword::new("secret".into()).unwrap();
        // No password helps, so none is asked for.
        assert_eq!(mixed.password_status(), PasswordStatus::NotNeeded);
        assert!(
            mixed
                .unlock(&password, None, &CancellationToken::new())
                .is_err()
        );
        let error = read(&mixed, 0).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::Unsupported(text) if text.contains("GOST")),
            "{error:?}"
        );
        assert_eq!(read(&mixed, 1).unwrap(), b"open");
        assert!(mixed.session.extraction_skip(0).is_some());
        assert!(mixed.session.extraction_skip(1).is_none());
    }
}

#[test]
fn arj_volumes_are_refused_by_name() {
    for name in ["volume.arj", "volume.a01"] {
        let error = open_with(&fixture(name), &ArchiveLimits::default()).unwrap_err();
        assert!(
            matches!(
                error,
                ArchiveError::UnsupportedLayout(UnsupportedLayout::ArjVolume)
            ),
            "{name}: {error:?}"
        );
    }
    // A set can also be told by a file alone.
    let continued = Member {
        flags: VOLUME,
        ..Member::stored(b"PART", b"1")
    };
    for bytes in [
        archive_with(main_header(VOLUME, b""), &[]),
        archive(&[continued]),
    ] {
        assert!(matches!(
            refused(&bytes),
            ArchiveError::UnsupportedLayout(UnsupportedLayout::ArjVolume)
        ));
    }
}

#[test]
fn arj_unknown_methods_versions_and_types_are_refused_by_name() {
    let (_folder, snapshot) = opened(&archive(&[
        Member {
            method: 9,
            ..Member::stored(b"METHOD", b"1")
        },
        Member {
            version: 51,
            ..Member::stored(b"VERSION", b"1")
        },
        Member {
            kind: 7,
            ..Member::stored(b"TYPE", b"1")
        },
        Member::stored(b"GOOD", b"good"),
    ]));
    for (id, reason) in [(0, "method 9"), (1, "version 51"), (2, "type 7")] {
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
    }
    assert_eq!(read(&snapshot, 3).unwrap(), b"good");

    let mut newer = main_header(0, b"");
    newer[4 + 2] = 51;
    let end = newer.len() - 6;
    let crc = crc32fast::hash(&newer[4..end]);
    newer[end..end + 4].copy_from_slice(&crc.to_le_bytes());
    let error = refused(&archive_with(newer, &[]));
    assert!(
        matches!(&error, ArchiveError::Unsupported(text) if text.contains("version 51")),
        "{error:?}"
    );
}

#[test]
fn arj_labels_and_chapters_are_not_files() {
    let (_folder, snapshot) = opened(&archive(&[
        Member {
            kind: 4,
            ..Member::stored(b"DISK 1", b"")
        },
        Member {
            kind: 5,
            ..Member::stored(b"<<<001>>>", b"")
        },
        Member::stored(b"A", b"1"),
    ]));
    assert_eq!(names(&snapshot), ["A"]);
    assert_eq!(
        detail(&snapshot, None, "Volume labels").as_deref(),
        Some("DISK 1")
    );
    assert!(
        snapshot
            .warnings
            .iter()
            .any(|text| text.contains("chapters")),
        "{:?}",
        snapshot.warnings
    );
}

#[test]
fn arj_dangerous_names_are_not_extracted() {
    for name in [
        b"..\\EVIL".as_slice(),
        b"A\\..\\..\\EVIL",
        b"\\EVIL",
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
    let backslash = Member {
        flags: PATHSYM,
        ..Member::stored(b"..\\EVIL", b"1")
    };
    let (_folder, snapshot) = opened(&archive(&[backslash]));
    assert_eq!(names(&snapshot), ["../EVIL"]);
    assert!(matches!(
        extract_refusal(&snapshot),
        ArchiveError::UnsafeEntryPath { .. }
    ));
}

#[test]
fn arj_a_name_that_occurs_twice_is_reported() {
    let (_folder, snapshot) = opened(&archive(&[
        Member::stored(b"A\\B", b"1"),
        Member::stored(b"A/B", b"2"),
    ]));
    assert!(snapshot.entries[1].warnings[0].contains("also occurs at entry 0"));
    assert_eq!(read(&snapshot, 1).unwrap(), b"2");
}

#[test]
fn arj_lengths_past_the_end_stop_the_list_with_a_reason() {
    let good = Member::stored(b"GOOD", b"good");
    let mut data = main_header(0, b"");
    data.extend(good.header());
    data.extend_from_slice(good.packed);
    let after_good = data.len();

    // Data that goes on past the end.
    let long = Member::stored(b"LONG", b"0123456789");
    let mut bytes = data.clone();
    bytes.extend(long.header());
    bytes.extend_from_slice(b"01234");
    // A header that does.
    let mut cut = data.clone();
    cut.extend_from_slice(&long.header()[..20]);
    // A size that no header has.
    let mut size = data.clone();
    size.extend_from_slice(&[0x60, 0xea, 0xff, 0xff]);
    size.extend_from_slice(&[0; 64]);
    // An extended header past the end.
    let mut extended = data.clone();
    let header = long.header();
    extended.extend_from_slice(&header[..header.len() - 2]);
    extended.extend_from_slice(&[0xff, 0xff, 1, 2]);
    // No end mark at all.
    let ended = data.clone();
    for (bytes, reason) in [
        (bytes, "past the end"),
        (cut, "nothing after it is listed"),
        (size, "nothing after it is listed"),
        (extended, "nothing after it is listed"),
        (ended, "without its end mark"),
    ] {
        let (_folder, snapshot) = opened(&bytes);
        assert_eq!(names(&snapshot), ["GOOD"], "{reason}");
        assert_eq!(read(&snapshot, 0).unwrap(), b"good");
        assert!(
            snapshot.warnings.iter().any(|text| text.contains(reason)),
            "{reason}: {:?}",
            snapshot.warnings
        );
        assert!(snapshot.session.damage().unwrap().contains(reason));
        let report = test(&snapshot);
        assert!(
            matches!(report.outcome, TestOutcome::Damaged),
            "{reason}: {report:?}"
        );
    }
    // Bytes after the end mark are named and no damage.
    let mut more = data;
    assert_eq!(more.len(), after_good);
    more.extend_from_slice(&END);
    more.extend_from_slice(b"more");
    let (_folder, snapshot) = opened(&more);
    assert_eq!(snapshot.session.damage(), None);
    assert!(
        snapshot.warnings[0].contains("4 bytes after the archive"),
        "{:?}",
        snapshot.warnings
    );
}

#[test]
fn arj_a_file_must_match_its_size_and_crc() {
    let wrong_crc = Member {
        crc: 1,
        ..Member::stored(b"CRC", b"data")
    };
    let short = Member {
        size: 5,
        ..Member::stored(b"SHORT", b"data")
    };
    let long = Member {
        size: 3,
        ..Member::stored(b"LONG", b"data")
    };
    let (_folder, snapshot) = opened(&archive(&[
        wrong_crc,
        short,
        long,
        Member::stored(b"GOOD", b"good"),
    ]));
    for id in 0..3 {
        let error = read(&snapshot, id).unwrap_err();
        assert!(invalid_archive(&error), "{id}: {error:?}");
    }
    assert_eq!(read(&snapshot, 3).unwrap(), b"good");
    let report = test(&snapshot);
    assert_eq!(report.damaged, 3, "{report:?}");
    assert_eq!(report.bytes_verified, 4, "{report:?}");
}

#[test]
fn arj_a_declared_size_larger_than_the_data_ends_as_damage() {
    let snapshot = direct("method1.arj");
    let packed = snapshot.entries[0].compressed_size as usize;
    let bytes = std::fs::read(fixture("method1.arj")).unwrap();
    let text = read(&snapshot, 0).unwrap();
    let start = bytes
        .windows(4)
        .enumerate()
        .filter(|(_, window)| window[..2] == [0x60, 0xea])
        .nth(1)
        .unwrap()
        .0;
    let size = usize::from(u16::from_le_bytes([bytes[start + 2], bytes[start + 3]]));
    let data_at = start + 4 + size + 4 + 2;
    let data = &bytes[data_at..data_at + packed];
    for method in 1..=4 {
        let huge = Member {
            size: u32::MAX,
            ..Member::packed(b"HUGE", method, data, &text)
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
        assert!(invalid_archive(&error), "method {method}: {error:?}");
        assert!(began.elapsed() < Duration::from_secs(20), "method {method}");
    }
}

#[test]
fn arj_limits_stop_the_list_and_the_output() {
    let path = fixture("method1.arj");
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
            max_metadata_bytes: 30,
            ..ArchiveLimits::default()
        },
    ] {
        let error = open_with(&path, &limits).unwrap_err();
        assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    }
    let snapshot = direct("method1.arj");
    for limits in [
        StreamLimits {
            max_entry_bytes: 5630,
            ..StreamLimits::user_started()
        },
        StreamLimits {
            max_total_bytes: 5630,
            ..StreamLimits::user_started()
        },
    ] {
        let mut output = Vec::new();
        let error = copy(
            &snapshot,
            0,
            &limits,
            &CancellationToken::new(),
            &mut output,
        )
        .unwrap_err();
        assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
        assert!(output.len() <= 5630);
    }
}

#[test]
fn arj_the_decoder_asks_for_its_memory() {
    let snapshot = direct("method1.arj");
    let limits = ArchiveLimits {
        decoder_memory: DecoderMemory::Background(16 * 1024),
        ..ArchiveLimits::default()
    };
    let policy = FilenamePolicy::default();
    let cancel = CancellationToken::new();
    assert!(matches!(
        snapshot.session.preview(0, &policy, &limits, &cancel),
        Err(ArchiveError::MemoryNeeded { .. })
    ));
    assert!(snapshot.session.copy_workspace(0).unwrap() >= WINDOW as u64);
}

/// Most significant bit first, as ARJ packs its codes.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    used: u32,
}

impl Bits {
    fn put(&mut self, count: u32, value: u32) -> &mut Self {
        for shift in (0..count).rev() {
            if self.used.is_multiple_of(8) {
                self.bytes.push(0);
            }
            let bit = u8::from(value >> shift & 1 == 1);
            *self.bytes.last_mut().unwrap() |= bit << (7 - self.used % 8);
            self.used += 1;
        }
        self
    }
}

/// Blocks of the letter A that cost no bits: every table has one symbol.
fn free_letters(count: usize) -> Vec<u8> {
    let mut bits = Bits::default();
    let mut left = count;
    while left > 0 {
        let block = left.min(0xffff);
        bits.put(16, block as u32);
        bits.put(5, 0).put(5, 0);
        bits.put(9, 0).put(9, u32::from(b'A'));
        bits.put(5, 0).put(5, 0);
        left -= block;
    }
    bits.bytes
}

#[test]
fn arj_cancel_stops_inside_one_file() {
    const SIZE: usize = 32 << 20;
    let plain = vec![b'A'; SIZE];
    let packed = free_letters(SIZE);
    assert!(packed.len() < 8192);
    for member in [
        Member::stored(b"STORED", &plain),
        Member::packed(b"PACKED", 1, &packed, &plain),
    ] {
        let (_folder, snapshot) = opened(&archive(&[member]));
        cancel_inside(&snapshot, 0, 1 << 20);
    }
}

#[test]
fn arj_a_packed_file_of_free_letters_respects_the_output_limit() {
    const SIZE: usize = 8 << 20;
    let packed = free_letters(SIZE);
    let (_folder, snapshot) = opened(&archive(&[Member::packed(
        b"BOMB",
        1,
        &packed,
        &vec![b'A'; SIZE],
    )]));
    let limits = ArchiveLimits {
        max_preview_bytes: 1 << 20,
        ..ArchiveLimits::default()
    };
    let error = preview_entry(&snapshot, 0, &limits, &CancellationToken::new()).unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
}

#[test]
fn arj_opens_without_a_private_copy_for_a_preview() {
    let snapshot = open_archive_for_preview(
        &fixture("method4.arj"),
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(snapshot.capabilities.provider, "arj-rs");
    let record = crate::archive::support::format_record("arj").unwrap();
    assert!(crate::archive::support::read_by_preview_hosts(record));
}

/// What a decoder gives for `packed`, called without an archive.
fn unpacked(method: u8, packed: &[u8], size: u64) -> Result<Vec<u8>, ArchiveError> {
    let folder = Folder::new();
    let path = folder.write("data", packed);
    let file = std::fs::File::open(&path).unwrap();
    let source = crate::archive::source::HostFile::from_open(path, file, None, true)?;
    let mut reader = BudgetReader::over_source(
        std::sync::Arc::new(source),
        None,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    );
    let mut output = Vec::new();
    unpack(
        method,
        &mut reader,
        packed.len() as u64,
        size,
        &mut |bytes| {
            output.extend_from_slice(bytes);
            Ok(())
        },
    )?;
    Ok(output)
}

#[test]
fn arj_method_4_copies_reach_back_and_not_before_the_start() {
    // Literals a and b, then 3 bytes from 2 back.
    let mut bits = Bits::default();
    bits.put(1, 0).put(8, u32::from(b'a'));
    bits.put(1, 0).put(8, u32::from(b'b'));
    bits.put(2, 0b10).put(1, 0).put(1, 0).put(9, 1);
    bits.put(8, 0);
    assert_eq!(unpacked(4, &bits.bytes, 5).unwrap(), b"ababa");

    // The same copy as the first thing in the file.
    let mut bits = Bits::default();
    bits.put(2, 0b10).put(1, 0).put(1, 0).put(9, 1).put(8, 0);
    assert!(invalid_archive(&unpacked(4, &bits.bytes, 3).unwrap_err()));
}

/// Each fixture with single bytes changed: all of the headers in front, and
/// a sample of the data.
#[test]
fn arj_changed_bytes_never_panic_or_hang() {
    let mut opened = 0;
    for name in [
        "method1.arj",
        "method3.arj",
        "method4.arj",
        "garbled.arj",
        "volume.arj",
        "volume.a01",
    ] {
        let original = std::fs::read(fixture(name)).unwrap();
        let positions = (0..original.len()).filter(|at| *at < 160 || at % 23 == 0);
        opened += change_bytes(&original, positions);
    }
    assert!(opened > 100, "only {opened} copies opened");
}
