//! Setup programs from the fixtures, and programs built here around the
//! program of a fixture, which does nothing.

use std::io::{self, Write as _};

use flate2::Compression;
use flate2::write::ZlibEncoder;

use super::super::{DEFLATE, PROVIDER, SETUP, STORED};
use super::{direct, fixture, holds_what_is_recorded};
use crate::archive::members::test_support::{
    Folder, cancel_inside, change_bytes, copy, detail, entry, extract_refusal, names, open_with,
    opened, read, refused, test,
};
use crate::archive::registry::preview_entry;
use crate::archive::{
    ArchiveCapability, ArchiveError, ArchiveLimits, CancellationToken, EntryVerdict,
    FilenameChoice, FilenameEncoding, FilenamePolicy, OpenProgressSink, StreamLimits, TestOutcome,
};

const FIXTURES: [(&str, &str); 5] = [
    ("setup/ISSetupStream.exe", "ISSetupStream"),
    ("setup/InstallShield.exe", "InstallShield"),
    ("setup/PackageForTheWeb.exe", "PackageForTheWeb"),
    ("setup/coded-list.exe", "List with coded names"),
    ("setup/list.exe", "List of files"),
];
/// The length of the program in the fixtures.
const PROGRAM: usize = 0x400;
/// Where it says that it has a certificate table.
const CERTIFICATES: usize = 0x58 + 96 + 4 * 8;

/// The program of the fixtures, which also opens as a program: it gets the
/// length of its headers.
fn program() -> Vec<u8> {
    let mut bytes = std::fs::read(fixture("setup/list.exe")).unwrap();
    bytes.truncate(PROGRAM);
    bytes[0x58 + 60..0x58 + 64].copy_from_slice(&0x200_u32.to_le_bytes());
    bytes
}

fn with_program(payload: &[u8]) -> Vec<u8> {
    let mut bytes = program();
    bytes.extend_from_slice(payload);
    bytes
}

/// A program with a signature after `payload`, which starts at a multiple
/// of 8.
fn signed(payload: &[u8], padding: u8) -> Vec<u8> {
    let mut bytes = with_program(payload);
    while !bytes.len().is_multiple_of(8) {
        bytes.push(padding);
    }
    let at = bytes.len() as u32;
    bytes[CERTIFICATES..CERTIFICATES + 4].copy_from_slice(&at.to_le_bytes());
    bytes[CERTIFICATES + 4..CERTIFICATES + 8].copy_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&[0xc5; 16]);
    bytes
}

fn zlib(data: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

/// `data` as a setup codes it with the name of its file.
fn coded(name: &str, data: &[u8], block: usize) -> Vec<u8> {
    let key: Vec<u8> = name
        .bytes()
        .zip([0x13, 0x35, 0x86, 0x07].into_iter().cycle())
        .map(|(byte, with)| byte ^ with)
        .collect();
    data.chunks(block)
        .flat_map(|block| {
            block
                .iter()
                .enumerate()
                .map(|(at, byte)| (!byte ^ key[at % key.len()]).rotate_left(4))
        })
        .collect()
}

/// A file with its flags and the data as it is stored.
struct File<'a> {
    name: &'a str,
    flags: u32,
    deflated: bool,
    length: u32,
    data: Vec<u8>,
}

impl<'a> File<'a> {
    fn new(name: &'a str, flags: u32, deflated: bool, data: Vec<u8>) -> Self {
        Self {
            name,
            flags,
            deflated,
            length: data.len() as u32,
            data,
        }
    }

    fn stored(name: &'a str, data: &[u8]) -> Self {
        Self::new(name, 0, false, data.to_vec())
    }
}

/// The layout `ISSetupStream` with a header of `kind`.
fn stream(kind: u32, files: &[File]) -> Vec<u8> {
    let mut out = b"ISSetupStream\0".to_vec();
    out.extend((files.len() as u16).to_le_bytes());
    out.extend(kind.to_le_bytes());
    out.resize(46, 0);
    for file in files {
        let name: Vec<u8> = file
            .name
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        out.extend((name.len() as u32).to_le_bytes());
        out.extend(file.flags.to_le_bytes());
        out.extend([0; 2]);
        out.extend(file.length.to_le_bytes());
        out.extend([0; 8]);
        out.extend(u16::from(file.deflated).to_le_bytes());
        out.resize(out.len() + if kind == 4 { 24 } else { 0 }, 0);
        out.extend(name);
        out.extend(&file.data);
    }
    out
}

