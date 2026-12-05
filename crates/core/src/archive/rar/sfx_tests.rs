//! Self-extracting RAR archives (#423): a program followed by a RAR archive
//! opens like the archive alone, and a program that only holds the bytes of
//! a RAR signature is still reported as a program.
//!
//! The programs are synthetic stubs that start the way Windows, Linux and
//! macOS programs do. No RAR self-extractor module is used; rars finds the
//! archive by its signature and does not look at the program.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryKind, FilenamePolicy,
    IntegrityMode, OpenFailure, StreamLimits, archive_properties, diagnose_open, open_archive,
    preview_entry, test_archive,
};
use super::tests::{Scratch, extract_all, fixture, names, open};

/// The kind of program a stub imitates.
#[derive(Clone, Copy, Debug)]
pub(super) enum Stub {
    Windows,
    Linux,
    MacOs,
}

impl Stub {
    pub(super) const ALL: [Self; 3] = [Self::Windows, Self::Linux, Self::MacOs];

    /// What the open-failure diagnosis calls this kind of program.
    fn content(self) -> &'static str {
        match self {
            Self::Windows => "a Windows program",
            Self::Linux => "a Linux program",
            Self::MacOs => "a macOS program",
        }
    }
}

/// A program of `length` bytes: the first bytes of a PE, ELF or Mach-O
/// file, then deterministic noise that holds no RAR signature.
pub(super) fn program(kind: Stub, length: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(length);
    match kind {
        Stub::Windows => {
            let mut header = vec![0; 0x84];
            header[..2].copy_from_slice(b"MZ");
            header[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
            header[0x80..0x84].copy_from_slice(b"PE\0\0");
            bytes.extend_from_slice(&header);
        }
        Stub::Linux => {
            bytes.extend_from_slice(b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0\x02\0\x3e\0")
        }
        Stub::MacOs => {
            bytes.extend_from_slice(b"\xcf\xfa\xed\xfe\x0c\0\0\x01\0\0\0\0\x02\0\0\0");
        }
    }
    // xorshift64: the same bytes on every run.
    let mut state = 0x9e37_79b9_7f4a_7c15_u64 ^ length as u64;
    while bytes.len() < length {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        bytes.extend_from_slice(&state.to_le_bytes());
    }
    bytes.truncate(length);
    assert!(
        !bytes
            .windows(4)
            .any(|window| window == b"Rar!" || window == b"RE~^"),
        "the noise must not hold a RAR signature"
    );
    bytes
}

/// `archive` behind a `kind` program of `length` bytes, at `name`.
pub(super) fn self_extracting(
    directory: &Path,
    name: &str,
    kind: Stub,
    length: usize,
    archive: &[u8],
) -> (PathBuf, Vec<u8>) {
    let stub = program(kind, length);
    let mut bytes = stub.clone();
    bytes.extend_from_slice(archive);
    let path = directory.join(name);
    fs::write(&path, bytes).unwrap();
    (path, stub)
}

pub(super) fn details(snapshot: &ArchiveSnapshot) -> Vec<(String, String)> {
    archive_properties(
        snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap()
    .format_details
    .into_iter()
    .map(|detail| (detail.label.to_owned(), detail.value))
    .collect()
}

pub(super) fn detail(snapshot: &ArchiveSnapshot, label: &str) -> Option<String> {
    details(snapshot)
        .into_iter()
        .find(|(found, _)| found == label)
        .map(|(_, value)| value)
}

fn assert_verified(snapshot: &ArchiveSnapshot, case: &str) {
    let report = test_archive(
        snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap_or_else(|error| panic!("{case}: {error}"));
    assert!(
        report.entries.iter().all(|entry| entry.verdict.verified()),
        "{case}: {:?}",
        report.entries
    );
}

fn first_file(snapshot: &ArchiveSnapshot) -> u64 {
    snapshot
        .entries
        .iter()
        .find(|entry| entry.kind == EntryKind::File)
        .unwrap()
        .id
}

fn preview(snapshot: &ArchiveSnapshot) -> Vec<u8> {
    let id = first_file(snapshot);
    preview_entry(
        snapshot,
        id,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
    .bytes
}

/// Why `path` does not open, as the alert and the CLI say it.
fn failure(path: &Path) -> (ArchiveError, OpenFailure) {
    let error = open(path).expect_err("the file must not open");
    let failure = diagnose_open(path, &error).failure;
    (error, failure)
}

#[test]
fn a_self_extracting_rar_lists_previews_tests_and_extracts_like_the_archive_alone() {
    for (archive, kind, length) in [
        ("rar50/multifile.rar", Stub::Windows, 70_013),
        (
            "rar15_40/rar300/compressed_text_rar300.rar",
            Stub::Linux,
            4_096,
        ),
        ("rar50/solid.rar", Stub::MacOs, 221_592),
        ("rar15_40/rar300/solid_rar300.rar", Stub::Windows, 513),
    ] {
        let case = format!("{archive} after {kind:?} program of {length} bytes");
        let scratch = Scratch::new();
        let plain = open(&fixture(archive)).unwrap();
        let (path, _) = self_extracting(
            &scratch.0,
            "setup.exe",
            kind,
            length,
            &fs::read(fixture(archive)).unwrap(),
        );
        let sfx = open(&path).unwrap_or_else(|error| panic!("{case}: {error}"));
        assert_eq!(sfx.capabilities().provider, "rars", "{case}");
        assert_eq!(sfx.capabilities().format.id, "rar", "{case}");
        assert_eq!(names(&sfx), names(&plain), "{case}");
        for (found, expected) in sfx.entries.iter().zip(&plain.entries) {
            assert_eq!(found.size, expected.size, "{case}");
            assert_eq!(found.compressed_size, expected.compressed_size, "{case}");
            assert_eq!(
                found.container.checksums, expected.container.checksums,
                "{case}"
            );
        }
        assert_eq!(preview(&sfx), preview(&plain), "{case}");
        assert_verified(&sfx, &case);
        assert_eq!(extract_all(&sfx), extract_all(&plain), "{case}");

        // Info says where the archive starts; the archive alone has no such
        // rows.
        assert_eq!(detail(&sfx, "Self-extracting").as_deref(), Some("Yes"));
        let grouped = length
            .to_string()
            .as_bytes()
            .rchunks(3)
            .rev()
            .map(|digits| std::str::from_utf8(digits).unwrap())
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(
            detail(&sfx, "Archive starts at"),
            Some(format!("byte {grouped}")),
            "{case}"
        );
        assert_eq!(detail(&plain, "Self-extracting"), None, "{case}");
        assert_eq!(detail(&plain, "Archive starts at"), None, "{case}");
        let mut without = details(&sfx);
        without.retain(|(label, _)| label != "Self-extracting" && label != "Archive starts at");
        assert_eq!(without, details(&plain), "{case}");
    }
}

#[test]
fn a_program_that_holds_only_rar_signature_bytes_is_still_a_program() {
    for kind in Stub::ALL {
        let scratch = Scratch::new();
        let stub = program(kind, 9_000);
        let mut decoys = Vec::new();
        // The stub alone, then signatures followed by what a program holds
        // after such a constant, then a signature at the very end.
        decoys.push(stub.clone());
        for signature in [&b"Rar!\x1a\x07\x01\x00"[..], b"Rar!\x1a\x07\x00", b"Rar!"] {
            let mut bytes = stub.clone();
            bytes.extend_from_slice(signature);
            bytes.extend_from_slice(&program(kind, 3_000)[64..]);
            decoys.push(bytes);
            let mut bytes = stub.clone();
            bytes.extend_from_slice(signature);
            decoys.push(bytes);
        }
        for (index, bytes) in decoys.into_iter().enumerate() {
            let case = format!("{kind:?} decoy {index}");
            let path = scratch.0.join(format!("tool-{index}.exe"));
            fs::write(&path, bytes).unwrap();
            let (error, failure) = failure(&path);
            assert!(
                matches!(error, ArchiveError::Unsupported(_)),
                "{case}: {error:?}"
            );
            assert_eq!(
                failure,
                OpenFailure::NotArchive {
                    content: Some(kind.content())
                },
                "{case}: {error}"
            );
            // A program is never handed to another application.
            assert_eq!(failure.type_example(), None, "{case}");
        }
    }
}

#[test]
fn an_archive_after_a_signature_the_program_itself_holds_still_opens() {
    let scratch = Scratch::new();
    let archive = fs::read(fixture("rar50/multifile.rar")).unwrap();
    let mut bytes = program(Stub::Windows, 20_000);
    // A constant in the program's data, as in any tool that reads RAR.
    bytes.splice(10_000..10_008, b"Rar!\x1a\x07\x01\x00".iter().copied());
    bytes.splice(12_000..12_007, b"Rar!\x1a\x07\x00".iter().copied());
    let start = bytes.len();
    bytes.extend_from_slice(&archive);
    let path = scratch.0.join("installer.exe");
    fs::write(&path, bytes).unwrap();
    let snapshot = open(&path).unwrap();
    assert_eq!(names(&snapshot), ["hello.txt", "tiny.txt", "random_4k.bin"]);
    assert_eq!(
        detail(&snapshot, "Archive starts at"),
        Some(format!("byte {},{:03}", start / 1000, start % 1000))
    );
    assert_verified(&snapshot, "installer.exe");
}

#[test]
fn a_rar_1_3_archive_after_a_program_opens_only_with_the_rar_1_4_marker() {
    let scratch = Scratch::new();
    let archive = fs::read(fixture("rar13/README.RAR")).unwrap();
    let plain = open(&fixture("rar13/README.RAR")).unwrap();
    // RAR 1.3 headers carry no checksum, so its four-byte signature alone
    // could be anything in a program. RAR 1.4 marks its self-extractor with
    // "RSFX" at offset 28 (see tests/fixtures/LICENSES.md in rars).
    let mut marked = program(Stub::Windows, 6_491);
    marked[28..32].copy_from_slice(b"RSFX");
    marked.extend_from_slice(&archive);
    let path = scratch.0.join("SFXSRC.EXE");
    fs::write(&path, marked).unwrap();
    let snapshot = open(&path).unwrap();
    assert_eq!(names(&snapshot), names(&plain));
    assert_eq!(extract_all(&snapshot), extract_all(&plain));
    assert_eq!(detail(&snapshot, "Version").as_deref(), Some("RAR 1.3"));
    assert_eq!(
        detail(&snapshot, "Archive starts at").as_deref(),
        Some("byte 6,491")
    );

    let (path, _) = self_extracting(&scratch.0, "TOOL.EXE", Stub::Windows, 6_491, &archive);
    let (error, failure) = failure(&path);
    assert_eq!(
        failure,
        OpenFailure::NotArchive {
            content: Some("a Windows program")
        },
        "{error}"
    );
}

#[test]
fn the_search_after_a_program_stays_within_8_mib_and_the_read_limit() {
    let scratch = Scratch::new();
    let archive = fs::read(fixture("rar50/multifile.rar")).unwrap();

    // rars looks for the archive in the first 8 MiB, as RAR's own tools
    // bound the self-extractor module; an archive after that is not found.
    let (path, _) = self_extracting(
        &scratch.0,
        "large.exe",
        Stub::Linux,
        rars::SFX_SCAN_LIMIT + 1,
        &archive,
    );
    let (error, failure) = failure(&path);
    assert_eq!(
        failure,
        OpenFailure::NotArchive {
            content: Some("a Linux program")
        },
        "{error}"
    );
    // At the end of the range it is found.
    let (path, _) = self_extracting(
        &scratch.0,
        "edge.exe",
        Stub::Linux,
        rars::SFX_SCAN_LIMIT,
        &archive,
    );
    assert_eq!(names(&open(&path).unwrap()).len(), 3);

    // The search counts against the read limit of opening.
    let limited = |path: &Path, max_read_bytes: u64| {
        open_archive(
            path,
            &FilenamePolicy::default(),
            &ArchiveLimits {
                max_read_bytes,
                ..ArchiveLimits::default()
            },
            &CancellationToken::new(),
        )
    };
    let error = limited(&path, 1 << 20).unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    let (small, _) = self_extracting(&scratch.0, "small.exe", Stub::MacOs, 30_000, &archive);
    assert_eq!(names(&limited(&small, 1 << 20).unwrap()).len(), 3);
}

#[test]
fn a_self_extracting_rar_with_encrypted_headers_asks_for_its_password() {
    let scratch = Scratch::new();
    let archive = fs::read(fixture("rar50/header_encrypted.rar")).unwrap();
    let (path, _) = self_extracting(&scratch.0, "secret.exe", Stub::Windows, 4_000, &archive);
    let (error, failure) = failure(&path);
    assert!(
        matches!(error, ArchiveError::PasswordRequired { entry_id: None }),
        "{error:?}"
    );
    assert_eq!(failure, OpenFailure::PasswordRequired { format: None });

    let with = |text: &str| {
        crate::archive::open_archive_with_password(
            &path,
            &crate::archive::FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
            Some(&crate::archive::ArchivePassword::new(text.into()).unwrap()),
        )
    };
    assert!(
        matches!(
            with("wrong").unwrap_err(),
            ArchiveError::WrongPassword {
                entry_id: None,
                evidence: crate::archive::PasswordEvidence::CheckValue
            }
        ),
        "a wrong password is named as one, not as damage"
    );
    let snapshot = with("password").unwrap();
    assert!(!names(&snapshot).is_empty());
}

#[test]
fn a_self_extracting_first_volume_opens_its_set_from_any_volume() {
    // WinRAR names the first part of a self-extracting set name.part1.exe,
    // and the parts after it name.part2.rar and on (#84).
    let archive = fs::read(fixture("rar50/htb_multivol.part1.rar")).unwrap();
    let expected = extract_all(&open(&fixture("rar50/htb_multivol.part1.rar")).unwrap());
    for kind in Stub::ALL {
        let scratch = Scratch::new();
        let (path, _) = self_extracting(&scratch.0, "set.part1.exe", kind, 70_013, &archive);
        let error = open(&path).expect_err("the later volumes are not there yet");
        assert!(
            matches!(&error, ArchiveError::MissingSidecar { kind, reference, .. }
                if kind == "volume 2" && reference == "set.part2.rar"),
            "{kind:?}: {error:?}"
        );
        assert!(
            matches!(
                diagnose_open(&path, &error).failure,
                OpenFailure::MissingSidecar { .. }
            ),
            "{kind:?}"
        );
        for part in [2, 3] {
            fs::copy(
                fixture(&format!("rar50/htb_multivol.part{part}.rar")),
                scratch.0.join(format!("set.part{part}.rar")),
            )
            .unwrap();
        }
        let from_program = open(&path).unwrap_or_else(|error| panic!("{kind:?}: {error:?}"));
        assert_eq!(extract_all(&from_program), expected, "{kind:?}");
        // The last volume finds the program first.
        let from_last = open(&scratch.0.join("set.part3.rar")).unwrap();
        assert_eq!(extract_all(&from_last), expected, "{kind:?}");
        let properties = archive_properties(
            &from_last,
            &BTreeSet::new(),
            &BTreeSet::new(),
            &CancellationToken::new(),
        )
        .unwrap();
        assert!(
            properties
                .format_details
                .iter()
                .any(|detail| detail.label == "Self-extracting"),
            "{kind:?}"
        );
    }
}

#[test]
fn a_rar_4_main_header_alone_after_a_program_is_not_an_archive() {
    // A signature and a main header with a correct 16-bit checksum, as a
    // program may hold by chance or as a template, then more program.
    let mut header = vec![0, 0, 0x73, 0, 0, 13, 0, 0, 0, 0, 0, 0, 0];
    let crc = crc32fast::hash(&header[2..]) as u16;
    header[..2].copy_from_slice(&crc.to_le_bytes());
    for kind in Stub::ALL {
        let scratch = Scratch::new();
        let mut bytes = program(kind, 9_000);
        bytes.extend_from_slice(b"Rar!\x1a\x07\x00");
        bytes.extend_from_slice(&header);
        bytes.extend_from_slice(&program(kind, 3_000)[64..]);
        let path = scratch.0.join("tool.exe");
        fs::write(&path, bytes).unwrap();
        let (error, failure) = failure(&path);
        assert!(
            matches!(error, ArchiveError::Unsupported(_)),
            "{kind:?}: {error:?}"
        );
        assert_eq!(
            failure,
            OpenFailure::NotArchive {
                content: Some(kind.content())
            },
            "{kind:?}: {error}"
        );
    }
}
