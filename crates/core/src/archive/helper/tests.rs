//! Tests of the libarchive helper (#76): the TAR reading that checks what
//! the program writes, the LHA header reading, the program checks, the run
//! limits, and opening the libarchive LHA fixtures through the program.
//!
//! The tests that run bsdtar skip on a machine without it, unless
//! `ARCFORGE_REQUIRE_BSDTAR` is set, as CI sets it where the program is
//! part of the system.

use std::io::{Cursor, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};

use super::Program;
use super::lha::{self, crc16, members, probe_archive, recognizes};
use super::program::{Version, check, parse_version, program};
use super::tar_data::TarData;
use crate::archive::registry::builtin_registry;
use crate::archive::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, FilenamePolicy, OpenRequest,
    TraversalBudget, TraversalLimits,
};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// A temporary folder of its own, removed afterwards.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "arcforge-helper-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/libarchive-lha")
        .join(name)
}

/// The checked program, or `None` on a machine without one.
fn bsdtar() -> Option<Arc<Program>> {
    match program() {
        Ok(program) => Some(program),
        Err(error) => {
            assert!(
                std::env::var_os("ARCFORGE_REQUIRE_BSDTAR").is_none(),
                "bsdtar is required here: {error}"
            );
            eprintln!("skipped, no usable bsdtar: {error}");
            None
        }
    }
}

fn open(path: &Path) -> Result<ArchiveSnapshot, ArchiveError> {
    let budget = TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let request = OpenRequest::new(&policy, &limits, &budget);
    builtin_registry().open_request(path, &request)
}

