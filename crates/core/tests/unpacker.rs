//! The core as ArcForge Unpacker Free compiles it (#643): it opens ZIP and
//! gzip-compressed TAR archives by their content, whatever their names, and
//! refuses every other format, an encrypted ZIP and every change, through
//! each way in. Only that variant compiles these tests:
//! `cargo xtask test --variant unpacker-free` runs them.
#![cfg(arcforge_variant = "unpacker-free")]

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use arcforge_core::archive::{
    ArchiveCapability, ArchiveError, ArchiveLimits, CancellationToken, ExtractionLimits,
    ExtractionSelection, ExtractionStatus, FilenamePolicy, OpenRequest, TraversalBudget,
    TraversalLimits, builtin_registry, diagnose_open, extract_archive, open_archive, preview_entry,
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
    use zip::write::SimpleFileOptions;

    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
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
    let mut out = Vec::new();
    for (name, data) in entries {
        let mut header = [0_u8; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[100..107].copy_from_slice(b"0000644");
        header[108..115].copy_from_slice(b"0000000");
        header[116..123].copy_from_slice(b"0000000");
        header[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
        header[136..147].copy_from_slice(b"14761731160");
        header[148..156].copy_from_slice(b"        ");
        header[156] = b'0';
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

#[test]
fn other_formats_and_an_encrypted_zip_are_refused_whatever_their_names() {
    let folder = Folder::new("refuse");
    let raw_tar = tar(&[("notes.txt", NOTES)]);
    let cases: [(&str, Vec<u8>, &str); 11] = [
        (
            "archive.rar",
            rar(),
            "RAR format, which ArcForge Unpacker Free does not open",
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
            b"BZh91AY&SY\x00\x00\x00\x00".to_vec(),
            "bzip2 format",
        ),
        (
            "archive.tar.xz",
            b"\xfd7zXZ\x00\x00\x04\xe6\xd6\xb4\x46".to_vec(),
            "xz format",
        ),
        ("encrypted.zip", encrypted_zip(), "is encrypted"),
    ];
    for (name, bytes, expected) in cases {
        let path = folder.write(name, &bytes);
        let summary = refusal(&path);
        assert!(summary.contains(expected), "{name}: {summary}");
        assert_eq!(fs::read(&path).unwrap(), bytes, "{name} is unchanged");
    }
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