/// The plain list, with paths as bytes.
fn list(files: &[(&[u8], &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (path, data) in files {
        out.extend(b"file\0");
        out.extend(*path);
        out.extend(format!("\x009.0.0.333\0{}\0", data.len()).bytes());
        out.extend(*data);
    }
    out
}

fn is_program(bytes: &[u8]) -> bool {
    let (_folder, snapshot) = opened(bytes);
    snapshot.capabilities().format.id == "pe"
}

fn letters(count: usize) -> Vec<u8> {
    (0..count).map(|at| b'a' + (at % 23) as u8).collect()
}

#[test]
fn installshield_setup_reads_the_five_layouts() {
    for (name, layout) in FIXTURES {
        let snapshot = direct(name);
        let capabilities = snapshot.capabilities();
        assert_eq!(capabilities.provider, PROVIDER, "{name}");
        assert_eq!(capabilities.format.id, SETUP, "{name}");
        assert!(!capabilities.format.write);
        assert!(
            capabilities
                .format
                .operations
                .contains(&ArchiveCapability::Extract)
        );
        assert_eq!(detail(&snapshot, None, "Layout").as_deref(), Some(layout));
        assert_eq!(
            detail(&snapshot, None, "Setup files start at").as_deref(),
            Some("byte 1024")
        );
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
        holds_what_is_recorded(&snapshot, name);
    }
}

#[test]
fn a_program_without_installshield_files_opens_as_a_program() {
    let empty = stream(4, &[]);
    let one = list(&[(b"a.txt", b"text")]);
    for payload in [
        &b""[..],
        b"some text after the program",
        &[0; 4096],
        &[0xff; 4096],
        b"NB10\0\0\0\0\x01\0\0\0C:\\a.pdb\0",
        // A header without files.
        &empty,
        // The signature is not where the sections end.
        &[&[0; 8][..], &stream(4, &[File::stored("a", b"b")])].concat(),
        // Lists that do not end where the file ends.
        &one[..one.len() - 1],
        &[&one[..], b"x"].concat(),
    ] {
        assert!(is_program(&with_program(payload)), "{payload:02x?}");
    }
    let (_folder, snapshot) = opened(&with_program(&one));
    assert_eq!(snapshot.capabilities().format.id, SETUP);
}

/// The names in the list with coded names are not known, and Info says why
/// the files have numbers.
#[test]
fn installshield_setup_says_why_files_have_numbers() {
    let snapshot = direct("setup/coded-list.exe");
    assert_eq!(names(&snapshot), ["member-1", "member-2", "member-3"]);
    let note = detail(&snapshot, None, "Names").unwrap();
    assert!(note.contains("so each file has a number"), "{note}");
    let note = detail(&snapshot, Some(0), "Name").unwrap();
    assert!(note.contains("Not known"), "{note}");
    let snapshot = direct("setup/PackageForTheWeb.exe");
    let note = detail(&snapshot, None, "Settings").unwrap();
    assert!(note.contains("not read"), "{note}");
}

/// The key of a coded file is its name in UTF-8. With the flag 4 it starts
/// again every 1,024 bytes.
#[test]
fn installshield_setup_decodes_files_coded_with_their_name() {
    let data = letters(5000);
    for kind in [0, 3, 4] {
        for name in ["setup.ini", "Prüfung Ω.txt", "a"] {
            let files = [
                File::new(name, 2, false, coded(name, &data, usize::MAX)),
                File::new(name, 4, false, coded(name, &data, 1024)),
                File::new(name, 6, true, coded(name, &zlib(&data), 1024)),
                File::new(name, 2, true, coded(name, &zlib(&data), usize::MAX)),
                File::new(name, 0, true, zlib(&data)),
            ];
            let (_folder, snapshot) = opened(&with_program(&stream(kind, &files)));
            assert_eq!(names(&snapshot), [name; 5]);
            for id in 0..5 {
                assert_eq!(read(&snapshot, id).unwrap(), data, "{kind} {name} {id}");
            }
            assert!(detail(&snapshot, Some(0), "Coding").is_some());
            assert!(detail(&snapshot, Some(4), "Coding").is_none());
        }
    }
}

/// Only decoding shows how long a zlib stream is, so no size is invented.
#[test]
fn installshield_setup_reports_sizes_and_checks_as_they_are() {
    let files = [
        File::new("packed", 0, true, zlib(&letters(3000))),
        File::stored("stored", b"0123456789"),
    ];
    let (_folder, snapshot) = opened(&with_program(&stream(4, &files)));
    let packed = entry(&snapshot, "packed");
    assert_eq!(packed.container.size, None);
    assert_eq!(packed.container.codec.as_deref(), Some(DEFLATE));
    let stored = entry(&snapshot, "stored");
    assert_eq!(stored.container.size, Some(10));
    assert_eq!(stored.container.codec.as_deref(), Some(STORED));
    assert_eq!(stored.modified, None);
    let checks = snapshot.session.checks().join(" ");
    assert!(checks.starts_with("1 of the 2 files"), "{checks}");
    let report = test(&snapshot);
    assert_eq!(report.outcome, TestOutcome::Unverified);
    assert_eq!((report.verified, report.unverified), (1, 1));

    let (_folder, snapshot) = opened(&with_program(&stream(4, &files[..1])));
    let report = test(&snapshot);
    assert_eq!(report.outcome, TestOutcome::Verified);
    let (_folder, snapshot) = opened(&with_program(&stream(4, &files[1..])));
    let checks = snapshot.session.checks().join(" ");
    assert!(checks.contains("no checksums"), "{checks}");
}

/// Only the checksum at the end of the stream shows this change.
#[test]
fn installshield_setup_compares_the_adler_32() {
    let mut packed = zlib(&letters(3000));
    *packed.last_mut().unwrap() ^= 1;
    let files = [
        File::new("wrong", 0, true, packed.clone()),
        File::new("cut", 0, true, packed[..packed.len() - 4].to_vec()),
        File::new("good", 0, true, zlib(b"good")),
    ];
    let (_folder, snapshot) = opened(&with_program(&stream(4, &files)));
    for id in [0, 1] {
        let error = read(&snapshot, id).unwrap_err();
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{error:?}"
        );
    }
    assert_eq!(read(&snapshot, 2).unwrap(), b"good");
    let report = test(&snapshot);
    assert_eq!((report.damaged, report.verified), (2, 1));
    assert!(matches!(
        report.entries[0].verdict,
        EntryVerdict::Damaged { .. }
    ));
}

#[test]
fn installshield_setup_warns_of_flags_that_are_not_known() {
    let files = [File::new("a.txt", 0x10, false, b"text".to_vec())];
    let (_folder, snapshot) = opened(&with_program(&stream(4, &files)));
    let warnings = &entry(&snapshot, "a.txt").warnings;
    assert!(warnings[0].contains("0x10"), "{warnings:?}");
    assert_eq!(read(&snapshot, 0).unwrap(), b"text");
}

#[test]
fn installshield_setup_reads_signed_programs() {
    // Seven bytes of data leave a gap before the signature.
    let files = [File::stored("a.txt", b"1234567")];
    for payload in [stream(4, &files), list(&[(b"a.txt", b"1234567")])] {
        let (_folder, snapshot) = opened(&signed(&payload, 0));
        assert_eq!(snapshot.capabilities().format.id, SETUP);
        assert_eq!(names(&snapshot), ["a.txt"]);
        assert_eq!(read(&snapshot, 0).unwrap(), b"1234567");
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    }
    // Other bytes there belong to nothing.
    let (_folder, snapshot) = opened(&signed(&stream(4, &files), 7));
    assert!(
        snapshot.warnings[0].contains("bytes after the last file"),
        "{:?}",
        snapshot.warnings
    );
    assert!(is_program(&signed(&list(&[(b"a.txt", b"1234567")]), 7)));
}

#[test]
fn installshield_setup_names_can_be_read_in_a_chosen_encoding() {
    // "Диск1" in the code page 1251.
    let (_folder, snapshot) = opened(&with_program(&list(&[(
        b"\xc4\xe8\xf1\xea1\\a.txt",
        b"text",
    )])));
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::Windows1251),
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
    assert_eq!(entries[0].name.shown(), "Диск1/a.txt");
}