fn preview(snapshot: &ArchiveSnapshot, name: &str) -> Vec<u8> {
    let entry = snapshot
        .entries
        .iter()
        .find(|entry| entry.name.shown() == name)
        .unwrap_or_else(|| panic!("{name} is listed"));
    crate::archive::registry::preview_entry(
        snapshot,
        entry.id,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
    .bytes
}

// The TAR the program writes.

fn ustar(name: &[u8], size: u64, kind: u8) -> Vec<u8> {
    let mut header = vec![0u8; 512];
    header[..name.len()].copy_from_slice(name);
    header[100..107].copy_from_slice(b"0000644");
    header[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
    header[136..147].copy_from_slice(b"00000000000");
    header[156] = kind;
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    header[148..156].fill(b' ');
    let sum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    header
}

fn member(name: &[u8], data: &[u8], kind: u8) -> Vec<u8> {
    let mut bytes = ustar(name, data.len() as u64, kind);
    bytes.extend_from_slice(data);
    bytes.resize(bytes.len().next_multiple_of(512), 0);
    bytes
}

/// A PAX record, whose length counts itself.
fn record(key: &str, value: &str) -> String {
    let rest = format!(" {key}={value}\n");
    let mut length = rest.len() + 1;
    while format!("{length}{rest}").len() != length {
        length += 1;
    }
    format!("{length}{rest}")
}

fn archive(members: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = members.concat();
    bytes.extend_from_slice(&[0; 1024]);
    bytes
}

/// Pass `bytes` through a [`TarData`] seven bytes at a time, so that every
/// state meets a block boundary in the middle of a write.
fn read_tar(bytes: &[u8]) -> Result<(Vec<u8>, super::tar_data::Listed), ArchiveError> {
    let mut data = TarData::keeping(Vec::new());
    for chunk in bytes.chunks(7) {
        if let Err(error) = data.write_all(chunk) {
            return Err(ArchiveError::InvalidArchive(error.to_string()));
        }
    }
    data.finish()
}

#[test]
fn the_tar_reading_hashes_regular_files_in_order_and_passes_every_byte() {
    let pax = record("path", "a much longer name/than a header holds.txt");
    let bytes = archive(&[
        member(b"folder/", b"", b'5'),
        member(b"one.txt", b"first file\n", b'0'),
        member(b"link", b"", b'2'),
        member(b"PaxHeader", pax.as_bytes(), b'x'),
        member(b"short", b"second", b'0'),
        member(b"old.txt", b"third", 0),
    ]);
    let (passed, listed) = read_tar(&bytes).unwrap();
    assert_eq!(passed, bytes);
    assert_eq!(listed.members, 5);
    assert_eq!(listed.data, 22);
    assert_eq!(
        listed.digest[..],
        Sha256::digest(b"first file\nsecondthird")[..]
    );
    let names: Vec<&[u8]> = listed.files.iter().map(|(name, _)| &name[..]).collect();
    assert_eq!(
        names,
        [
            &b"one.txt"[..],
            b"a much longer name/than a header holds.txt",
            b"old.txt"
        ]
    );
}

#[test]
fn a_pax_size_record_gives_the_size_of_the_next_member() {
    let pax = record("size", "5");
    let mut file = ustar(b"sized", 0, b'0');
    file.extend_from_slice(b"12345");
    file.resize(1024, 0);
    let bytes = archive(&[member(b"PaxHeader", pax.as_bytes(), b'x'), file]);
    let (_, listed) = read_tar(&bytes).unwrap();
    assert_eq!(listed.data, 5);
    assert_eq!(listed.files, [(b"sized".to_vec(), b"12345".to_vec())]);
}

#[test]
fn the_tar_reading_refuses_what_a_correct_copy_does_not_hold() {
    let good = archive(&[member(b"one.txt", b"data", b'0')]);
    let mut checksum = good.clone();
    checksum[0] ^= 1;
    let truncated = good[..good.len() - 512].to_vec();
    let mut after_end = good.clone();
    after_end.extend_from_slice(&[0; 511]);
    after_end.push(1);
    let unknown = archive(&[member(b"odd", b"", b'Z')]);
    let linked_data = archive(&[member(b"hard", b"data", b'1')]);
    for (case, bytes) in [
        ("checksum", checksum),
        ("truncated", truncated),
        ("after the end", after_end),
        ("unknown type", unknown),
        ("hard link with data", linked_data),
    ] {
        match read_tar(&bytes) {
            Err(ArchiveError::InvalidArchive(_)) => {}
            other => panic!("{case}: {other:?}"),
        }
    }
    // Zero padding after the end marker, as a blocking factor adds, is part
    // of a correct copy.
    let mut padded = good;
    padded.extend_from_slice(&[0; 8192]);
    read_tar(&padded).unwrap();
}

// The LHA headers ArcForge reads itself.

#[test]
fn crc16_is_the_arc_variant_lha_uses() {
    assert_eq!(crc16(b"123456789"), 0xBB3D);
}

#[test]
fn every_fixture_and_the_probe_are_recognized_and_other_formats_are_not() {
    for name in [
        "test_read_format_lha_header0.lzh",
        "test_read_format_lha_header1.lzh",
        "test_read_format_lha_header2.lzh",
        "test_read_format_lha_header3.lzh",
        "test_read_format_lha_lh6.lzh",
        "test_read_format_lha_lh7.lzh",
        "test_read_format_lha_filename_cp932.lzh",
    ] {
        let bytes = std::fs::read(fixture(name)).unwrap();
        assert!(recognizes(&bytes[..64]), "{name}");
    }
    assert!(recognizes(&probe_archive()));
    let mut damaged = probe_archive();
    damaged[1] ^= 1;
    assert!(
        !recognizes(&damaged),
        "a level-0 header checksum is checked"
    );
    assert!(!recognizes(
        b"PK\x03\x04\x14\x00\x00\x00\x08\x00 more than twenty bytes"
    ));
    assert!(!recognizes(&[0; 64]));
}

#[test]
fn member_headers_give_methods_levels_and_compressed_sizes() {
    for (name, level, method, packed) in [
        ("test_read_format_lha_header0.lzh", 0, "lh5", 34),
        ("test_read_format_lha_header1.lzh", 1, "lh5", 34),
        ("test_read_format_lha_header2.lzh", 2, "lh5", 34),
        ("test_read_format_lha_header3.lzh", 3, "lh5", 36),
        ("test_read_format_lha_lh6.lzh", 2, "lh6", 35),
        ("test_read_format_lha_lh7.lzh", 2, "lh7", 35),
    ] {
        let bytes = std::fs::read(fixture(name)).unwrap();
        let found = members(&mut Cursor::new(&bytes), bytes.len() as u64, 100)
            .unwrap_or_else(|| panic!("{name}"));
        let files: Vec<&lha::Member> = found
            .iter()
            .filter(|member| member.codec.is_some())
            .collect();
        assert_eq!(files.len(), 2, "{name}");
        for file in files {
            assert_eq!(file.level, level, "{name}");
            assert_eq!(file.codec.as_deref(), Some(method), "{name}");
            assert_eq!(file.packed, packed, "{name}");
        }
        assert!(
            members(&mut Cursor::new(&bytes), bytes.len() as u64, 1).is_none(),
            "{name}: more members than allowed"
        );
    }
}

#[test]
fn the_probe_archive_is_one_stored_file() {
    let bytes = probe_archive();
    let found = members(&mut Cursor::new(&bytes), bytes.len() as u64, 10).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].codec.as_deref(), Some("lh0"));
    assert_eq!(found[0].packed, lha::PROBE_DATA.len() as u64);
    assert_eq!(found[0].level, 0);
}

