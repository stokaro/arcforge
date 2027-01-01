//! RAR provider tests against archives that official RAR and other tools
//! wrote, from rars's fixture set (copied to `tests/fixtures/rars`, see its
//! `README.md`). The expected SHA-256 digests come from the official
//! UnRAR 6.24 (`unrar p`), not from rars.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};

use super::super::clock::local_zone;
use super::super::members::test_support::{leaves_out, leaves_out_what_a_test_finds};
use super::super::memory::test_memory;
use super::super::{
    ArchiveCapability, ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken,
    ChecksumAlgorithm, DecoderMemory, EntryAccess, EntryKind, EntryLink, EntryVerdict,
    ExtractionLimits, ExtractionSelection, ExtractionStatus, FilenamePolicy, IntegrityMode,
    MemoryLimit, NameState, OpenFailure, StreamLimits, archive_properties, begin_stream,
    diagnose_open, entry_properties, extract_archive, open_archive, preview_entry, test_archive,
};
use super::super::{CreateFormat, CreateOptions, CreatePhase, create_archive};
use super::{RAR_SMALLEST_LEVEL, RarVersion, RarWriteOptions, SOLID_RAR4_WARNING};

static NEXT: AtomicU64 = AtomicU64::new(0);

pub(super) fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/rars")
        .join(name)
}

pub(super) fn open(path: &Path) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
}

pub(super) fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) struct Scratch(pub(super) PathBuf);

