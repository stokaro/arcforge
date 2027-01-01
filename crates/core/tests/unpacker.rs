//! The core as ArcForge Unpacker compiles it (#643): it opens ZIP and
//! gzip-compressed TAR archives by their content, whatever their names, and
//! refuses every other format, an encrypted ZIP and every change, through
//! each way in. Only that variant compiles these tests:
//! `cargo xtask test --variant unpacker-free` runs them.
#![cfg(arcforge_variant = "unpacker-free")]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use arcforge_core::archive::{
    ArchiveCapability, ArchiveError, ArchiveLimits, CancellationToken, ConflictChoice,
    ExtractionLimits, ExtractionOptions, ExtractionSelection, ExtractionStatus, FilenamePolicy,
    NameChoice, OpenRequest, Placement, SkipReason, TraversalBudget, TraversalLimits,
    builtin_registry, diagnose_open, extract_archive, extract_archive_with, open_archive,
    preview_entry,
};
use arcforge_core::{BuildVariant, EditionFeature};

const README: &[u8] = b"Read me first.\n";
const NOTES: &[u8] = b"Notes for the unpacker.\n";

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A folder of its own for one test, removed when it ends.
struct Folder(PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("arcforge-unpacker-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    zip_using(entries, zip::CompressionMethod::Deflated)
}

fn zip_using(entries: &[(&str, &[u8])], method: zip::CompressionMethod) -> Vec<u8> {
    use zip::write::SimpleFileOptions;

    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(method);
    for (name, data) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

/// A ZIP whose entries say they are encrypted with the traditional PKWARE
/// method. The unpacker refuses it before it reads any data.
fn encrypted_zip() -> Vec<u8> {
    let mut bytes = zip(&[("docs/readme.txt", README)]);
    for (signature, flags) in [(b"PK\x03\x04", 6), (b"PK\x01\x02", 8)] {
        let at = bytes
            .windows(4)
            .position(|window| window == signature)
            .unwrap();
        bytes[at + flags] |= 1;
    }
    bytes
}

/// A POSIX TAR of regular files.
fn tar(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let members: Vec<_> = entries
        .iter()
        .map(|(name, data)| (*name, b'0', "", *data))
        .collect();
    tar_members(&members)
}

/// TAR members as name, type flag, link target and data.
fn tar_members(entries: &[(&str, u8, &str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, kind, link, data) in entries {
        let mut header = [0_u8; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[157..157 + link.len()].copy_from_slice(link.as_bytes());
        header[100..107].copy_from_slice(b"0000644");
        header[108..115].copy_from_slice(b"0000000");
        header[116..123].copy_from_slice(b"0000000");
        header[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
        header[136..147].copy_from_slice(b"14761731160");
        header[148..156].copy_from_slice(b"        ");
        header[156] = *kind;
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        let sum: u32 = header.iter().copied().map(u32::from).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(data);
        out.resize(out.len().div_ceil(512) * 512, 0);
    }
    out.resize(out.len() + 1024, 0);
    out
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

fn tar_gz() -> Vec<u8> {
    gzip(&tar(&[("docs/readme.txt", README), ("notes.txt", NOTES)]))
}

fn ordinary_zip() -> Vec<u8> {
    zip(&[("docs/readme.txt", README), ("notes.txt", NOTES)])
}

fn from_hex(path: &Path) -> Vec<u8> {
    let text = fs::read_to_string(path).unwrap();
    decode_hex(&text)
}

fn decode_hex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text.bytes().filter(u8::is_ascii_hexdigit).collect();
    digits
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn rar() -> Vec<u8> {
    fs::read(repository().join("tests/fixtures/rars/rar50/multifile.rar")).unwrap()
}

fn seven_zip() -> Vec<u8> {
    from_hex(&repository().join("tests/fixtures/7zip-26.06-stored.hex"))
}

fn open(path: &Path) -> Result<arcforge_core::archive::ArchiveSnapshot, ArchiveError> {
    open_archive(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
}

fn names(snapshot: &arcforge_core::archive::ArchiveSnapshot) -> Vec<String> {
    let mut names: Vec<String> = snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.clone())
        .filter(|name| !name.ends_with('/'))
        .collect();
    names.sort();
    names
}

/// What the alert about a file that did not open says first.
fn refusal(path: &Path) -> String {
    let error = match open(path) {
        Ok(snapshot) => panic!("{} opened as {:?}", path.display(), names(&snapshot)),
        Err(error) => error,
    };
    let name = path.file_name().unwrap().to_string_lossy();
    diagnose_open(path, &error).failure.summary(&name)
}

#[test]
fn the_build_is_the_unpacker() {
    assert_eq!(BuildVariant::CURRENT, BuildVariant::UnpackerFree);
    for feature in EditionFeature::ALL {
        assert!(!BuildVariant::CURRENT.has(feature), "{feature:?}");
    }
    let mut providers: Vec<&str> = builtin_registry()
        .descriptors()
        .map(|descriptor| descriptor.id.as_str())
        .collect();
    providers.sort_unstable();
    assert_eq!(providers, ["stream-rs", "tar-rs", "zip-rs"]);
    assert!(arcforge_core::archive::credentials::system_store().is_none());
}

#[test]
fn stored_and_deflated_previews_check_the_payload_against_the_agreed_crc() {
    use zip::CompressionMethod::{Deflated, Stored};

    let folder = Folder::new("checksum");
    let preview = |path: &Path| {
        let snapshot = open(path).unwrap();
        preview_entry(
            &snapshot,
            snapshot.entries[0].id,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
    };
    for method in [Stored, Deflated] {
        let mut bytes = zip_using(&[("notes.txt", NOTES)], method);
        let clean = folder.write("clean.zip", &bytes);
        assert_eq!(preview(&clean).unwrap().bytes, NOTES);

        // Both metadata copies agree. Only reading the payload to the end
        // can reveal the mismatch.
        let central = bytes.windows(4).rposition(|w| w == b"PK\x01\x02").unwrap();
        bytes[14] ^= 1;
        bytes[central + 16] ^= 1;
        let damaged = folder.write("damaged.zip", &bytes);
        assert!(matches!(
            preview(&damaged),
            Err(ArchiveError::InvalidArchive(_))
        ));
    }
}

/// The Files list shows packages that are ZIP files (#1053). Comics in RAR,
/// 7z and plain TAR are in formats that this edition does not open.
#[test]
fn packages_that_are_zip_files_are_shown() {
    use arcforge_core::archive::support::opens_extension;
    for extension in [
        "zip", "xapk", "apks", "apkm", "apk", "aab", "aar", "jar", "war", "ear", "ipa", "cbz",
    ] {
        assert!(opens_extension(extension), "{extension}");
    }
    for extension in ["cbr", "cb7", "cbt", "docx", "epub", "obb"] {
        assert!(!opens_extension(extension), "{extension}");
    }
}

#[test]
fn zip_and_tar_gz_open_list_and_extract_under_any_name() {
    let folder = Folder::new("open");
    let cases = [
        ("archive.zip", ordinary_zip()),
        ("renamed.dat", ordinary_zip()),
        ("archive.tar.gz", tar_gz()),
        ("archive.tgz", tar_gz()),
        ("renamed.bin", tar_gz()),
    ];
    for (name, bytes) in cases {
        let path = folder.write(name, &bytes);
        let snapshot = open(&path).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(names(&snapshot), ["docs/readme.txt", "notes.txt"], "{name}");
        let capabilities = snapshot.capabilities();
        for operation in [
            ArchiveCapability::AddFiles,
            ArchiveCapability::Delete,
            ArchiveCapability::Rename,
            ArchiveCapability::Create,
            ArchiveCapability::Repair,
        ] {
            assert!(!capabilities.supports(operation), "{name} {operation:?}");
        }
        let destination = folder.0.join(format!("{name}-out"));
        let report = extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &destination,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(report.status, ExtractionStatus::Completed, "{name}");
        assert_eq!(
            fs::read(destination.join("docs/readme.txt")).unwrap(),
            README
        );
        assert_eq!(fs::read(destination.join("notes.txt")).unwrap(), NOTES);

        let notes = snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == "notes.txt")
            .unwrap();
        let preview = preview_entry(
            &snapshot,
            notes.id,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap_or_else(|error| panic!("{name} preview: {error}"));
        assert_eq!(preview.bytes, NOTES, "{name} preview");

        let selected = folder.0.join(format!("{name}-selected"));
        let report = extract_archive(
            &snapshot,
            &ExtractionSelection::Entries(vec![notes.id]),
            &selected,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{name} selected extraction: {error}"));
        assert_eq!(report.status, ExtractionStatus::Completed, "{name}");
        let outputs: Vec<_> = fs::read_dir(&selected)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(outputs, ["notes.txt"], "{name} selection");
        assert_eq!(fs::read(selected.join("notes.txt")).unwrap(), NOTES);
        assert_eq!(fs::read(&path).unwrap(), bytes, "{name} is unchanged");
    }
}

fn stream_fixture(name: &str) -> Vec<u8> {
    let streams =
        fs::read_to_string(repository().join("tests/fixtures/stream-corpus.txt")).unwrap();
    let prefix = format!("{name} text ok ");
    let encoded = streams
        .lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .unwrap();
    decode_hex(encoded)
}

#[test]
fn unpacker_offers_only_a_level_that_can_read_the_recognized_content() {
    let folder = Folder::new("offers");
    let pst = fs::read(repository().join("tests/fixtures/outlook/items.pst")).unwrap();
    let zip =
        fs::read_to_string(repository().join("tests/fixtures/zip-method-corpus.hex")).unwrap();
    let protected: String = zip
        .lines()
        .skip_while(|line| *line != "7zip-aes256.zip")
        .skip(1)
        .take_while(|line| !line.is_empty() && line.bytes().all(|b| b.is_ascii_hexdigit()))
        .collect();
    assert!(!protected.is_empty());
    let mut invalid_rar = rar();
    invalid_rar[6] = 0xff;
    let mut address_book = pst.clone();
    address_book[8..10].copy_from_slice(b"AB");
    for (name, bytes, expected) in [
        ("Notes.tar.gz", tar(&[("notes.txt", NOTES)]), Some("Free")),
        ("Postcards.zip", rar(), Some("ArcForge Pro and Ultimate")),
        ("other.dat", seven_zip(), Some("ArcForge Pro and Ultimate")),
        ("Letter.dat", pst, Some("ArcForge Ultimate")),
        (
            "Compressed.dat",
            stream_fixture("xz/crc64.xz"),
            Some("TAR.XZ"),
        ),
        ("Private.zip", decode_hex(&protected), Some("Free")),
        ("Truncated.pst", b"!BDN1234".to_vec(), None),
        ("Addresses.pab", address_book, None),
        ("Truncated.xz", b"\xfd7zXZ\x00".to_vec(), None),
        ("Truncated.zip", b"Rar!\x1a\x07".to_vec(), None),
        ("Invalid.rar", invalid_rar, None),
        ("Truncated.7z", seven_zip()[..31].to_vec(), None),
        ("Unknown.zip", b"unknown".to_vec(), None),
        ("Broken.zip", b"PK\x03\x04short".to_vec(), None),
        ("Manual.kwj", b"KWAJ\x88\xf0\x27\xd1".to_vec(), None),
        ("Pending.arc", b"ArC\x01".to_vec(), None),
        ("Unsupported.sitx", b"StuffIt!".to_vec(), None),
    ] {
        let path = folder.write(name, &bytes);
        let Err(error) = open(&path) else {
            panic!("Unpacker opened {name}");
        };
        let failure = diagnose_open(&path, &error).failure;
        let message = failure.explanation();
        assert_eq!(
            failure.opens_in_arcforge(),
            expected.is_some(),
            "{name}: {message}"
        );
        if let Some(level) = expected {
            assert!(message.contains(level), "{name}: {message}");
        }
        assert!(!message.contains("purchase") && !message.contains('$'));
        assert_eq!(fs::read(path).unwrap(), bytes);
    }
}

#[test]
fn other_formats_and_an_encrypted_zip_are_refused_whatever_their_names() {
    let folder = Folder::new("refuse");
    let raw_tar = tar(&[("notes.txt", NOTES)]);
    let cases: [(&str, Vec<u8>, &str); 11] = [
        (
            "archive.rar",
            rar(),
            "RAR format, which ArcForge Unpacker does not open",
        ),
        ("renamed.zip", rar(), "does not open"),
        ("archive.7z", seven_zip(), "7-Zip format"),
        ("archive.tar", raw_tar.clone(), "tar format"),
        ("renamed.tar.gz", raw_tar, "does not open"),
        ("notes.txt.gz", gzip(NOTES), "holds no TAR archive"),
        ("renamed.tgz", gzip(NOTES), "holds no TAR archive"),
        (
            "zip-under-gzip.tgz",
            gzip(&ordinary_zip()),
            "holds no TAR archive",
        ),
        (
            "archive.tar.bz2",
            stream_fixture("bzip2/text.bz2"),
            "bzip2 format",
        ),
        ("archive.tar.xz", stream_fixture("xz/crc64.xz"), "xz format"),
        ("encrypted.zip", encrypted_zip(), "is encrypted"),
    ];
    for (name, bytes, expected) in cases {
        let path = folder.write(name, &bytes);
        let summary = refusal(&path);
        assert!(summary.contains(expected), "{name}: {summary}");
        assert_eq!(fs::read(&path).unwrap(), bytes, "{name} is unchanged");
    }
}

/// This edition has no view of programs, so one with a ZIP opens as the ZIP,
/// also when a signature is behind it (#1083).
#[test]
fn a_signed_program_opens_as_the_zip_in_it() {
    let folder = Folder::new("signed");
    let mut program = include_bytes!("../../../tests/fixtures/object-views/program.bin").to_vec();
    program.extend(ordinary_zip());
    let expected = ["docs/readme.txt", "notes.txt"];
    let unsigned = folder.write("unsigned.exe", &program);
    assert_eq!(names(&open(&unsigned).unwrap()), expected);
    program.resize(program.len().next_multiple_of(8), 0);
    let at = u32::try_from(program.len()).unwrap();
    // The fifth data directory of the PE32+ header names the certificates.
    let directory = 120 + 24 + 112 + 4 * 8;
    program[directory..directory + 4].copy_from_slice(&at.to_le_bytes());
    program[directory + 4..directory + 8].copy_from_slice(&16_u32.to_le_bytes());
    program.extend(b"\x10\0\0\0\0\x02\x02\0testdata");
    let signed = folder.write("signed.exe", &program);
    assert_eq!(names(&open(&signed).unwrap()), expected);
    // Some tools make the comment of the ZIP as long as what signing adds.
    let end = program
        .windows(4)
        .rposition(|w| w == b"PK\x05\x06")
        .unwrap();
    program[end + 20] = u8::try_from(program.len() - end - 22).unwrap();
    let covered = folder.write("covered.exe", &program);
    assert_eq!(names(&open(&covered).unwrap()), expected);
}

/// Open As offers only what the unpacker opens: a TAR inside gzip opens as
/// that TAR, never as the gzip stream alone.
#[test]
fn open_as_offers_only_the_unpackers_formats() {
    let folder = Folder::new("open-as");
    let path = folder.write("archive.tar.gz", &tar_gz());
    let cancel = CancellationToken::new();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let limits = ArchiveLimits::default();
    let detection = builtin_registry().detect(&path, &budget, &limits).unwrap();
    let offered: Vec<&str> = detection
        .interpretations
        .iter()
        .map(|interpretation| interpretation.format.as_str())
        .collect();
    assert_eq!(offered, ["tar-ustar"]);
    assert_eq!(detection.default, Some(0));
    let policy = FilenamePolicy::default();
    for (choice, opens) in [
        ("tar", true),
        ("gzip", false),
        ("zip", false),
        ("deflate-raw", false),
        ("lzma2-raw@0", false),
    ] {
        let mut request = OpenRequest::new(&policy, &limits, &budget);
        request.open_as = Some(choice);
        let opened = builtin_registry().open_request(&path, &request);
        assert_eq!(opened.is_ok(), opens, "{choice}: {:?}", opened.err());
    }
}

/// An archive inside another opens in the window only when it is a ZIP
/// or a `.tar.gz`; a RAR, a 7z, a raw TAR or a bare gzip file inside one
/// is refused, whatever its name.
#[test]
fn an_archive_inside_another_opens_only_in_the_unpackers_formats() {
    let folder = Folder::new("nested");
    let raw_tar = tar(&[("notes.txt", NOTES)]);
    let inner: [(&str, Vec<u8>, bool); 8] = [
        ("inner.zip", ordinary_zip(), true),
        ("inner.tar.gz", tar_gz(), true),
        ("inner.dat", tar_gz(), true),
        ("inner.rar", rar(), false),
        ("inner.7z", seven_zip(), false),
        ("inner.tar", raw_tar, false),
        ("inner.gz", gzip(NOTES), false),
        ("inner-encrypted.zip", encrypted_zip(), false),
    ];
    let entries: Vec<(&str, &[u8])> = inner
        .iter()
        .map(|(name, bytes, _)| (*name, bytes.as_slice()))
        .collect();
    let path = folder.write("outer.zip", &zip(&entries));
    let outer = open(&path).unwrap();
    let cancel = CancellationToken::new();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let limits = ArchiveLimits::default();
    let policy = FilenamePolicy::default();
    for (name, _, opens) in &inner {
        let entry = outer
            .entries
            .iter()
            .find(|entry| entry.name.display == *name)
            .unwrap();
        let request = OpenRequest::new(&policy, &limits, &budget);
        let opened = builtin_registry().open_nested(&outer, entry.id, &request);
        assert_eq!(opened.is_ok(), *opens, "{name}: {:?}", opened.err());
        if let Ok(child) = opened {
            assert!(names(&child).contains(&"notes.txt".to_owned()), "{name}");
        }
    }
}

/// The operations that write are in the core's API for the other
/// editions; here each refuses before it reads its inputs.
#[test]
fn every_operation_that_writes_refuses() {
    use std::collections::{BTreeMap, BTreeSet};

    use arcforge_core::archive::{
        ArchiveEdits, ConversionConsent, ConversionFormat, ConversionOptions, InputLimits,
        StagedFiles, StreamLimits, convert_archive, plan_new_archive_inputs, save_archive_copy,
    };

    let folder = Folder::new("write");
    let path = folder.write("archive.zip", &ordinary_zip());
    let before = fs::read(&path).unwrap();
    let left_out = |error: ArchiveError| {
        assert!(
            error
                .to_string()
                .contains("this edition of ArcForge has no"),
            "{error}"
        );
    };
    left_out(
        plan_new_archive_inputs(
            std::slice::from_ref(&path),
            &InputLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap_err(),
    );
    let snapshot = open(&path).unwrap();
    let saved = folder.0.join("saved.zip");
    let (removed, renamed, utf8, new_folders, files) = (
        BTreeSet::from([0]),
        BTreeMap::new(),
        BTreeMap::new(),
        BTreeSet::new(),
        StagedFiles::default(),
    );
    let edits = ArchiveEdits {
        removed: &removed,
        renamed: &renamed,
        utf8: &utf8,
        archive_comment: None,
        new_folders: &new_folders,
        files: &files,
    };
    left_out(
        save_archive_copy(
            &snapshot,
            edits,
            &saved,
            &StreamLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap_err(),
    );
    assert!(!saved.exists());
    let converted = folder.0.join("converted.tar");
    left_out(
        convert_archive(
            &snapshot,
            &converted,
            ConversionOptions {
                format: ConversionFormat::Tar,
                consent: ConversionConsent::default(),
            },
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_err(),
    );
    assert!(!converted.exists());
    assert_eq!(fs::read(&path).unwrap(), before);
}

/// The shared extraction checks hold in this edition too: no entry writes
/// outside the destination, a link that leads out is not made, and of two
/// entries for one path the second gets a number.
#[test]
fn unsafe_paths_links_and_collisions_never_touch_outside_files() {
    let folder = Folder::new("unsafe");
    let outside = folder.write("outside.txt", b"keep");
    let unsafe_archives = [
        ("zip-parent.zip", zip(&[("../outside.txt", b"evil")])),
        (
            "tar-parent.tar.gz",
            gzip(&tar(&[("../outside.txt", b"evil")])),
        ),
        (
            "tar-nested.tar.gz",
            gzip(&tar(&[("a/../../outside.txt", b"evil")])),
        ),
        (
            "tar-absolute.tgz",
            gzip(&tar(&[("/tmp/arcforge-unpacker-absolute", b"evil")])),
        ),
    ];
    for (name, bytes) in unsafe_archives {
        let snapshot =
            open(&folder.write(name, &bytes)).unwrap_or_else(|error| panic!("{name}: {error}"));
        let destination = folder.0.join(format!("{name}-out"));
        let extract = |to: &Path, names| {
            extract_archive_with(
                &snapshot,
                &ExtractionSelection::All,
                to,
                &ExtractionOptions {
                    names,
                    ..ExtractionOptions::default()
                },
                &ExtractionLimits::default(),
                &CancellationToken::new(),
                &mut |_| {},
            )
        };
        let report = extract(&destination, NameChoice::Change).unwrap();
        if name.starts_with("tar-absolute") {
            // Written below the destination, and counted.
            assert!(report.is_complete(), "{name}: {report:?}");
            assert_eq!(report.relative_paths, 1, "{name}");
            let written = destination.join("tmp/arcforge-unpacker-absolute");
            assert_eq!(fs::read(written).unwrap(), b"evil", "{name}");
        } else {
            assert!(!report.is_complete(), "{name}: {report:?}");
            assert_eq!(report.skipped.len(), 1, "{name}");
            assert_eq!(report.skipped[0].reason, SkipReason::UnsafePath, "{name}");
            assert_eq!((report.left_out(), report.files_written), (1, 0), "{name}");
            assert_eq!(fs::read_dir(&destination).unwrap().count(), 0, "{name}");
        }
        // Who wants the names of the archive gets none of it.
        let strict = folder.0.join(format!("{name}-strict"));
        let refused = extract(&strict, NameChoice::Stop);
        assert!(
            matches!(refused, Err(ArchiveError::UnsafeEntryPath { .. })),
            "{name}: {refused:?}"
        );
        assert!(!strict.exists(), "{name} made its destination");
    }
    assert_eq!(fs::read(&outside).unwrap(), b"keep");
    assert!(!Path::new("/tmp/arcforge-unpacker-absolute").exists());

    let links = gzip(&tar_members(&[
        ("escape", b'2', "../", b""),
        ("safe.txt", b'0', "", b"ok"),
    ]));
    let snapshot = open(&folder.write("links.tar.gz", &links)).unwrap();
    let destination = folder.0.join("links-out");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert!(
        report
            .skipped
            .iter()
            .any(|skipped| skipped.path == "escape"
                && skipped.reason == SkipReason::LinkTargetOutside),
        "{:?}",
        report.skipped
    );
    assert!(fs::symlink_metadata(destination.join("escape")).is_err());
    assert_eq!(fs::read(destination.join("safe.txt")).unwrap(), b"ok");

    let case = zip(&[("Read.txt", b"1"), ("read.txt", b"2")]);
    let snapshot = open(&folder.write("case.zip", &case)).unwrap();
    let destination = folder.0.join("case-out");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    // On a disk that tells upper from lower case both keep their names.
    let second = match &*report.changed_names {
        [] => "read.txt",
        [changed] => {
            assert_eq!(changed.written, "read (1).txt");
            &*changed.written
        }
        more => panic!("{more:?}"),
    };
    assert_eq!(fs::read(destination.join("Read.txt")).unwrap(), b"1");
    assert_eq!(fs::read(destination.join(second)).unwrap(), b"2");
}

/// A file that is already there stops the extraction unless the user chose
/// otherwise, Keep Both leaves it as it was, and a canceled extraction
/// leaves no output behind.
#[test]
fn existing_files_and_cancellation_keep_what_is_on_disk() {
    let folder = Folder::new("conflicts");
    let archive = folder.write("archive.zip", &ordinary_zip());
    let snapshot = open(&archive).unwrap();
    let destination = folder.0.join("existing");
    fs::create_dir_all(&destination).unwrap();
    fs::write(destination.join("notes.txt"), b"mine").unwrap();
    let into_existing = |files: ConflictChoice| ExtractionOptions {
        placement: Placement::ExistingDirectory,
        files,
        ..ExtractionOptions::default()
    };
    let extract = |options: &ExtractionOptions, cancel: &CancellationToken, to: &Path| {
        extract_archive_with(
            &snapshot,
            &ExtractionSelection::All,
            to,
            options,
            &ExtractionLimits::default(),
            cancel,
            &mut |_| {},
        )
    };

    let stopped = extract(
        &into_existing(ConflictChoice::Stop),
        &CancellationToken::new(),
        &destination,
    );
    assert!(stopped.is_err(), "{stopped:?}");
    assert_eq!(fs::read(destination.join("notes.txt")).unwrap(), b"mine");
    assert!(!destination.join("docs").exists());

    let report = extract(
        &into_existing(ConflictChoice::KeepBoth),
        &CancellationToken::new(),
        &destination,
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(fs::read(destination.join("notes.txt")).unwrap(), b"mine");
    let mut names: Vec<_> = fs::read_dir(&destination)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(
        names
            .iter()
            .any(|name| name != "notes.txt" && name.starts_with("notes")),
        "{names:?}"
    );

    let cancel = CancellationToken::new();
    cancel.cancel();
    let canceled = folder.0.join("canceled");
    let result = extract(&ExtractionOptions::default(), &cancel, &canceled);
    match result {
        Ok(report) => assert_eq!(report.status, ExtractionStatus::Cancelled),
        Err(error) => assert!(matches!(error, ArchiveError::Cancelled), "{error}"),
    }
    assert!(!canceled.join("notes.txt").exists());
    assert!(!canceled.join("docs/readme.txt").exists());
    assert_eq!(fs::read(&archive).unwrap(), ordinary_zip());
}

#[test]
fn the_unpacker_has_no_encoder_plan_even_for_shared_preset_types() {
    use arcforge_core::archive::{CreateFormat, CreateOptions};

    let zip = CreateOptions::default();
    let seven = CreateOptions {
        format: CreateFormat::SevenZip(Default::default()),
        ..CreateOptions::default()
    };
    for options in [zip, seven] {
        assert!(options.compression_plan().is_none());
    }
}