// The program checks.

#[test]
fn the_version_comes_from_the_libarchive_part_of_the_banner() {
    assert_eq!(
        parse_version("bsdtar 3.5.3 - libarchive 3.7.4 zlib/1.2.12 liblzma/5.4.3"),
        Some(Version(3, 7, 4))
    );
    assert_eq!(
        parse_version("bsdtar 3.7.2 - libarchive 3.7.2 zlib/1.2.13.1-motley bz2lib/1.0.8"),
        Some(Version(3, 7, 2))
    );
    assert_eq!(
        parse_version("bsdtar 3.8.0dev - libarchive 3.8.0dev"),
        Some(Version(3, 8, 0))
    );
    assert_eq!(parse_version("tar (GNU tar) 1.35"), None);
    assert_eq!(parse_version("bsdtar 3.7.4"), None);
}

#[test]
fn a_missing_program_says_where_it_was_looked_for() {
    let missing = Path::new("/nonexistent/arcforge/bsdtar");
    let reason = check(missing).unwrap_err();
    assert!(reason.contains("not found"), "{reason}");
    assert!(reason.contains("/nonexistent/arcforge/bsdtar"), "{reason}");
}

#[cfg(unix)]
mod programs {
    //! Stand-in programs: shell scripts that answer as a program would.

    use std::os::unix::fs::PermissionsExt as _;
    use std::path::{Path, PathBuf};

    pub fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }
}

#[cfg(unix)]
#[test]
fn a_program_that_is_not_a_recent_working_bsdtar_is_refused() {
    let dir = Folder::new();
    let gnu = programs::script(dir.path(), "gnu", "echo 'tar (GNU tar) 1.35'");
    let old = programs::script(dir.path(), "old", "echo 'bsdtar 3.4.0 - libarchive 3.4.0'");
    // Claims a good version and writes nothing when it converts.
    let hollow = programs::script(
        dir.path(),
        "hollow",
        "if [ \"$1\" = --version ]; then echo 'bsdtar 3.7.4 - libarchive 3.7.4'; else cat >/dev/null; fi",
    );
    let failing = programs::script(dir.path(), "failing", "echo 'usage' >&2; exit 2");
    for (program, expected) in [
        (gnu, "libarchive"),
        (old, "3.5.2 or later"),
        (hollow, "could not turn a small LHA archive"),
        (failing, "is not libarchive's bsdtar"),
    ] {
        let reason = check(&program).unwrap_err();
        assert!(reason.contains(expected), "{}: {reason}", program.display());
    }
}

// Running the program.

#[cfg(unix)]
mod runs {
    use std::ffi::OsStr;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use super::super::run::{Budget, Ended, Input, run};
    use crate::archive::{ArchiveError, CancellationToken};

    fn shell(
        command: &str,
        input: &[u8],
        max_output: u64,
        deadline: Option<Instant>,
        cancel: &CancellationToken,
    ) -> (Result<Ended, ArchiveError>, Vec<u8>, Duration) {
        let started = Instant::now();
        let mut output = Vec::new();
        let result = run(
            Path::new("/bin/sh"),
            &[OsStr::new("-c"), OsStr::new(command)],
            Input::Stream(input),
            &mut output,
            &Budget {
                cancel,
                deadline,
                time_limit: "test time",
                max_input: u64::MAX,
                input_limit: "test input",
                max_output,
                output_limit: "test output",
            },
        );
        (result, output, started.elapsed())
    }

    #[test]
    fn output_and_status_come_back_and_input_reaches_the_program() {
        let (result, output, _) = shell(
            "cat; echo done >&2; exit 3",
            b"through the pipe",
            u64::MAX,
            None,
            &CancellationToken::new(),
        );
        let ended = result.unwrap();
        assert_eq!(output, b"through the pipe");
        assert_eq!(ended.status.code(), Some(3));
        assert_eq!(ended.errors.trim(), "done");
    }