#[test]
fn installshield_setup_dangerous_names_are_not_extracted() {
    for name in ["..\\..\\a.txt", "\\a.txt", "C:\\a.txt", "x\\..\\..\\a.txt"] {
        for payload in [
            stream(4, &[File::stored(name, b"text")]),
            list(&[(name.as_bytes(), b"text")]),
        ] {
            let (_folder, snapshot) = opened(&with_program(&payload));
            assert_eq!(snapshot.capabilities().format.id, SETUP);
            let error = extract_refusal(&snapshot);
            assert!(
                matches!(error, ArchiveError::UnsafeEntryPath { .. }),
                "{name}: {error:?}"
            );
        }
    }
}

/// A record that does not fit ends the list. What is before it is read.
#[test]
fn installshield_setup_lengths_past_the_end() {
    let mut files = [File::stored("first", b"1"), File::stored("second", b"2")];
    for length in [2, 0x7fff_ffff, u32::MAX] {
        files[1].length = length;
        let (_folder, snapshot) = opened(&with_program(&stream(4, &files)));
        assert_eq!(names(&snapshot), ["first"]);
        assert_eq!(read(&snapshot, 0).unwrap(), b"1");
        assert!(
            snapshot.warnings[0].contains("the record of file 2 of 2"),
            "{:?}",
            snapshot.warnings
        );
        assert_eq!(test(&snapshot).outcome, TestOutcome::Damaged);
    }
    files[0].length = u32::MAX;
    let error = refused(&with_program(&stream(4, &files)));
    assert!(
        matches!(error, ArchiveError::InvalidArchive(_)),
        "{error:?}"
    );

    // Lengths of a name that no record can have.
    for length in [0_u32, 1, 3, 2000, u32::MAX] {
        let mut payload = stream(4, &[File::stored("ab", b"1")]);
        payload[46..50].copy_from_slice(&length.to_le_bytes());
        let error = refused(&with_program(&payload));
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{length}: {error:?}"
        );
    }
}