impl Scratch {
    /// Take the next name that is free. Windows gives the number of an ended
    /// process to a new one, and a test run before can have left folders.
    pub(super) fn new() -> Self {
        loop {
            let path = std::env::temp_dir().join(format!(
                "arcforge-rar-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("create a private test directory: {error}"),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Write the files of a hex fixture, each a line with its name and then
/// lines of hex, into the scratch folder, and return them in order.
pub(super) fn hex_files(scratch: &Scratch, text: &str) -> Vec<PathBuf> {
    let mut volumes: Vec<(PathBuf, String)> = Vec::new();
    for line in text.lines() {
        if line.contains('.') {
            volumes.push((scratch.0.join(line), String::new()));
        } else if let Some((_, hex)) = volumes.last_mut() {
            hex.push_str(line.trim());
        }
    }
    volumes
        .into_iter()
        .map(|(path, hex)| {
            let bytes: Vec<u8> = (0..hex.len())
                .step_by(2)
                .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
                .collect();
            fs::write(&path, bytes).unwrap();
            path
        })
        .collect()
}

pub(super) fn names(snapshot: &ArchiveSnapshot) -> Vec<&str> {
    snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect()
}

#[test]
fn canceling_while_rar_headers_are_read_stops_the_open() {
    use super::super::{OpenPhase, OpenProgressSink, open_archive_with_progress};
    let cancel = CancellationToken::new();
    let phases = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = {
        let cancel = cancel.clone();
        let phases = std::sync::Arc::clone(&phases);
        OpenProgressSink::new(move |sample| {
            phases.lock().unwrap().push(sample.phase);
            cancel.cancel();
        })
    };
    let opened = open_archive_with_progress(
        &fixture("rar50/multifile.rar"),
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &cancel,
        None,
        &sink,
    );
    assert!(matches!(opened, Err(ArchiveError::Cancelled)), "{opened:?}");
    // The first report comes while the headers are read, and nothing is
    // listed after Cancel.
    assert_eq!(phases.lock().unwrap()[0], OpenPhase::Reading);
    assert!(!phases.lock().unwrap().contains(&OpenPhase::Listing));
}

#[test]
fn a_user_started_rar_open_reports_reading_and_listing() {
    use super::super::{OpenPhase, OpenProgress, OpenProgressSink, open_archive_with_progress};
    let path = fixture("rar50/multifile.rar");
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = {
        let seen = std::sync::Arc::clone(&seen);
        OpenProgressSink::new(move |sample| seen.lock().unwrap().push(sample))
    };
    let snapshot = open_archive_with_progress(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
        None,
        &sink,
    )
    .unwrap();
    assert_eq!(snapshot.entries.len(), 3);
    let seen = seen.lock().unwrap();
    let length = fs::metadata(&path).unwrap().len();
    assert!(seen.iter().any(|sample| sample.phase == OpenPhase::Reading
        && sample.total_bytes == Some(length)
        && sample.bytes <= length));
    assert_eq!(
        seen.last(),
        Some(&OpenProgress::entries(OpenPhase::Listing, 3, Some(3)))
    );
}

#[test]
fn a_rar5_archive_lists_with_sizes_checksums_and_the_rars_provider() {
    let snapshot = open(&fixture("rar50/multifile.rar")).unwrap();
    assert_eq!(snapshot.capabilities().provider, "rars");
    assert_eq!(snapshot.capabilities().format.id, "rar");
    assert_eq!(names(&snapshot), ["hello.txt", "tiny.txt", "random_4k.bin"]);
    let sizes: Vec<_> = snapshot.entries.iter().map(|entry| entry.size).collect();
    assert_eq!(sizes, [30, 9, 4096]);
    for entry in &snapshot.entries {
        assert_eq!(entry.kind, EntryKind::File);
        assert_eq!(entry.name.state, NameState::Resolved);
        // Made with `rar a -htb`: BLAKE2sp instead of CRC32, as `unrar vt`
        // shows.
        assert_eq!(entry.recorded_crc32(), None);
        let blake2: Vec<_> = entry
            .container
            .checksums
            .iter()
            .filter(|checksum| checksum.algorithm == ChecksumAlgorithm::Blake2sp)
            .collect();
        assert_eq!(blake2.len(), 1, "{}", entry.name.display);
        assert!(entry.modified_time.utc_seconds.is_some());
    }
    assert_eq!(
        snapshot.entries[0].container.checksums[0].value,
        "2c897ab5816d5d1334595840d6ce5729076c0be247b2202dbab1b8957b919c52"
    );
    assert!(snapshot.capabilities().supports(ArchiveCapability::Extract));
    // The provider writes RAR archives too.
    assert!(snapshot.capabilities().supports(ArchiveCapability::Create));
}

/// Extract everything into a new folder and return each file's digest.
pub(super) fn extract_all(snapshot: &ArchiveSnapshot) -> Vec<(String, String)> {
    let scratch = Scratch::new();
    let destination = scratch.0.join("out");
    let report = extract_archive(
        snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .expect("extract the whole archive");
    assert_eq!(report.status, ExtractionStatus::Completed);
    snapshot
        .entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::File)
        .map(|entry| {
            let bytes = fs::read(destination.join(&entry.name.display)).unwrap();
            (entry.name.display.clone(), sha256(&bytes))
        })
        .collect()
}

#[test]
fn every_generation_extracts_the_bytes_official_unrar_gives() {
    for (archive, expected) in [
        (
            "rar50/multifile.rar",
            &[
                (
                    "hello.txt",
                    "a291257d14e55204e3d38ee1bf4a3256a32a2630a76e3bf28953ed6fae2c7e8b",
                ),
                (
                    "tiny.txt",
                    "62de6306211cb0e6bd25c6fa452659e65f759b01fce630d027f5b781b14bd858",
                ),
                (
                    "random_4k.bin",
                    "281f76cd0a35f6393d2b43d4151362b0ad4e83503a760aa6b0961e2ee294df14",
                ),
            ][..],
        ),
        (
            "rar50/solid.rar",
            &[
                (
                    "hello.txt",
                    "a291257d14e55204e3d38ee1bf4a3256a32a2630a76e3bf28953ed6fae2c7e8b",
                ),
                (
                    "tiny.txt",
                    "62de6306211cb0e6bd25c6fa452659e65f759b01fce630d027f5b781b14bd858",
                ),
            ][..],
        ),
        (
            "rar15_40/rar300/compressed_text_rar300.rar",
            &[(
                "text.txt",
                "2397d3a533cf0ff3bacf43ada6bf304d7d0711f60bfea36bfa9b9e9fc6d937f3",
            )][..],
        ),
        (
            "rar13/README.RAR",
            &[(
                "README",
                "c676bb3ef0a3a7c4d2ad91d137b88d6d5c5e373e2e76978b109438552a187cb4",
            )][..],
        ),
        (
            "rar50/wild/libarchive_multiple_files_solid.rar",
            &[
                (
                    "test1.bin",
                    "7d89f86f9f69d744ffff3fc043e15bf89fc3ffc134ffcbb31d164a99bb8b67b0",
                ),
                (
                    "test2.bin",
                    "f81e6fceeeab366306b23466bf6bb3aac2875e0906dc20a8652be0696ceb15a2",
                ),
                (
                    "test3.bin",
                    "5e621f2b6ce8fed758c3df8221f994eda55d1e432c7cc4349c34a30ec2e1c43d",
                ),
                (
                    "test4.bin",
                    "2627f40180217252956edb9a426e8d3e344adaf89019d3bccbe04f6c3416dcdd",
                ),
            ][..],
        ),
    ] {
        let snapshot = open(&fixture(archive)).unwrap();
        let found = extract_all(&snapshot);
        let expected: Vec<_> = expected
            .iter()
            .map(|(name, digest)| (name.to_string(), digest.to_string()))
            .collect();
        assert_eq!(found, expected, "{archive}");
        let report = test_archive(
            &snapshot,
            &BTreeSet::new(),
            IntegrityMode::Test,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert!(
            report.entries.iter().all(|entry| entry.verdict.verified()),
            "{archive}: {:?}",
            report.entries
        );
    }
}

#[test]
fn a_solid_archive_read_out_of_order_still_gives_every_member() {
    let snapshot = open(&fixture("rar50/wild/libarchive_multiple_files_solid.rar")).unwrap();
    let mut stream = begin_stream(
        &snapshot,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
    )
    .unwrap();
    stream
        .preflight_entries(&mut [0, 1, 2, 3].into_iter())
        .unwrap();
    let mut digests = Vec::new();
    for id in [3, 1, 2, 0, 3] {
        let mut bytes = Vec::new();
        let copied = stream.copy_entry(id, &mut bytes, &mut |_| {}).unwrap();
        assert!(copied.crc32_verified);
        digests.push(sha256(&bytes));
    }
    assert_eq!(
        digests,
        [
            "2627f40180217252956edb9a426e8d3e344adaf89019d3bccbe04f6c3416dcdd",
            "f81e6fceeeab366306b23466bf6bb3aac2875e0906dc20a8652be0696ceb15a2",
            "5e621f2b6ce8fed758c3df8221f994eda55d1e432c7cc4349c34a30ec2e1c43d",
            "7d89f86f9f69d744ffff3fc043e15bf89fc3ffc134ffcbb31d164a99bb8b67b0",
            "2627f40180217252956edb9a426e8d3e344adaf89019d3bccbe04f6c3416dcdd",
        ]
    );
    stream.finish().unwrap();
}

#[test]
fn a_preview_reads_one_member_of_a_solid_archive() {
    let snapshot = open(&fixture("rar50/solid.rar")).unwrap();
    let preview = preview_entry(
        &snapshot,
        1,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(
        sha256(&preview.bytes),
        "62de6306211cb0e6bd25c6fa452659e65f759b01fce630d027f5b781b14bd858"
    );
}

#[test]
fn the_archive_comment_is_shown() {
    let snapshot = open(&fixture("rar50/with_comment.rar")).unwrap();
    let properties = archive_properties(
        &snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(
        properties.comment.text.as_deref(),
        Some("This is the archive comment.\n")
    );
}

/// RAR writes comments of at most 256 KB; opening used to decode at most
/// 1 MiB of one and turned editing off past that (#543). An open the user
/// started reads a comment of up to 128 MiB (`COMMENT_MEMORY`), which rars
/// holds as one buffer.
#[test]
fn a_comment_longer_than_rar_writes_opens_whole_and_keeps_editing_on() {
    let scratch = Scratch::new();
    let path = scratch.0.join("long-comment.rar");
    let text = "x".repeat(2 << 20);
    let mut builder =
        rars::Builder::new(rars::ArchiveVersion::Rar50).comment(Some(text.as_bytes().to_vec()));
    builder
        .add_bytes(b"inside.txt".to_vec(), b"inside\n".to_vec(), None, None)
        .unwrap();
    builder.write_to_path(&path, None).unwrap();
    let snapshot = open_archive(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(names(&snapshot), ["inside.txt"]);
    assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    let properties = archive_properties(
        &snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(properties.comment.text.as_deref(), Some(text.as_str()));
    assert!(
        snapshot
            .capabilities()
            .supports(super::super::ArchiveCapability::SaveCopy)
    );
}

/// Background work keeps its metadata budget: a comment over it is not
/// decoded, the files still open, and editing is off, as a save could not
/// keep a comment it did not read.
#[test]
fn a_comment_over_a_background_budget_is_not_decoded_and_the_files_still_open() {
    let scratch = Scratch::new();
    let path = scratch.0.join("long-comment.rar");
    let mut builder =
        rars::Builder::new(rars::ArchiveVersion::Rar50).comment(Some(b"x".repeat(2 << 20)));
    builder
        .add_bytes(b"inside.txt".to_vec(), b"inside\n".to_vec(), None, None)
        .unwrap();
    builder.write_to_path(&path, None).unwrap();
    let snapshot = open_archive(
        &path,
        &FilenamePolicy::default(),
        &ArchiveLimits {
            max_metadata_bytes: 1 << 20,
            ..ArchiveLimits::default()
        },
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(names(&snapshot), ["inside.txt"]);
    assert!(
        snapshot
            .warnings
            .iter()
            .any(|warning| warning == "The archive comment is larger than 1 MiB and is not shown."),
        "{:?}",
        snapshot.warnings
    );
    let properties = archive_properties(
        &snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(properties.comment.text, None);
    assert_eq!(extract_all(&snapshot).len(), 1);
    // A save would drop the comment it could not read, so editing is off.
    assert!(
        !snapshot
            .capabilities()
            .supports(super::super::ArchiveCapability::SaveCopy)
    );
    assert!(
        snapshot.warnings.iter().any(|warning| warning
            == "Editing is turned off: the archive comment cannot be read, so a save would lose it."),
        "{:?}",
        snapshot.warnings
    );
}

#[test]
fn encrypted_entries_are_listed_and_reported_as_encrypted_not_damaged() {
    let snapshot = open(&fixture("rar50/password_aes.rar")).unwrap();
    assert_eq!(names(&snapshot), ["hello.txt"]);
    assert!(snapshot.entries[0].encrypted);
    let report = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert!(matches!(report.entries[0].verdict, EntryVerdict::Encrypted));
}

#[test]
fn encrypted_headers_need_a_password_to_open() {
    let path = fixture("rar50/header_encrypted.rar");
    let error = open(&path).unwrap_err();
    assert_eq!(error, ArchiveError::PasswordRequired { entry_id: None });
    assert_eq!(
        diagnose_open(&path, &error).failure,
        OpenFailure::PasswordRequired {
            format: Some("RAR")
        }
    );
}

#[test]
fn a_volume_set_opens_as_one_archive() {
    // The fixture folder holds the whole set; the volume sets themselves
    // are tested in `volume_tests`.
    let snapshot = open(&fixture("rar50/multivol.part2.rar")).unwrap();
    assert_eq!(
        snapshot.entries.len(),
        open(&fixture("rar50/multivol.part1.rar"))
            .unwrap()
            .entries
            .len()
    );
    assert!(snapshot.capabilities().format.multi_disk);
}

#[test]
fn links_are_listed_as_links_with_their_targets() {
    let snapshot = open(&fixture("rar50/wild/symlink.rar")).unwrap();
    let kinds: Vec<_> = snapshot
        .entries
        .iter()
        .map(|entry| (entry.name.display.as_str(), entry.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("file.txt", EntryKind::File),
            ("symlink.txt", EntryKind::Symlink),
            ("dirlink", EntryKind::Symlink),
            ("dir", EntryKind::Directory),
        ]
    );
    let link = &snapshot.entries[1];
    assert_eq!(
        link.link,
        Some(EntryLink::Symbolic {
            target: Some("file.txt".into()),
            directory: Some(false),
            junction: false,
        })
    );
    assert!(matches!(
        &snapshot.entries[2].link,
        Some(EntryLink::Symbolic {
            directory: Some(true),
            ..
        })
    ));
    // Extracted as a link; never previewed as a document.
    let properties = entry_properties(&snapshot, link);
    assert!(properties.payload_read_supported);
    assert!(snapshot.check_entry(EntryAccess::Preview, 1).is_err());
    let value = |label| {
        properties
            .format_details
            .iter()
            .find(|detail| detail.label == label)
            .map(|detail| detail.value.as_str())
    };
    assert_eq!(value("Link"), Some("Unix symbolic link"));
    assert_eq!(value("Target"), Some("file.txt"));

    // Test verifies a RAR 5 link by its header, whose CRC32 was checked
    // when the archive was opened.
    let report = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert!(
        report.entries.iter().all(|entry| entry.verdict.verified()),
        "{:?}",
        report.entries
    );
    assert_eq!(
        report.entries[1].verdict,
        EntryVerdict::Verified { bytes: 8 }
    );

    // Extraction creates the link, or on Windows without Developer Mode
    // reports it as not created; it never writes the target as a file.
    let scratch = Scratch::new();
    let out = scratch.0.join("out");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &out,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    assert_eq!(report.files_written, 1);
    match fs::symlink_metadata(out.join("symlink.txt")) {
        Ok(metadata) => {
            assert!(metadata.file_type().is_symlink());
            assert_eq!(
                fs::read_link(out.join("symlink.txt")).unwrap(),
                Path::new("file.txt")
            );
            assert_eq!(fs::read(out.join("symlink.txt")).unwrap(), b"1234\n");
        }
        Err(error) => {
            if !cfg!(windows) {
                panic!("the link is missing: {error}");
            }
            assert!(
                report
                    .skipped
                    .iter()
                    .any(|skipped| skipped.path == "symlink.txt")
            );
        }
    }
}

#[test]
fn a_damaged_member_fails_the_test_and_the_others_still_pass() {
    let scratch = Scratch::new();
    let path = scratch.0.join("damaged.rar");
    let mut bytes = fs::read(fixture("rar50/multifile.rar")).unwrap();
    // The last bytes of random_4k.bin's stored payload, before the end block.
    let at = bytes.len() - 40;
    bytes[at] ^= 0xff;
    fs::write(&path, &bytes).unwrap();
    let snapshot = open(&path).unwrap();
    let report = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let verdicts: Vec<_> = report
        .entries
        .iter()
        .map(|entry| entry.verdict.verified())
        .collect();
    assert_eq!(verdicts, [true, true, false], "{:?}", report.entries);
    assert!(matches!(
        report.entries[2].verdict,
        EntryVerdict::Damaged { .. }
    ));
    leaves_out(&snapshot, &[2]);
}

/// Replace the stored CRC32 of the RAR 4 file whose data has `crc`, and
/// recompute its header checksum, so only that file fails its check.
fn with_wrong_rar4_crc(archive: &[u8], crc: u32) -> Vec<u8> {
    let mut bytes = archive.to_vec();
    let needle = crc.to_le_bytes();
    let at = bytes
        .windows(4)
        .position(|window| window == needle)
        .expect("the CRC is stored");
    // HEAD_CRC(2) HEAD_TYPE(1) HEAD_FLAGS(2) HEAD_SIZE(2) PACK_SIZE(4)
    // UNP_SIZE(4) HOST_OS(1) FILE_CRC(4)
    let header = at - 16;
    assert_eq!(bytes[header + 2], 0x74, "a file header");
    let size = u16::from_le_bytes([bytes[header + 5], bytes[header + 6]]) as usize;
    bytes[at] ^= 0xff;
    let check = crc32fast::hash(&bytes[header + 2..header + size]) as u16;
    bytes[header..header + 2].copy_from_slice(&check.to_le_bytes());
    bytes
}

#[test]
fn one_damaged_file_in_a_solid_archive_fails_alone() {
    let scratch = Scratch::new();
    let root = scratch.0.join("Solid");
    fs::create_dir(&root).unwrap();
    let files: Vec<(String, Vec<u8>)> = (0..6)
        .map(|n| {
            (
                format!("Solid/part-{n}.txt"),
                format!("line {n} of a solid archive\n")
                    .repeat(400 + n)
                    .into_bytes(),
            )
        })
        .collect();
    for (name, bytes) in &files {
        fs::write(scratch.0.join(name), bytes).unwrap();
    }
    let built = scratch.0.join("built.rar");
    create_archive(
        &plan(std::slice::from_ref(&root)),
        &built,
        &rar_options(RarVersion::Rar4, 3, true),
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let damaged = scratch.0.join("damaged.rar");
    let bytes = fs::read(&built).unwrap();
    fs::write(
        &damaged,
        with_wrong_rar4_crc(&bytes, crc32fast::hash(&files[2].1)),
    )
    .unwrap();
    let snapshot = open(&damaged).unwrap();
    let report = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    // rars goes on past the damaged file with the solid state it has, as
    // UnRAR does, so the files after it pass on their own checksums.
    let problems: Vec<_> = report.problems().map(|entry| entry.name.as_str()).collect();
    assert_eq!(problems, ["Solid/part-2.txt"], "{:?}", report.entries);
    assert_eq!(report.damaged, 1);
    assert_eq!(report.verified, snapshot.entries.len() - 1);
    leaves_out_what_a_test_finds(&snapshot);
}

#[test]
fn a_test_counts_the_archive_bytes_it_reads_and_stops_at_the_read_limit() {
    let path = fixture("rar50/multifile.rar");
    let archive_size = fs::metadata(&path).unwrap().len();
    let snapshot = open(&path).unwrap();
    let test = |limits: &StreamLimits| {
        test_archive(
            &snapshot,
            &BTreeSet::new(),
            IntegrityMode::Test,
            limits,
            &CancellationToken::new(),
            &mut |_| {},
        )
    };
    let report = test(&StreamLimits::user_started()).unwrap();
    assert_eq!(report.damaged, 0);
    assert!(
        report.bytes_read > 0 && report.bytes_read <= 2 * archive_size,
        "{} of {archive_size}",
        report.bytes_read
    );
    let limited = StreamLimits {
        max_read_bytes: 16,
        ..StreamLimits::user_started()
    };
    let stopped = test(&limited).unwrap();
    assert_eq!(stopped.stopped.as_deref(), Some("archive bytes read"));
    assert_eq!(stopped.verified, 0);
}

#[test]
fn a_changed_source_is_noticed_before_reading() {
    let scratch = Scratch::new();
    let path = scratch.0.join("changing.rar");
    fs::copy(fixture("rar50/multifile.rar"), &path).unwrap();
    let snapshot = open(&path).unwrap();
    fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .and_then(|mut file| io::Write::write_all(&mut file, b"tail"))
        .unwrap();
    let error = preview_entry(
        &snapshot,
        0,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap_err();
    assert_eq!(error, ArchiveError::SourceChanged);
}

#[test]
fn a_different_file_put_at_the_path_is_noticed() {
    let scratch = Scratch::new();
    let path = scratch.0.join("replaced.rar");
    fs::copy(fixture("rar50/multifile.rar"), &path).unwrap();
    let snapshot = open(&path).unwrap();
    // A copy with the same bytes, size and time, renamed over the original.
    let copy = scratch.0.join("copy.rar");
    fs::copy(&path, &copy).unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    fs::File::options()
        .write(true)
        .open(&copy)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    fs::rename(&copy, &path).unwrap();
    let report = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    );
    assert!(
        matches!(report, Err(ArchiveError::SourceChanged)),
        "{report:?}"
    );
    assert_eq!(
        snapshot
            .session
            .verify_metadata(&ArchiveLimits::default(), &CancellationToken::new()),
        Err(ArchiveError::SourceChanged)
    );
}

#[test]
fn cancellation_stops_a_stream() {
    let snapshot = open(&fixture("rar50/wild/libarchive_multiple_files_solid.rar")).unwrap();
    let cancel = CancellationToken::new();
    let mut stream = begin_stream(&snapshot, &StreamLimits::user_started(), &cancel).unwrap();
    stream.preflight_entries(&mut [0, 1].into_iter()).unwrap();
    cancel.cancel();
    let error = stream
        .copy_entry(0, &mut io::sink(), &mut |_| {})
        .unwrap_err();
    assert_eq!(error, ArchiveError::Cancelled);
}

pub(super) fn read_vint(bytes: &[u8], at: &mut usize) -> u64 {
    let mut value = 0u64;
    let mut shift = 0;
    loop {
        let byte = bytes[*at];
        *at += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return value;
        }
        shift += 7;
    }
}

fn write_vint(mut value: u64, out: &mut Vec<u8>) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

/// RAR 7.23 for Linux wrote `tests/fixtures/rar-v70-dictionary.hex`: two
/// files packed with RAR 7 compression and a 4480 MiB dictionary, and one
/// stored, in a non-solid archive (see THIRD_PARTY_NOTICES.md). `a.txt`
/// holds 3000 lines of `alpha line` (33,000 bytes), `b.txt` 3000 lines of
/// `beta line` (30,000 bytes).
pub(super) fn rar7_archive(scratch: &Scratch) -> PathBuf {
    let hex: String = include_str!("../../../../../tests/fixtures/rar-v70-dictionary.hex")
        .split_whitespace()
        .collect();
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect();
    let path = scratch.0.join("rar7.rar");
    fs::write(&path, bytes).unwrap();
    path
}

/// RAR 7.23 for Linux wrote `tests/fixtures/rar-v50-compat.hex` when it
/// appended to a solid archive with a 4224 MiB dictionary: `first.txt` and
/// `second.txt` keep their RAR 5 coded data under RAR 7 headers with the
/// RAR5-compat flag, and `third.txt` is RAR 7 coded after them in the same
/// solid stream (see THIRD_PARTY_NOTICES.md).
fn rar5_compat_archive(scratch: &Scratch) -> PathBuf {
    let hex: String = include_str!("../../../../../tests/fixtures/rar-v50-compat.hex")
        .split_whitespace()
        .collect();
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect();
    let path = scratch.0.join("compat.rar");
    fs::write(&path, bytes).unwrap();
    path
}

/// RAR 7 marks files it keeps RAR 5 coded with the RAR5-compat flag, and
/// UnRAR decodes them with RAR 5's tables. Decoded as RAR 7 they, and the
/// solid file after them, failed as damaged (#590). Each file now
/// extracts with its recorded size and CRC32, and so does a test.
#[test]
fn files_rar_7_marks_as_rar_5_coded_decode_as_rar_5() {
    let scratch = Scratch::new();
    let snapshot = open(&rar5_compat_archive(&scratch)).unwrap();
    let cancel = CancellationToken::new();
    let destination = scratch.0.join("out");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    for (name, size, crc) in [
        ("first.txt", 20_000, 0xbd2a_a6c3_u32),
        ("second.txt", 30_000, 0x3f36_cb99),
        ("third.txt", 25_000, 0xd536_f5a7),
    ] {
        let bytes = fs::read(destination.join(name)).unwrap();
        assert_eq!(bytes.len(), size, "{name}");
        assert_eq!(crc32fast::hash(&bytes), crc, "{name}");
    }
    let tested = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(tested.entries.len(), 3, "{tested:?}");
    assert!(
        tested.entries.iter().all(|entry| entry.verdict.verified()),
        "{tested:?}"
    );
}

/// A copy of a RAR 5 archive with each file header changed by `patch`,
/// which gets the file's position among the files, its unpacked size and
/// its compression information; each header's size and CRC32 are
/// rewritten to match. The archive must have no quick-open record.
pub(super) fn with_file_headers(
    archive: &[u8],
    patch: impl Fn(usize, &mut u64, &mut u64),
) -> Vec<u8> {
    let mut out = archive[..8].to_vec();
    let mut at = 8;
    let mut file = 0;
    while at < archive.len() {
        let start = at;
        let mut cursor = start + 4;
        let size = read_vint(archive, &mut cursor);
        let body = cursor;
        let end = body + usize::try_from(size).unwrap();
        let header_type = read_vint(archive, &mut cursor);
        let flags = read_vint(archive, &mut cursor);
        if flags & 1 != 0 {
            read_vint(archive, &mut cursor); // extra area size
        }
        let data = if flags & 2 != 0 {
            read_vint(archive, &mut cursor)
        } else {
            0
        };
        let next = end + usize::try_from(data).unwrap();
        if header_type != 2 {
            // The end of the archive header ends what is patched.
            let next = if header_type == 5 {
                archive.len()
            } else {
                next
            };
            out.extend_from_slice(&archive[start..next]);
            at = next;
            continue;
        }
        let file_flags = read_vint(archive, &mut cursor);
        let size_at = cursor;
        let mut unpacked = read_vint(archive, &mut cursor);
        let size_end = cursor;
        read_vint(archive, &mut cursor); // attributes
        if file_flags & 2 != 0 {
            cursor += 4;
        }
        if file_flags & 4 != 0 {
            cursor += 4;
        }
        let info_at = cursor;
        let mut info = read_vint(archive, &mut cursor);
        patch(file, &mut unpacked, &mut info);
        file += 1;
        let mut header = archive[body..size_at].to_vec();
        write_vint(unpacked, &mut header);
        header.extend_from_slice(&archive[size_end..info_at]);
        write_vint(info, &mut header);
        header.extend_from_slice(&archive[cursor..end]);
        let mut sized = Vec::new();
        write_vint(header.len() as u64, &mut sized);
        sized.extend_from_slice(&header);
        out.extend_from_slice(&crc32fast::hash(&sized).to_le_bytes());
        out.extend_from_slice(&sized);
        out.extend_from_slice(&archive[end..next]);
        at = next;
    }
    out
}

/// RAR 7 compression information with the dictionary `(32 + fraction) <<
/// (power + 12)` bytes in place of the one it declares.
pub(super) fn with_dictionary(info: u64, power: u64, fraction: u64) -> u64 {
    info & !(0x3ff << 10) | power << 10 | fraction << 15
}

const MIB: u64 = 1024 * 1024;
const GIB: u64 = 1024 * MIB;

fn alpha() -> Vec<u8> {
    "alpha line\n".repeat(3000).into_bytes()
}

fn beta() -> Vec<u8> {
    "beta line\n".repeat(3000).into_bytes()
}

fn memory(decoder_memory: DecoderMemory) -> StreamLimits {
    StreamLimits {
        decoder_memory,
        ..StreamLimits::user_started()
    }
}

/// The window an entry needs, from a stream with `limits` that announces
/// `entries`: `Ok` when it may take it, else the refusal.
fn preflight(
    snapshot: &ArchiveSnapshot,
    limits: &StreamLimits,
    entries: &[u64],
) -> Result<(), ArchiveError> {
    let mut stream = begin_stream(snapshot, limits, &CancellationToken::new())?;
    stream.preflight_entries(&mut entries.iter().copied())
}

/// RAR 7.23 declared a 4480 MiB dictionary for two text files of about
/// 30 KB. Each read takes the file's size, not the dictionary: a background
/// preview reads it, and a bound of the larger file's size extracts all
/// three files. A byte less is refused before anything is written, with
/// the amount (#583). RAR itself refuses this archive unless `-md` allows
/// 4480 MiB, because UnRAR allocates the declared dictionary.
#[test]
fn a_rar_7_dictionary_over_4_gib_takes_only_what_its_files_need() {
    let scratch = Scratch::new();
    let snapshot = open(&rar7_archive(&scratch)).unwrap();
    let cancel = CancellationToken::new();
    let preview = preview_entry(&snapshot, 0, &ArchiveLimits::default(), &cancel).unwrap();
    assert_eq!(*preview.bytes, alpha());

    let destination = scratch.0.join("out");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits {
            stream: memory(DecoderMemory::Allowed(33_000)),
            ..ExtractionLimits::default()
        },
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(fs::read(destination.join("a.txt")).unwrap(), alpha());
    assert_eq!(fs::read(destination.join("b.txt")).unwrap(), beta());
    assert_eq!(fs::read(destination.join("c.txt")).unwrap(), b"gamma\n");

    let refused = Err(ArchiveError::MemoryNeeded {
        needed: 33_000,
        limit: MemoryLimit::Allowed { bytes: 32_999 },
    });
    let tight = memory(DecoderMemory::Allowed(32_999));
    assert_eq!(preflight(&snapshot, &tight, &[1, 0]), refused);
    assert_eq!(preflight(&snapshot, &tight, &[1, 2]), Ok(()));
    let destination = scratch.0.join("refused");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits {
            stream: tight.clone(),
            ..ExtractionLimits::default()
        },
        &cancel,
        &mut |_| {},
    );
    // Nothing is written: the stream refuses the selection as a whole.
    let error = match report {
        Err(error) => error,
        Ok(report) => {
            assert_eq!(report.files_written, 0, "{report:?}");
            report.error.expect("the extraction stopped")
        }
    };
    assert_eq!(Err(error), refused);
    assert!(!destination.join("b.txt").exists());
    // A test stops before it reads a file past the bound, with the most a
    // file it reads needs, so the user can allow that once and test again.
    assert_eq!(
        test_archive(
            &snapshot,
            &BTreeSet::new(),
            IntegrityMode::Test,
            &tight,
            &cancel,
            &mut |_| {},
        )
        .map(|_| ()),
        refused
    );
    let report = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert!(
        report.entries.iter().all(|entry| entry.verdict.verified()),
        "{:?}",
        report.entries
    );
}

/// RAR 7 allows dictionaries up to 64 GiB, and UnRAR reads a file with a
/// larger one as an unknown version: such an entry is refused as
/// unsupported before decoding, and the other files still read. A file
/// with exactly 64 GiB reads.
#[test]
fn a_dictionary_past_the_64_gib_of_rar_7_is_refused_for_its_entry() {
    let scratch = Scratch::new();
    let original = fs::read(rar7_archive(&scratch)).unwrap();
    let cancel = CancellationToken::new();
    let patched = |power: u64, fraction: u64, name: &str| {
        let path = scratch.0.join(name);
        fs::write(
            &path,
            with_file_headers(&original, |file, _, info| {
                if file == 0 {
                    *info = with_dictionary(*info, power, fraction);
                }
            }),
        )
        .unwrap();
        open(&path).unwrap()
    };
    // 33 << 31: 66 GiB.
    let past = patched(19, 1, "past.rar");
    let refusal = ArchiveError::Unsupported(
        "the entry declares a 66 GiB dictionary, more than the 64 GiB RAR 7 allows".into(),
    );
    assert_eq!(
        preview_entry(&past, 0, &ArchiveLimits::default(), &cancel).map(|_| ()),
        Err(refusal.clone())
    );
    assert_eq!(
        preflight(&past, &StreamLimits::user_started(), &[0]),
        Err(refusal)
    );
    assert_eq!(
        *preview_entry(&past, 1, &ArchiveLimits::default(), &cancel)
            .unwrap()
            .bytes,
        beta()
    );
    // 32 << 31: 64 GiB.
    let most = patched(19, 0, "most.rar");
    assert_eq!(
        *preview_entry(&most, 0, &ArchiveLimits::default(), &cancel)
            .unwrap()
            .bytes,
        alpha()
    );
}

/// In a solid stream the window reaches every file before the one read,
/// so a read of the second file of a RAR 7 solid archive whose files
/// declare an 8 GiB dictionary needs both files' sizes. rars writes the
/// archive with a 192 KiB dictionary; the larger one declared decodes the
/// same bytes.
#[test]
fn a_solid_window_needs_the_files_before_the_one_read() {
    let scratch = Scratch::new();
    let written = scratch.0.join("written.rar");
    let texts =
        ["first", "second"].map(|word| format!("the {word} file of a solid stream\n").repeat(6000));
    let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar70)
        .solid(true)
        .dictionary_size(Some(192 << 10));
    for (name, text) in ["a.txt", "b.txt"].iter().zip(&texts) {
        builder
            .add_bytes(
                name.as_bytes().to_vec(),
                text.clone().into_bytes(),
                None,
                None,
            )
            .unwrap();
    }
    builder.write_to_path(&written, None).unwrap();
    let path = scratch.0.join("solid.rar");
    let (first, both) = (
        texts[0].len() as u64,
        (texts[0].len() + texts[1].len()) as u64,
    );
    fs::write(
        &path,
        with_file_headers(&fs::read(&written).unwrap(), |_, _, info| {
            // 32 << 28: 8 GiB.
            *info = with_dictionary(*info, 16, 0);
        }),
    )
    .unwrap();
    let snapshot = open(&path).unwrap();
    assert_eq!(
        preflight(&snapshot, &memory(DecoderMemory::Allowed(first)), &[0]),
        Ok(())
    );
    assert_eq!(
        preflight(&snapshot, &memory(DecoderMemory::Allowed(both - 1)), &[1]),
        Err(ArchiveError::MemoryNeeded {
            needed: both,
            limit: MemoryLimit::Allowed { bytes: both - 1 },
        })
    );
    let mut stream = begin_stream(
        &snapshot,
        &memory(DecoderMemory::Allowed(both)),
        &CancellationToken::new(),
    )
    .unwrap();
    stream.preflight_entries(&mut [1, 0].into_iter()).unwrap();
    for (id, text) in texts.iter().enumerate() {
        let mut bytes = Vec::new();
        let copied = stream
            .copy_entry(id as u64, &mut bytes, &mut |_| {})
            .unwrap();
        assert!(copied.crc32_verified);
        assert_eq!(bytes, text.as_bytes());
    }
    stream.finish().unwrap();
}

/// A window over 4 GiB waits for the user even when the memory is there,
/// as RAR reads a dictionary over 4 GiB only when `-md` allows it. The
/// user's own bound allows it, and background work keeps its bound. The
/// first file's header is patched to declare 5 GiB of data and an 8 GiB
/// dictionary; the check comes before anything is decoded.
#[test]
fn a_window_over_4_gib_waits_for_the_user_however_much_memory_is_available() {
    let scratch = Scratch::new();
    let path = scratch.0.join("large.rar");
    fs::write(
        &path,
        with_file_headers(
            &fs::read(rar7_archive(&scratch)).unwrap(),
            |file, size, info| {
                if file == 0 {
                    *size = 5 * GIB;
                    *info = with_dictionary(*info, 16, 0);
                }
            },
        ),
    )
    .unwrap();
    let snapshot = open(&path).unwrap();
    let _available = test_memory::set(64 * GIB);
    let asked = Err(ArchiveError::MemoryNeeded {
        needed: 5 * GIB,
        limit: MemoryLimit::Unasked { bytes: 4 * GIB },
    });
    assert_eq!(
        preflight(&snapshot, &StreamLimits::user_started(), &[0]),
        asked
    );
    assert_eq!(
        test_archive(
            &snapshot,
            &BTreeSet::new(),
            IntegrityMode::Test,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .map(|_| ()),
        asked
    );
    assert_eq!(
        preflight(&snapshot, &memory(DecoderMemory::Allowed(5 * GIB)), &[0]),
        Ok(())
    );
    assert_eq!(
        preflight(
            &snapshot,
            &memory(DecoderMemory::Allowed(5 * GIB - 1)),
            &[0]
        ),
        Err(ArchiveError::MemoryNeeded {
            needed: 5 * GIB,
            limit: MemoryLimit::Allowed { bytes: 5 * GIB - 1 },
        })
    );
    assert_eq!(
        preflight(&snapshot, &StreamLimits::default(), &[0]),
        Err(ArchiveError::MemoryNeeded {
            needed: 5 * GIB,
            limit: MemoryLimit::Background { bytes: 256 * MIB },
        })
    );
    // The other files take their own size.
    assert_eq!(
        preflight(&snapshot, &StreamLimits::user_started(), &[1, 2]),
        Ok(())
    );
}

/// RAR 7.23 wrote `tests/fixtures/rar-v70-solid.hex`: four text files in
/// one solid stream with RAR 7 compression and a 4224 MiB dictionary (see
/// THIRD_PARTY_NOTICES.md). Here its first file is patched to declare
/// [`FIRST`] bytes, 4 GiB and one, so every file's window is past 4 GiB:
/// each holds the files before it. The first file holds 11,000 bytes and
/// fails as damaged; the others read.
fn rar7_solid_crossing(scratch: &Scratch) -> PathBuf {
    let hex: String = include_str!("../../../../../tests/fixtures/rar-v70-solid.hex")
        .split_whitespace()
        .collect();
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect();
    let path = scratch.0.join("crossing.rar");
    fs::write(
        &path,
        with_file_headers(&bytes, |file, size, _| {
            if file == 0 {
                *size = FIRST;
            }
        }),
    )
    .unwrap();
    path
}

/// What the files of [`rar7_solid_crossing`] need, in order.
const FIRST: u64 = 4 * GIB + 1;
const SECOND: u64 = FIRST + 9_000;
const THIRD: u64 = SECOND + 7_700;
const LAST: u64 = THIRD + 5_500;

/// Past 4 GiB each later file of a solid stream needs more than the one
/// before. A refusal names the most that what the work reads needs, so
/// agreeing to that amount once lets the whole work finish (#583): the
/// files an extraction announces, the entries a test or hash reads from
/// the one refused on, and for a read of one entry, that entry alone.
#[test]
fn a_refusal_names_the_most_that_the_whole_work_reads() {
    let scratch = Scratch::new();
    let snapshot = open(&rar7_solid_crossing(&scratch)).unwrap();
    let cancel = CancellationToken::new();
    let tight = memory(DecoderMemory::Allowed(GIB));
    let refused = |needed| {
        Err(ArchiveError::MemoryNeeded {
            needed,
            limit: MemoryLimit::Allowed { bytes: GIB },
        })
    };
    assert_eq!(preflight(&snapshot, &tight, &[1, 2, 3]), refused(LAST));
    assert_eq!(preflight(&snapshot, &tight, &[2, 1]), refused(THIRD));
    assert_eq!(preflight(&snapshot, &tight, &[1]), refused(SECOND));
    // A read of one entry that nothing announced, such as the export Open
    // With makes, names what that entry needs.
    let mut stream = begin_stream(&snapshot, &tight, &cancel).unwrap();
    assert_eq!(
        stream.copy_entry(1, &mut Vec::new(), &mut |_| {}).map(drop),
        refused(SECOND)
    );
    // The entries a test will read, whichever it reads first.
    let mut stream = begin_stream(&snapshot, &tight, &cancel).unwrap();
    stream.will_read(&mut [0, 1, 2].into_iter());
    assert_eq!(
        stream.copy_entry(1, &mut Vec::new(), &mut |_| {}).map(drop),
        refused(THIRD)
    );
    let mut stream = begin_stream(&snapshot, &tight, &cancel).unwrap();
    stream.will_read(&mut [2, 1].into_iter());
    assert_eq!(
        stream.copy_entry(1, &mut Vec::new(), &mut |_| {}).map(drop),
        refused(THIRD)
    );
    let test = |selected: &[u64], limits: &StreamLimits, mode| {
        test_archive(
            &snapshot,
            &selected.iter().copied().collect(),
            mode,
            limits,
            &cancel,
            &mut |_| {},
        )
    };
    for mode in [IntegrityMode::Test, IntegrityMode::Sha256] {
        assert_eq!(test(&[], &tight, mode).map(drop), refused(LAST));
        assert_eq!(test(&[0, 1, 2], &tight, mode).map(drop), refused(THIRD));
    }

    // That amount reads every file, as the user's bound or as agreed in the
    // desktop's memory alert after it asked, with plenty of memory, for
    // what RAR reads only when allowed.
    let _available = test_memory::set(64 * GIB);
    assert_eq!(
        test(&[], &StreamLimits::user_started(), IntegrityMode::Test).map(drop),
        Err(ArchiveError::MemoryNeeded {
            needed: LAST,
            limit: MemoryLimit::Unasked { bytes: 4 * GIB },
        })
    );
    for (round, limits) in [
        memory(DecoderMemory::Allowed(LAST)),
        memory(DecoderMemory::Agreed(LAST)),
    ]
    .into_iter()
    .enumerate()
    {
        let report = test(&[], &limits, IntegrityMode::Test).unwrap();
        let verdicts: Vec<(bool, bool)> = report
            .entries
            .iter()
            .map(|entry| (entry.verdict.verified(), entry.verdict.damaged()))
            .collect();
        assert_eq!(
            verdicts,
            [(false, true), (true, false), (true, false), (true, false)],
            "{:?}",
            report.entries
        );
        let destination = scratch.0.join(format!("out-{round}"));
        let report = extract_archive(
            &snapshot,
            &ExtractionSelection::Entries(vec![1, 2, 3]),
            &destination,
            &ExtractionLimits {
                stream: limits.clone(),
                ..ExtractionLimits::default()
            },
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
        assert_eq!(
            fs::read(destination.join("d.txt")).unwrap(),
            b"delta line\n".repeat(500)
        );
    }
}

/// A member the producer will not read adds nothing to what a test's
/// refusal names: here the last file declares 2 GiB, past the stream's
/// bound for one entry, so a test reads up to the third file and names
/// what that needs. Without the bound it names the dictionary.
#[test]
fn a_refusal_leaves_out_what_the_stream_will_not_read() {
    let scratch = Scratch::new();
    let hex: String = include_str!("../../../../../tests/fixtures/rar-v70-solid.hex")
        .split_whitespace()
        .collect();
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect();
    let path = scratch.0.join("past-the-entry-bound.rar");
    fs::write(
        &path,
        with_file_headers(&bytes, |file, size, _| match file {
            0 => *size = FIRST,
            3 => *size = 2 * GIB,
            _ => {}
        }),
    )
    .unwrap();
    let snapshot = open(&path).unwrap();
    let cancel = CancellationToken::new();
    let bounded = StreamLimits {
        max_entry_bytes: GIB,
        ..memory(DecoderMemory::Allowed(GIB))
    };
    let refusal = |limits: &StreamLimits| {
        let mut stream = begin_stream(&snapshot, limits, &cancel).unwrap();
        stream.will_read(&mut [1, 2, 3].into_iter());
        stream.copy_entry(1, &mut Vec::new(), &mut |_| {}).map(drop)
    };
    assert_eq!(
        refusal(&bounded),
        Err(ArchiveError::MemoryNeeded {
            needed: THIRD,
            limit: MemoryLimit::Allowed { bytes: GIB },
        })
    );
    assert_eq!(
        refusal(&memory(DecoderMemory::Allowed(GIB))),
        Err(ArchiveError::MemoryNeeded {
            needed: 4224 * MIB,
            limit: MemoryLimit::Allowed { bytes: GIB },
        })
    );
}

pub(super) fn plan(sources: &[PathBuf]) -> super::super::NewArchiveInputs {
    super::super::plan_new_archive_inputs(
        sources,
        &super::super::InputLimits::from(&StreamLimits::default()),
        &CancellationToken::new(),
    )
    .expect("plan the inputs")
}

pub(super) fn rar_options(version: RarVersion, level: u8, solid: bool) -> CreateOptions {
    CreateOptions {
        format: CreateFormat::Rar(RarWriteOptions {
            version,
            level,
            solid,
            volume_size: None,
            recovery_record: None,
            recovery_volumes: None,
        }),
        ..CreateOptions::default()
    }
}

/// A folder of files that compress differently, an empty file, a nested
/// folder and, when asked, a name outside ASCII.
pub(super) fn sample_folder(scratch: &Scratch, unicode: bool) -> (PathBuf, Vec<(String, Vec<u8>)>) {
    let root = scratch.0.join("Field Notes");
    fs::create_dir_all(root.join("days/late")).unwrap();
    let mut files = vec![
        (
            "Field Notes/readings.csv".to_owned(),
            b"time,depth\n".repeat(700),
        ),
        (
            "Field Notes/days/noise.bin".to_owned(),
            (0..70_000_u32)
                .map(|value| (value.wrapping_mul(2_654_435_761) >> 13) as u8)
                .collect(),
        ),
        ("Field Notes/days/late/empty.txt".to_owned(), Vec::new()),
        (
            "Field Notes/days/late/README.txt".to_owned(),
            b"Read me.\n".to_vec(),
        ),
    ];
    if unicode {
        files.push(("Field Notes/Привет, мир.txt".to_owned(), "日本語\n".into()));
    }
    for (name, bytes) in &files {
        fs::write(scratch.0.join(name), bytes).unwrap();
    }
    (root, files)
}

#[test]
fn a_new_rar_archive_holds_the_selected_files_in_every_mode() {
    for (version, level, solid) in [
        (RarVersion::Rar5, 3, false),
        (RarVersion::Rar5, 5, true),
        (RarVersion::Rar5, 0, false),
        (RarVersion::Rar5, RAR_SMALLEST_LEVEL, true),
        (RarVersion::Rar4, 3, false),
        (RarVersion::Rar4, 1, true),
        (RarVersion::Rar4, 0, false),
    ] {
        let scratch = Scratch::new();
        // RAR 4 gives names outside ASCII a Unicode name field too (#410).
        let (root, files) = sample_folder(&scratch, true);
        let inputs = plan(std::slice::from_ref(&root));
        let destination = scratch.0.join("new.rar");
        let mut phases = Vec::new();
        let created = create_archive(
            &inputs,
            &destination,
            &rar_options(version, level, solid),
            &StreamLimits::default(),
            &CancellationToken::new(),
            &mut |sample| phases.push(sample.phase),
        )
        .unwrap_or_else(|error| panic!("{version:?} {level} {solid}: {error}"));
        let case = format!("{version:?} level {level} solid {solid}");
        assert!(destination.is_file(), "{case}");
        assert_eq!(created.report.files, files.len(), "{case}");
        assert_eq!(created.report.folders, 3, "{case}");
        assert!(phases.contains(&CreatePhase::Verifying), "{case}");
        assert_eq!(created.snapshot.capabilities().provider, "rars", "{case}");

        // Reopen the published file, as a person would.
        let snapshot = open(&destination).unwrap();
        let listed: BTreeSet<_> = names(&snapshot).into_iter().collect();
        for (name, _) in &files {
            assert!(
                listed.contains(name.as_str()),
                "{case}: {name} in {listed:?}"
            );
        }
        assert!(
            listed.contains("Field Notes/days/late"),
            "{case}: {listed:?}"
        );
        // The name outside ASCII is declared Unicode in both formats, so it
        // needs no encoding decision.
        let cyrillic = snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == "Field Notes/Привет, мир.txt")
            .unwrap();
        assert_eq!(cyrillic.name.state, NameState::Resolved, "{case}");
        let expected: BTreeSet<_> = files
            .iter()
            .map(|(name, bytes)| (name.clone(), sha256(bytes)))
            .collect();
        let extracted: BTreeSet<_> = extract_all(&snapshot).into_iter().collect();
        assert_eq!(extracted, expected, "{case}");
        let report = test_archive(
            &snapshot,
            &BTreeSet::new(),
            IntegrityMode::Test,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.damaged, 0, "{case}");
        assert_eq!(report.verified, snapshot.entries.len(), "{case}");

        let csv = snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == "Field Notes/readings.csv")
            .unwrap();
        let disk = fs::metadata(root.join("readings.csv")).unwrap();
        let disk_seconds = disk
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let (stored, expected) = match version {
            RarVersion::Rar5 => (csv.modified_time.utc_seconds, disk_seconds),
            // RAR 4 keeps local wall-clock time in 2-second steps.
            RarVersion::Rar4 => {
                let local =
                    local_zone().to_datetime(jiff::Timestamp::from_second(disk_seconds).unwrap());
                let seconds = super::super::provider::civil_seconds(
                    local.year() as u16,
                    local.month() as u8,
                    local.day() as u8,
                    local.hour() as u8,
                    local.minute() as u8,
                    local.second() as u8,
                );
                (csv.modified_time.dos_seconds, seconds.unwrap())
            }
        };
        let stored = stored.unwrap_or_else(|| panic!("{case}: no stored time"));
        assert!(
            (expected - stored).abs() <= 1,
            "{case}: {expected} {stored}"
        );
        let codec = csv.container.codec.as_deref().unwrap_or_default();
        let expected_codec = match (level, version) {
            (0, _) => "stored",
            (_, RarVersion::Rar5) => "rar5",
            (_, RarVersion::Rar4) => "rar29",
        };
        assert_eq!(codec, expected_codec, "{case}");
    }
}

/// RAR and UnRAR give a folder its permissions when they come to it. Were a
/// read-only one before its files, they could not write them (#1150).
#[test]
fn a_new_rar_has_each_folder_after_everything_in_it() {
    let options = |version, solid, recovery_record, volume_size| CreateOptions {
        format: CreateFormat::Rar(RarWriteOptions {
            version,
            level: 3,
            solid,
            volume_size,
            recovery_record,
            recovery_volumes: None,
        }),
        ..CreateOptions::default()
    };
    for (version, solid, recovery_record, volume_size) in [
        (RarVersion::Rar5, false, None, None),
        (RarVersion::Rar5, true, Some(5), None),
        (RarVersion::Rar5, false, None, Some(40_000)),
        (RarVersion::Rar4, false, None, None),
        (RarVersion::Rar4, true, None, None),
        (RarVersion::Rar4, false, None, Some(40_000)),
    ] {
        let case = format!("{version:?} {solid} {recovery_record:?} {volume_size:?}");
        let scratch = Scratch::new();
        let (root, _) = sample_folder(&scratch, false);
        fs::create_dir_all(root.join("days-off/empty")).unwrap();
        fs::write(root.join("days-off.txt"), b"beside the folder").unwrap();
        fs::write(scratch.0.join("alone.txt"), b"beside the root").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(root.join("days"), fs::Permissions::from_mode(0o555)).unwrap();
        }
        let created = create_archive(
            &plan(&[root.clone(), scratch.0.join("alone.txt")]),
            &scratch.0.join("new.rar"),
            &options(version, solid, recovery_record, volume_size),
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{case}: {error}"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(root.join("days"), fs::Permissions::from_mode(0o755)).unwrap();
        }
        assert_eq!(
            names(&created.snapshot),
            [
                "Field Notes/days/late/README.txt",
                "Field Notes/days/late/empty.txt",
                "Field Notes/days/late",
                "Field Notes/days/noise.bin",
                "Field Notes/days",
                "Field Notes/days-off/empty",
                "Field Notes/days-off",
                "Field Notes/days-off.txt",
                "Field Notes/readings.csv",
                "Field Notes",
                "alone.txt",
            ],
            "{case}"
        );
        assert_eq!(created.report.folders, 5, "{case}");
        #[cfg(unix)]
        {
            let entries = &created.snapshot.entries;
            let days = entries
                .iter()
                .find(|it| it.name.display == "Field Notes/days");
            assert_eq!(days.unwrap().posix_permissions, Some(0o555), "{case}");
        }
    }
}

#[test]
fn a_large_file_that_does_not_compress_is_sampled_then_stored_and_verified() {
    // rars samples a file of 1 MiB or more at sixteen places to see whether
    // it compresses, seeking between them, then stores it.
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let noise: Vec<u8> = (0..3 << 20)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect();
    for (version, solid) in [
        (RarVersion::Rar5, false),
        (RarVersion::Rar5, true),
        (RarVersion::Rar4, false),
        (RarVersion::Rar4, true),
    ] {
        let scratch = Scratch::new();
        let root = scratch.0.join("Video");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("clip.bin"), &noise).unwrap();
        fs::write(root.join("notes.txt"), b"a note\n".repeat(50)).unwrap();
        let destination = scratch.0.join("video.rar");
        create_archive(
            &plan(std::slice::from_ref(&root)),
            &destination,
            &rar_options(version, 3, solid),
            &StreamLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{version:?} solid {solid}: {error}"));
        let snapshot = open(&destination).unwrap();
        let extracted: BTreeSet<_> = extract_all(&snapshot).into_iter().collect();
        assert!(
            extracted.contains(&("Video/clip.bin".to_owned(), sha256(&noise))),
            "{version:?} solid {solid}"
        );
        // Stored, not coded: the archive is hardly larger than the noise.
        let size = fs::metadata(&destination).unwrap().len();
        assert!(
            size < noise.len() as u64 + 4096,
            "{version:?} solid {solid}: {size}"
        );
    }
}

#[test]
fn a_file_that_changes_after_review_is_packed_as_it_is_and_leaves_nothing_else() {
    let scratch = Scratch::new();
    let (root, _) = sample_folder(&scratch, false);
    let inputs = plan(std::slice::from_ref(&root));
    fs::write(root.join("readings.csv"), b"changed").unwrap();
    let destination = scratch.0.join("new.rar");
    let result = create_archive(
        &inputs,
        &destination,
        &rar_options(RarVersion::Rar5, 3, true),
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    );
    let created = result.unwrap();
    let changed: Vec<_> = created.report.changed().collect();
    assert_eq!(changed, ["Field Notes/readings.csv"]);
    let extracted: BTreeSet<_> = extract_all(&created.snapshot).into_iter().collect();
    assert!(extracted.contains(&("Field Notes/readings.csv".to_owned(), sha256(b"changed"))));
    let mut left: Vec<_> = fs::read_dir(&scratch.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    left.sort();
    assert_eq!(left, ["Field Notes", "new.rar"]);
}

#[test]
fn creating_a_rar_stops_when_cancelled_in_any_phase_and_refuses_an_existing_file() {
    let scratch = Scratch::new();
    let (root, _) = sample_folder(&scratch, false);
    let inputs = plan(std::slice::from_ref(&root));
    let options = rar_options(RarVersion::Rar4, 3, true);
    for stop in [
        CreatePhase::Writing,
        CreatePhase::Verifying,
        CreatePhase::Publishing,
    ] {
        let cancel = CancellationToken::new();
        let destination = scratch.0.join(format!("{stop:?}.rar"));
        let result = create_archive(
            &inputs,
            &destination,
            &options,
            &StreamLimits::default(),
            &cancel,
            &mut |sample| {
                if sample.phase == stop {
                    cancel.cancel();
                }
            },
        );
        assert!(
            matches!(result, Err(ArchiveError::Cancelled)),
            "{stop:?}: {result:?}"
        );
        assert!(!destination.exists(), "{stop:?}");
    }
    let existing = scratch.0.join("existing.rar");
    fs::write(&existing, b"keep").unwrap();
    let result = create_archive(
        &inputs,
        &existing,
        &options,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    );
    assert!(result.is_err());
    assert_eq!(fs::read(&existing).unwrap(), b"keep");
}

/// A new RAR archive or volume set has no size limit, so it keeps the
/// free-space reserve of the volume it is written to, in RAR 5 and RAR 4
/// alike: a single archive through rars's cancellation poll, since rars
/// writes the file itself, and each volume through the same check as a ZIP
/// stage. A write that would go below the reserve is refused and leaves
/// nothing behind.
#[test]
fn a_new_rar_and_a_rar_volume_set_keep_the_free_space_reserve() {
    use super::super::free_space::{FREE_SPACE_RESERVE, test_space};

    let scratch = Scratch::new();
    let (root, _) = sample_folder(&scratch, false);
    let inputs = plan(std::slice::from_ref(&root));
    let _space = test_space::set(FREE_SPACE_RESERVE);
    for version in [RarVersion::Rar5, RarVersion::Rar4] {
        for volume_size in [None, Some(4 * 1024)] {
            let case = format!("{version:?} {volume_size:?}");
            let options = CreateOptions {
                format: CreateFormat::Rar(RarWriteOptions {
                    version,
                    level: 3,
                    solid: false,
                    volume_size,
                    recovery_record: None,
                    recovery_volumes: None,
                }),
                ..CreateOptions::default()
            };
            let result = create_archive(
                &inputs,
                &scratch.0.join("new.rar"),
                &options,
                &StreamLimits::user_started(),
                &CancellationToken::new(),
                &mut |_| {},
            );
            assert!(
                matches!(result, Err(ArchiveError::InsufficientSpace { .. })),
                "{case}: {result:?}"
            );
            let left: Vec<_> = fs::read_dir(&scratch.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name())
                .collect();
            assert_eq!(left, [std::ffi::OsString::from("Field Notes")], "{case}");
        }
    }
}

/// Smallest packs RAR 5 with rars's own search at level 5, which the archive
/// records as RAR's Best; RAR 4 offers RAR's levels only.
#[test]
fn smallest_packs_rar5_no_larger_than_best_and_is_refused_for_rar4() {
    let scratch = Scratch::new();
    let root = scratch.0.join("words");
    fs::create_dir_all(&root).unwrap();
    let words = [
        "level ",
        "ladder ",
        "window ",
        "match ",
        "archive ",
        "smallest\n",
    ];
    let mut state = 0x2545_f491_u32;
    let text: String = (0..60_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            words[state as usize % words.len()]
        })
        .collect();
    fs::write(root.join("words.txt"), &text).unwrap();
    let inputs = plan(std::slice::from_ref(&root));
    let size = |level: u8| {
        let destination = scratch.0.join(format!("level-{level}.rar"));
        create_archive(
            &inputs,
            &destination,
            &rar_options(RarVersion::Rar5, level, false),
            &StreamLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("level {level}: {error}"));
        let archive = rars::ArchiveReader::read_path(&destination).unwrap();
        let rars::Archive::Rar50Plus(archive) = archive else {
            panic!("a RAR 5 archive");
        };
        let info = archive
            .files()
            .find(|file| !file.is_directory())
            .unwrap()
            .decoded_compression_info()
            .unwrap();
        (fs::metadata(&destination).unwrap().len(), info.method)
    };
    let (best, best_level) = size(5);
    let (smallest, smallest_level) = size(RAR_SMALLEST_LEVEL);
    assert!(smallest <= best, "Smallest {smallest} bytes, Best {best}");
    assert_eq!((best_level, smallest_level), (5, 5));
    assert_eq!(
        RarWriteOptions::level_name(RAR_SMALLEST_LEVEL),
        Some("Smallest")
    );

    let refused = create_archive(
        &inputs,
        &scratch.0.join("rar4.rar"),
        &rar_options(RarVersion::Rar4, RAR_SMALLEST_LEVEL, false),
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    );
    assert!(
        matches!(&refused, Err(ArchiveError::Unsupported(message)) if message.contains("RAR 5 only")),
        "{refused:?}"
    );
}

#[test]
fn only_solid_rar4_warns_that_libarchive_cannot_open_it() {
    let warned = |version, level, solid| {
        RarWriteOptions {
            version,
            level,
            solid,
            volume_size: None,
            recovery_record: None,
            recovery_volumes: None,
        }
        .warning()
    };
    assert_eq!(warned(RarVersion::Rar4, 3, true), Some(SOLID_RAR4_WARNING));
    assert_eq!(warned(RarVersion::Rar4, 3, false), None);
    // Stored files share no stream, so the archive is not solid.
    assert_eq!(warned(RarVersion::Rar4, 0, true), None);
    assert_eq!(warned(RarVersion::Rar5, 5, true), None);
    assert!(SOLID_RAR4_WARNING.contains("libarchive"));
}

mod links;

#[test]
fn a_preview_says_beforehand_when_a_solid_member_before_it_is_too_large() {
    let snapshot = open(&fixture("rar50/solid.rar")).unwrap();
    let skipped = snapshot.entries[0].size;
    assert!(skipped > 1);
    let defaults = ArchiveLimits::default();
    assert!(snapshot.preview_within(0, &defaults));
    assert!(snapshot.preview_within(1, &defaults));
    // The first member decodes nothing before it; the second needs the
    // first decoded, which is larger than this preview size limit.
    let tight = ArchiveLimits {
        max_preview_bytes: skipped - 1,
        ..defaults
    };
    assert!(snapshot.entries[1].size <= tight.max_preview_bytes);
    assert!(snapshot.preview_within(0, &tight));
    assert!(!snapshot.preview_within(1, &tight));
    let refused = preview_entry(&snapshot, 1, &tight, &CancellationToken::new());
    assert!(
        matches!(refused, Err(ArchiveError::LimitExceeded(_))),
        "{refused:?}"
    );
}

#[test]
fn a_rar_open_says_how_many_bytes_it_read() {
    let path = fixture("rar50/multifile.rar");
    let length = fs::metadata(&path).unwrap().len();
    let snapshot = open(&path).unwrap();
    let read = snapshot.bytes_read_opening().unwrap();
    assert!(read > 0 && read <= length * 2, "{read} of {length}");
}