    /// As on Windows, where the program reads the archive from a file.
    #[test]
    fn a_file_is_read_by_the_program_from_its_position() {
        use std::io::{Seek, SeekFrom};
        let path = std::env::temp_dir().join(format!("arcforge-input-{}", std::process::id()));
        std::fs::write(&path, b"skipped, then read").unwrap();
        let mut file = std::fs::File::open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        file.seek(SeekFrom::Start(9)).unwrap();
        let mut output = Vec::new();
        let cancel = CancellationToken::new();
        let ended = run(
            Path::new("/bin/cat"),
            &[],
            Input::<std::io::Empty>::File(file),
            &mut output,
            &Budget {
                cancel: &cancel,
                deadline: None,
                time_limit: "test time",
                max_input: 0,
                input_limit: "test input",
                max_output: u64::MAX,
                output_limit: "test output",
            },
        )
        .unwrap();
        assert!(ended.status.success());
        assert_eq!(output, b"then read");
    }

    #[test]
    fn a_program_that_reads_none_of_a_large_input_still_ends() {
        let (result, _, elapsed) = shell(
            "exit 0",
            &vec![7; 32 << 20],
            u64::MAX,
            None,
            &CancellationToken::new(),
        );
        assert!(result.unwrap().status.success());
        assert!(elapsed < Duration::from_secs(20), "{elapsed:?}");
    }

    #[test]
    fn a_flood_of_output_stops_at_its_limit() {
        let (result, output, elapsed) = shell("yes", b"", 1 << 20, None, &CancellationToken::new());
        assert_eq!(
            result.unwrap_err(),
            ArchiveError::LimitExceeded("test output".into())
        );
        assert!(output.len() <= 1 << 20);
        assert!(elapsed < Duration::from_secs(20), "{elapsed:?}");
    }

    #[test]
    fn a_program_that_hangs_ends_at_the_deadline() {
        let (result, _, elapsed) = shell(
            "sleep 60",
            b"",
            u64::MAX,
            Some(Instant::now() + Duration::from_millis(300)),
            &CancellationToken::new(),
        );
        assert_eq!(
            result.unwrap_err(),
            ArchiveError::LimitExceeded("test time".into())
        );
        assert!(elapsed < Duration::from_secs(20), "{elapsed:?}");
    }

    #[test]
    fn cancelling_ends_the_program() {
        let cancel = CancellationToken::new();
        let later = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            later.cancel();
        });
        let (result, _, elapsed) = shell("sleep 60", b"", u64::MAX, None, &cancel);
        assert_eq!(result.unwrap_err(), ArchiveError::Cancelled);
        assert!(elapsed < Duration::from_secs(20), "{elapsed:?}");
    }

    #[test]
    fn a_child_left_holding_the_output_is_an_error_and_is_ended() {
        let dir = super::Folder::new();
        let marker = dir.path().join("still running");
        // The child writes the marker only if it outlives the run by
        // several seconds.
        let command = format!("(sleep 3; touch '{}') & exit 0", marker.display());
        let (result, _, elapsed) = shell(&command, b"", u64::MAX, None, &CancellationToken::new());
        assert!(matches!(result, Err(ArchiveError::Io(_))), "{result:?}");
        assert!(elapsed < Duration::from_secs(3), "{elapsed:?}");
        std::thread::sleep(Duration::from_secs(4));
        assert!(!marker.exists(), "the child was ended with the run");
    }

    /// A process the program left that keeps writing to its output cannot
    /// hold a run that has no deadline: past what may still be on its way
    /// when the program ended, the run fails and ends it.
    #[test]
    fn a_child_left_writing_to_the_output_is_an_error_and_is_ended() {
        let (result, _, elapsed) = shell(
            "yes & exit 0",
            b"",
            u64::MAX,
            None,
            &CancellationToken::new(),
        );
        assert!(matches!(result, Err(ArchiveError::Io(_))), "{result:?}");
        assert!(elapsed < Duration::from_secs(20), "{elapsed:?}");
    }

    /// A process the program left with its output closed ends with a run
    /// that succeeds, too: the program is reaped only after its group was
    /// ended, so no signal reaches a process that took its ID.
    #[test]
    fn a_child_left_without_the_output_is_ended_when_the_run_succeeds() {
        let dir = super::Folder::new();
        let marker = dir.path().join("still running");
        let command = format!(
            "(sleep 3; touch '{}') </dev/null >/dev/null 2>&1 & exit 0",
            marker.display()
        );
        let (result, _, elapsed) = shell(&command, b"", u64::MAX, None, &CancellationToken::new());
        assert_eq!(result.unwrap().status.code(), Some(0));
        assert!(elapsed < Duration::from_secs(3), "{elapsed:?}");
        std::thread::sleep(Duration::from_secs(4));
        assert!(!marker.exists(), "the child was ended with the run");
    }

    /// The program's input is a stream socket: a write after the program
    /// stopped reading fails with EPIPE and raises no SIGPIPE, which would
    /// end a C program that loads libarcforge (#397).
    #[test]
    fn writing_to_a_program_that_stopped_reading_raises_no_signal() {
        use std::io::Write;
        let (theirs, ours) = super::super::run::input_channel().unwrap();
        let ours = ours.unwrap();
        #[cfg(target_vendor = "apple")]
        assert!(rustix::net::sockopt::socket_nosigpipe(&ours).unwrap());
        drop(theirs);
        let error = (&ours).write_all(&vec![0; 1 << 20]).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe, "{error}");
    }
}