#[test]
fn installshield_setup_of_a_newer_type_is_named() {
    let payload = stream(5, &[File::stored("a", b"1")]);
    let error = refused(&with_program(&payload));
    assert!(
        matches!(&error, ArchiveError::Unsupported(text) if text.contains("type 5")),
        "{error:?}"
    );
}

#[test]
fn installshield_setup_limits_stop_the_list() {
    let files: Vec<File> = (0..20).map(|_| File::stored("a", b"1")).collect();
    let folder = Folder::new();
    let path = folder.write("setup.exe", &with_program(&stream(4, &files)));
    for limits in [
        ArchiveLimits {
            max_entries: 19,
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
    // Files without data cost a program nothing, and this layout has no
    // count. More than a counted layout can have is not taken for one.
    let one: Vec<u8> = [&1_u32.to_le_bytes()[..], b"x", &[1; 4], &[0; 4]].concat();
    assert!(!is_program(&with_program(&one.repeat(1000))));
    assert!(is_program(&with_program(&one.repeat(65_536))));
}

/// Nothing says how much a zlib stream decodes to, so the limits count what
/// arrives.
#[test]
fn installshield_setup_a_small_file_that_unpacks_to_much_respects_the_limits() {
    let size = 8 << 20;
    let packed = zlib(&vec![0; size]);
    assert!(packed.len() < 16 * 1024);
    let files = [File::new("zeros", 0, true, packed)];
    let (_folder, snapshot) = opened(&with_program(&stream(4, &files)));
    let limits = ArchiveLimits {
        max_preview_bytes: 1 << 20,
        ..ArchiveLimits::default()
    };
    let error = preview_entry(&snapshot, 0, &limits, &CancellationToken::new()).unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    for limits in [
        StreamLimits {
            max_entry_bytes: 1 << 20,
            ..StreamLimits::user_started()
        },
        StreamLimits {
            max_total_bytes: 1 << 20,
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
        assert!(output.len() <= 1 << 20, "{}", output.len());
    }
    copy(
        &snapshot,
        0,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut io::sink(),
    )
    .unwrap();
}

#[test]
fn installshield_setup_cancel_stops_inside_one_file() {
    let data = letters(4 << 20);
    let files = [
        File::new("coded", 2, false, coded("coded", &data, usize::MAX)),
        File::new("packed", 0, true, zlib(&data)),
    ];
    let (_folder, snapshot) = opened(&with_program(&stream(4, &files)));
    for id in [0, 1] {
        cancel_inside(&snapshot, id, 200_000);
    }
}

#[test]
fn installshield_setup_changed_bytes_never_panic_or_hang() {
    for (name, _) in FIXTURES {
        let original = std::fs::read(fixture(name)).unwrap();
        // The headers of the program, and the records without most data.
        let positions = (0..original.len())
            .filter(|&at| at < 0x180 || (at >= PROGRAM && (at < PROGRAM + 400 || at % 41 == 0)));
        let opened = change_bytes(&original, positions);
        assert!(opened > 100, "{name}: only {opened} copies opened");
    }
}

/// A cut file with a signature lists what is whole. The layouts without one
/// are not recognized then, and the program opens as a program.
#[test]
fn installshield_setup_a_cut_file_never_shows_a_file_that_is_not_whole() {
    for (name, _) in FIXTURES {
        let original = std::fs::read(fixture(name)).unwrap();
        let whole = direct(name).entries.len();
        let folder = Folder::new();
        for length in (PROGRAM..original.len()).filter(|at| at % 13 == 0 || *at < PROGRAM + 100) {
            let path = folder.write("cut.exe", &original[..length]);
            let Ok(snapshot) = open_with(&path, &ArchiveLimits::default()) else {
                continue;
            };
            if snapshot.capabilities().format.id != SETUP {
                continue;
            }
            // A list with coded names can end after any of its files.
            let marked = !snapshot.warnings.is_empty() || name.ends_with("coded-list.exe");
            assert!(marked, "{name} {length}");
            assert!(snapshot.entries.len() < whole, "{name} {length}");
            for entry in &snapshot.entries {
                read(&snapshot, entry.id).unwrap();
            }
        }
    }
}