// Opening through the program.

#[test]
fn the_libarchive_fixtures_open_with_their_names_sizes_and_data() {
    if bsdtar().is_none() {
        return;
    }
    for name in [
        "test_read_format_lha_header0.lzh",
        "test_read_format_lha_header1.lzh",
        "test_read_format_lha_header2.lzh",
        "test_read_format_lha_lh6.lzh",
        "test_read_format_lha_lh7.lzh",
    ] {
        let snapshot = open(&fixture(name)).unwrap_or_else(|error| panic!("{name}: {error}"));
        let listed: Vec<(String, u64)> = snapshot
            .entries
            .iter()
            .map(|entry| (entry.name.shown(), entry.size))
            .collect();
        assert_eq!(
            listed,
            [
                ("dir/".to_owned(), 0),
                ("dir2/".to_owned(), 0),
                ("dir2/symlink1".to_owned(), 0),
                ("dir2/symlink2".to_owned(), 0),
                ("file1".to_owned(), 60),
                ("file2".to_owned(), 78),
            ],
            "{name}"
        );
        assert_eq!(snapshot.capabilities.provider, super::PROVIDER, "{name}");
        assert!(snapshot.capabilities.read_only.is_some(), "{name}");
        assert_eq!(
            preview(&snapshot, "file1"),
            b"                          file 1 contents\nhello\nhello\nhello\n",
            "{name}"
        );
        assert_eq!(preview(&snapshot, "file2").len(), 78, "{name}");
    }
}

#[test]
fn names_from_a_windows_made_archive_are_read_as_code_page_932() {
    if bsdtar().is_none() {
        return;
    }
    let opened = open(&fixture("test_read_format_lha_filename_cp932.lzh"));
    let snapshot = match opened {
        // tar.exe cannot give these names unless the system code page has
        // them, and version 3.8.9 crashes on them.
        Err(error) if cfg!(windows) => {
            assert!(
                matches!(&error, ArchiveError::Unsupported(reason) if reason.contains("code page")),
                "{error:?}"
            );
            return;
        }
        opened => opened.unwrap(),
    };
    let names: Vec<String> = snapshot
        .entries
        .iter()
        .map(|entry| entry.name.shown())
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    if cfg!(windows) {
        // Windows' tar.exe converts names through the system code page.
        assert_eq!(names.len(), 2);
    } else {
        assert_eq!(names, ["漢字.txt", "表.txt"]);
    }
    assert!(
        snapshot
            .entries
            .iter()
            .all(|entry| entry.container.codec.as_deref() == Some("lh0"))
    );
}

#[test]
fn a_damaged_archive_does_not_open() {
    if bsdtar().is_none() {
        return;
    }
    let good = std::fs::read(fixture("test_read_format_lha_lh6.lzh")).unwrap();
    let dir = Folder::new();
    // A byte of the last member's compressed data, which converting alone
    // passes silently: only extracting checks the CRC-16.
    let mut data = good.clone();
    let at = data.len() - 6;
    data[at] ^= 0x10;
    let mut truncated = good.clone();
    truncated.truncate(300);
    let mut header = good;
    header[30] ^= 0x01;
    for (case, bytes) in [("data", data), ("truncated", truncated), ("header", header)] {
        let path = dir.path().join(format!("{case}.lzh"));
        std::fs::write(&path, bytes).unwrap();
        match open(&path) {
            Err(ArchiveError::InvalidArchive(reason)) => {
                assert!(reason.contains("libarchive"), "{case}: {reason}");
            }
            other => panic!("{case}: {other:?}"),
        }
    }
}

#[test]
fn info_shows_the_archive_and_not_the_copy() {
    let Some(program) = bsdtar() else { return };
    let snapshot = open(&fixture("test_read_format_lha_header1.lzh")).unwrap();
    let details = snapshot.session.metadata_properties(None).format_details;
    let read_with = format!(
        "libarchive {}, through {}",
        program.libarchive,
        program.path.display()
    );
    let shown: Vec<(&str, &str)> = details
        .iter()
        .map(|detail| (detail.label, detail.value.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            ("Read with", read_with.as_str()),
            ("Header levels", "1"),
            ("Methods", "-lh5-"),
            (
                "Checked",
                "Every member's CRC-16, by libarchive when the archive opened"
            ),
        ]
    );
    let file = snapshot
        .entries
        .iter()
        .find(|entry| entry.name.shown() == "file1")
        .unwrap();
    let labels: Vec<&str> = snapshot
        .session
        .metadata_properties(Some(file.id))
        .format_details
        .iter()
        .map(|detail| detail.label)
        .collect();
    assert!(labels.contains(&"Mode"), "{labels:?}");
    for copy_fact in ["Header", "Header offset", "Name stored in"] {
        assert!(!labels.contains(&copy_fact), "{labels:?}");
    }
    assert_eq!(file.container.codec.as_deref(), Some("lh5"));
    assert_eq!(file.container.packed_size, Some(34));
    let length = std::fs::metadata(fixture("test_read_format_lha_header1.lzh"))
        .unwrap()
        .len();
    assert_eq!(snapshot.compressed_size, length);
}

/// A store edition runs only the system's own bsdtar: the variable that
/// names another is ignored there, and honored elsewhere.
#[test]
fn a_sandboxed_edition_runs_only_the_system_bsdtar() {
    use std::ffi::OsString;
    let elsewhere = std::env::temp_dir().join("bsdtar");
    let named = || Some(OsString::from(elsewhere.as_os_str()));
    let usual = super::program::chosen_path(None, false).unwrap();
    assert_eq!(super::program::chosen_path(named(), true).unwrap(), usual);
    assert_eq!(
        super::program::chosen_path(named(), false).unwrap(),
        elsewhere
    );
    assert!(super::program::chosen_path(Some("bsdtar".into()), false).is_err());
    assert_eq!(
        super::program::chosen_path(Some("bsdtar".into()), true).unwrap(),
        usual
    );
}

/// A preview writes no private copy and runs no other program: it says
/// where an LHA archive opens instead, and the preview hosts leave LHA out.
#[test]
fn a_preview_refuses_lha_and_names_the_application() {
    let error = crate::archive::registry::open_archive_for_preview(
        &fixture("test_read_format_lha_lh6.lzh"),
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap_err();
    match error {
        ArchiveError::Unsupported(reason) => {
            assert!(reason.contains("open it in ArcForge"), "{reason}");
        }
        other => panic!("{other:?}"),
    }
    let record = crate::archive::support::format_record("lha").unwrap();
    assert!(!crate::archive::support::read_by_preview_hosts(record));
    let zip = crate::archive::support::format_record("zip").unwrap();
    assert!(crate::archive::support::read_by_preview_hosts(zip));
}

/// The alert and the CLI say what is missing in sentences, without the
/// provider's ID or a doubled period.
#[test]
fn an_unavailable_helper_reads_as_sentences() {
    let failure = crate::archive::diagnosis::OpenFailure::ProviderUnavailable {
        provider: "libarchive-helper".into(),
        reason: "libarchive's bsdtar was not found at /x. Install it.".into(),
    };
    let message = failure.explanation();
    assert_eq!(
        message,
        "libarchive's bsdtar was not found at /x. Install it. The file itself was not judged."
    );
    assert_eq!(
        crate::archive::diagnosis::sentence("/x is not a file"),
        "/x is not a file."
    );
}
