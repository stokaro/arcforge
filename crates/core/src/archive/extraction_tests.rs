use super::*;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::archive::{
    ArchiveLimits, FilenameChoice, FilenameEncoding, FilenamePolicy, open_archive,
};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// A USTAR archive of regular files, each name at most 100 bytes.
fn tar_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (name, data) in files {
        let mut header = [0_u8; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[100..108].copy_from_slice(b"0000644\0");
        header[108..116].copy_from_slice(b"0000000\0");
        header[116..124].copy_from_slice(b"0000000\0");
        header[124..136].copy_from_slice(format!("{:011o}\0", data.len()).as_bytes());
        header[136..148].copy_from_slice(b"14000000000\0");
        header[156] = b'0';
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        // The checksum counts its own field as spaces.
        header[148..156].fill(b' ');
        let sum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        bytes.extend_from_slice(&header);
        bytes.extend_from_slice(data);
        bytes.resize(bytes.len().next_multiple_of(512), 0);
    }
    bytes.resize(bytes.len() + 1024, 0);
    bytes
}

struct Fixture(PathBuf);

impl Fixture {
    fn new(entries: &[Entry<'_>]) -> Self {
        let fixture = Self::empty();
        fs::write(fixture.0.join("source.zip"), zip_bytes(entries)).unwrap();
        fixture
    }
    /// A fixture whose archive is a USTAR file of regular `files`, written
    /// byte by byte so that it does not depend on the TAR writer.
    fn tar(files: &[(&str, &[u8])]) -> Self {
        let fixture = Self::empty();
        fs::write(fixture.0.join("source.tar"), tar_bytes(files)).unwrap();
        fixture
    }
    fn empty() -> Self {
        let directory = std::env::temp_dir().join(format!(
            "arcforge-extraction-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&directory).unwrap();
        Self(directory)
    }
    fn archive(&self) -> PathBuf {
        let tar = self.0.join("source.tar");
        if tar.exists() {
            tar
        } else {
            self.0.join("source.zip")
        }
    }
    fn output(&self) -> PathBuf {
        self.0.join("output")
    }
    fn snapshot(&self) -> ArchiveSnapshot {
        open_archive(
            &self.archive(),
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap()
    }
    fn extract(&self, selection: ExtractionSelection) -> Result<ExtractionReport, ArchiveError> {
        extract_archive(
            &self.snapshot(),
            &selection,
            &self.output(),
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
fn inventory_view_revision(snapshot: &ArchiveSnapshot) -> String {
    let mut json = Vec::new();
    super::super::write_archive_inventory(
        snapshot,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
        &mut json,
    )
    .unwrap();
    let inventory: serde_json::Value = serde_json::from_slice(&json).unwrap();
    inventory["view_revision"].as_str().unwrap().to_owned()
}

struct Entry<'a> {
    name: &'a [u8],
    data: &'a [u8],
    flags: u16,
    mode: u32,
    bad_crc: bool,
    /// MS-DOS time and date fields.
    dos: [u16; 2],
    /// Extra fields, written to the local and central headers.
    extra: Vec<u8>,
}
impl<'a> Entry<'a> {
    fn file(name: &'a str, data: &'a [u8]) -> Self {
        Self {
            name: name.as_bytes(),
            data,
            flags: 0x800,
            mode: 0o100644,
            bad_crc: false,
            dos: [0, 0],
            extra: Vec::new(),
        }
    }
    fn directory(name: &'a str) -> Self {
        Self {
            name: name.as_bytes(),
            data: b"",
            flags: 0x800,
            mode: 0o40755,
            bad_crc: false,
            dos: [0, 0],
            extra: Vec::new(),
        }
    }
}

fn zip_bytes(entries: &[Entry<'_>]) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut central = Vec::new();
    for entry in entries {
        let offset = bytes.len() as u32;
        let crc = crc32fast::hash(entry.data) ^ u32::from(entry.bad_crc);
        bytes.extend_from_slice(&0x04034b50_u32.to_le_bytes());
        for word in [20, entry.flags, 0, entry.dos[0], entry.dos[1]] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        for word in [crc, entry.data.len() as u32, entry.data.len() as u32] {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        bytes.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
        bytes.extend_from_slice(&(entry.extra.len() as u16).to_le_bytes());
        bytes.extend_from_slice(entry.name);
        bytes.extend_from_slice(&entry.extra);
        bytes.extend_from_slice(entry.data);
        central.extend_from_slice(&0x02014b50_u32.to_le_bytes());
        for word in [0x0314, 20, entry.flags, 0, entry.dos[0], entry.dos[1]] {
            central.extend_from_slice(&word.to_le_bytes());
        }
        for word in [crc, entry.data.len() as u32, entry.data.len() as u32] {
            central.extend_from_slice(&word.to_le_bytes());
        }
        for word in [entry.name.len() as u16, entry.extra.len() as u16, 0, 0, 0] {
            central.extend_from_slice(&word.to_le_bytes());
        }
        central.extend_from_slice(&(entry.mode << 16).to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(entry.name);
        central.extend_from_slice(&entry.extra);
    }
    let offset = bytes.len() as u32;
    let size = central.len() as u32;
    bytes.extend_from_slice(&central);
    bytes.extend_from_slice(&0x06054b50_u32.to_le_bytes());
    for word in [0u16, 0, entries.len() as u16, entries.len() as u16] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes.extend_from_slice(&size.to_le_bytes());
    bytes.extend_from_slice(&offset.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes
}

#[test]
fn entry_export_publication_cannot_overwrite_a_late_destination() {
    let fixture = Fixture::new(&[Entry::file("file", b"bytes")]);
    let target = DestinationParent::open_file(&fixture.output(), "new file").unwrap();
    let homes = StageHomes::new(&target.parent_path);
    let (stage, mut file) =
        ReplacementStage::new(&target.parent, &target.parent_path, &homes, (true, 0o600)).unwrap();
    io::Write::write_all(&mut file, b"bytes").unwrap();
    file.sync_all().unwrap();
    fs::write(&target.path, b"concurrent writer").unwrap();

    let (directory, leaf) = stage.location(&target.parent);
    let error = publish_export(&target, directory, leaf, &file).unwrap_err();
    assert!(
        matches!(error, ArchiveError::DestinationExists(_)),
        "{error:?}"
    );
    let mut warnings = Vec::new();
    finish_replacement_stage(&stage, &target.parent, &file, true, &mut warnings);
    drop(file);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(fs::read(&target.path).unwrap(), b"concurrent writer");
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 2);
}

#[test]
fn all_and_selected_extraction_preserve_payloads_and_source_bytes() {
    for selection in [
        ExtractionSelection::All,
        ExtractionSelection::Entries(vec![1]),
    ] {
        let fixture = Fixture::new(&[
            Entry::file("hello.txt", b"hello"),
            Entry::file("folder/Привет.txt", "Привет\n".as_bytes()),
        ]);
        let source = fs::read(fixture.archive()).unwrap();
        let report = fixture.extract(selection.clone()).unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed);
        assert!(report.error.is_none() && report.incomplete.is_none());
        assert_eq!(
            fs::read(fixture.output().join("folder/Привет.txt")).unwrap(),
            "Привет\n".as_bytes()
        );
        assert_eq!(
            fixture.output().join("hello.txt").exists(),
            selection == ExtractionSelection::All
        );
        assert_eq!(fs::read(fixture.archive()).unwrap(), source);
        assert_eq!(report.directories_created, 1);
    }
}

#[test]
fn independent_deflate_fixture_extracts_both_complete_files() {
    let fixture = Fixture::new(&[]);
    let hex: String = include_str!("../../../../tests/fixtures/python-zipfile.hex")
        .split_whitespace()
        .collect();
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    fs::write(fixture.archive(), &bytes).unwrap();
    let report = fixture.extract(ExtractionSelection::All).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(report.completed_entries, [0, 1]);
    assert_eq!(report.bytes_written, 44);
    assert_eq!(
        fs::read(fixture.output().join("hello.txt")).unwrap(),
        b"Hello from ArcForge.\n"
    );
    assert_eq!(
        fs::read(fixture.output().join("folder/Привет.txt")).unwrap(),
        "Привет из ZIP.\n".as_bytes()
    );
    assert_eq!(fs::read(fixture.archive()).unwrap(), bytes);
}

#[test]
fn selecting_a_directory_expands_descendants_by_stable_entry_id() {
    let fixture = Fixture::new(&[
        Entry::directory("folder/"),
        Entry::file("folder/a", b"a"),
        Entry::file("folder/nested/b", b"b"),
        Entry::file("other", b"x"),
    ]);
    let report = fixture
        .extract(ExtractionSelection::Entries(vec![0, 1, 0]))
        .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(report.completed_entries, [0, 1, 2]);
    assert!(!fixture.output().join("other").exists());
    assert_eq!(
        fs::read(fixture.output().join("folder/nested/b")).unwrap(),
        b"b"
    );
}

#[test]
fn unsafe_paths_are_rejected_before_destination_creation() {
    for name in [
        "../outside",
        "/absolute",
        "C:/drive",
        "folder//file",
        "folder/../file",
        "a\0b",
    ] {
        let fixture = Fixture::new(&[Entry::file(name, b"data")]);
        let result = extract_archive_with(
            &fixture.snapshot(),
            &ExtractionSelection::All,
            &fixture.output(),
            &ExtractionOptions {
                names: NameChoice::Stop,
                ..ExtractionOptions::default()
            },
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        );
        assert!(
            matches!(result, Err(ArchiveError::UnsafeEntryPath { .. })),
            "{name:?}: {result:?}"
        );
        assert!(!fixture.output().exists(), "{name:?}");
    }
}

/// Names that Windows cannot hold are ordinary on macOS and Linux, and get
/// another name on Windows.
#[test]
fn a_name_that_only_windows_refuses_is_written_as_it_is_elsewhere() {
    for (name, on_windows) in [
        ("nul.txt", "nul_.txt"),
        ("CON .txt", "CON _.txt"),
        ("COM¹", "COM¹_"),
        ("COM0", "COM0_"),
        ("COM0.txt", "COM0_.txt"),
        ("LPT0", "LPT0_"),
        ("con\u{2003}.txt", "con\u{2003}_.txt"),
        ("COM0\u{a0}", "COM0\u{a0}_"),
        ("lpt9.txt", "lpt9_.txt"),
        ("file:stream", "file_stream"),
        ("folder./file", "folder_/file"),
        ("file ", "file_"),
        ("a\nb", "a_b"),
        ("Icon\r", "Icon_"),
        ("a?b", "a_b"),
        ("dev-disk\\x2duuid.mount", "dev-disk_x2duuid.mount"),
        // A path to another computer there. Its name is one file, without a
        // backslash, below the destination.
        ("\\\\server\\share", "__server_share"),
    ] {
        let fixture = Fixture::new(&[Entry::file(name, b"data")]);
        let result = fixture.extract(ExtractionSelection::All);
        let written = if cfg!(windows) { on_windows } else { name };
        let report = result.unwrap();
        let changed: usize = cfg!(windows).into();
        assert_eq!(report.changed_names.len(), changed, "{name:?}");
        let output = fixture.output().join(written);
        assert_eq!(fs::read(output).unwrap(), b"data", "{name:?}");
    }
}

/// The list of a large archive takes much memory. An extraction copies it only
/// for paths that it changes, and without what it does not read.
#[test]
fn the_list_is_copied_only_for_paths_that_change() {
    let fixture = Fixture::new(&[
        Entry::file("/etc/hosts", b"one"),
        Entry::file("plain.txt", b"two"),
    ]);
    let snapshot = fixture.snapshot();
    let below = |ids: &[EntryId], names| {
        let selection = ExtractionSelection::ExactEntries(ids.to_vec());
        Below::of(&snapshot, &selection, names)
    };
    // As a drag of the second item asks for.
    for shared in [
        below(&[1], NameChoice::Change),
        below(&[0, 1], NameChoice::Stop),
    ] {
        assert!(matches!(shared.snapshot, Cow::Borrowed(_)));
        assert!(shared.changed.is_empty());
    }
    let changed = below(&[0, 1], NameChoice::Change);
    assert_eq!(changed.changed, HashSet::from([0]));
    for (entry, name) in changed
        .snapshot
        .entries
        .iter()
        .zip(["etc/hosts", "plain.txt"])
    {
        assert_eq!(entry.name.display, name);
        assert!(entry.raw_name_hex.is_empty() && entry.warnings.is_empty());
    }
    assert!(!snapshot.entries[0].raw_name_hex.is_empty());
}

/// ZIP requires `/`, but some programs on Windows write a backslash, as .NET
/// did before 4.6.1.
#[test]
fn a_backslash_in_a_zip_from_windows_separates_folders_on_every_system() {
    let extract = |name| {
        let fixture = Fixture::new(&[Entry::file(name, b"data")]);
        let mut bytes = fs::read(fixture.archive()).unwrap();
        let central = bytes.windows(4).position(|at| at == b"PK\x01\x02").unwrap();
        // The system in "version made by": 0 is MS-DOS, which Windows uses.
        assert_eq!(bytes[central + 5], 3);
        bytes[central + 5] = 0;
        fs::write(fixture.archive(), bytes).unwrap();
        let result = fixture.extract(ExtractionSelection::All);
        (fixture, result)
    };
    let (fixture, result) = extract("folder\\file");
    result.unwrap();
    assert_eq!(
        fs::read(fixture.output().join("folder").join("file")).unwrap(),
        b"data"
    );
    let (fixture, result) = extract("\\\\server\\share");
    assert_eq!(result.unwrap().relative_paths, 1);
    assert_eq!(
        fs::read(fixture.output().join("server").join("share")).unwrap(),
        b"data"
    );
}

#[test]
fn every_ascii_collision_key_matches_unicode_normalization_and_folding() {
    let ascii: String = (0_u8..=127).map(char::from).collect();
    let unicode_key: String = ascii.nfd().default_case_fold().nfd().collect();
    assert_eq!(portable_collision_key(&ascii), unicode_key);
}

#[test]
fn duplicate_case_unicode_and_prefix_collisions_fail_before_writes_with_stop() {
    // The last two are the names that are one file, or not, on this volume.
    for (a, b, first, second) in [
        ("file", "file", "file", "file"),
        ("file", "FILE", "file", "FILE"),
        ("é.txt", "e\u{301}.txt", "é.txt", "e\u{301}.txt"),
        ("straße", "STRASSE", "straße", "STRASSE"),
        ("Folder/a", "folder/b", "Folder", "folder"),
        ("a", "a/b", "a", "a"),
    ] {
        let fixture = Fixture::new(&[Entry::file(a, b"one"), Entry::file(b, b"two")]);
        let result = extract_archive_with(
            &fixture.snapshot(),
            &ExtractionSelection::All,
            &fixture.output(),
            &ExtractionOptions {
                names: NameChoice::Stop,
                ..ExtractionOptions::default()
            },
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        );
        if !one_file(&fixture.0, first, second) {
            result.unwrap();
            assert_eq!(fs::read(fixture.output().join(a)).unwrap(), b"one");
            assert_eq!(fs::read(fixture.output().join(b)).unwrap(), b"two");
            continue;
        }
        assert!(
            matches!(result, Err(ArchiveError::PathCollision { .. })),
            "{a:?}/{b:?}: {result:?}"
        );
        assert!(!fixture.output().exists());
    }
}

#[test]
fn names_that_must_not_change_require_an_explicit_choice_before_writing_paths() {
    let fixture = Fixture::new(&[Entry {
        name: b"\xe0.txt",
        flags: 0,
        ..Entry::file("", b"legacy")
    }]);
    assert!(matches!(fixture.extract_with(&ExtractionOptions {
            names: NameChoice::Stop,
            ..ExtractionOptions::default()
        }), Err(ArchiveError::FilenameEncodingRequired(ids)) if ids == [0]));
    assert!(!fixture.output().exists());
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::Cp866),
            recovery: false,
            representation: None,
        },
        ..Default::default()
    };
    let snapshot = open_archive(
        &fixture.archive(),
        &policy,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &fixture.output(),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(fs::read(fixture.output().join("р.txt")).unwrap(), b"legacy");
}

#[test]
fn links_special_files_and_existing_destinations_are_never_overwritten() {
    // A FIFO or a device is never created; it is reported as skipped.
    for mode in [0o010600, 0o020600] {
        let fixture = Fixture::new(&[
            Entry {
                mode,
                ..Entry::file("device", b"")
            },
            Entry::file("file", b"kept"),
        ]);
        let report = fixture.extract(ExtractionSelection::All).unwrap();
        assert_eq!(
            report.skipped,
            [SkippedOutput {
                entry_id: Some(0),
                path: "device".into(),
                reason: SkipReason::SpecialFile,
            }]
        );
        assert!(fs::symlink_metadata(fixture.output().join("device")).is_err());
        assert_eq!(fs::read(fixture.output().join("file")).unwrap(), b"kept");
    }
    // So is an entry of a type that nothing is known about.
    let fixture = Fixture::new(&[Entry {
        mode: 0o170600,
        ..Entry::file("odd", b"x")
    }]);
    let report = fixture.extract(ExtractionSelection::All).unwrap();
    assert_eq!(report.skipped[0].reason, SkipReason::UnknownType);
    assert!(!report.is_complete() && !report.wrote_something());
    // A link out of the destination is refused for itself, and nothing is
    // written in its place.
    let fixture = Fixture::new(&[
        Entry {
            mode: 0o120777,
            ..Entry::file("link", b"../outside")
        },
        Entry::file("file", b"kept"),
    ]);
    let report = fixture.extract(ExtractionSelection::All).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    assert!(fs::symlink_metadata(fixture.output().join("link")).is_err());
    assert_eq!(fs::read(fixture.output().join("file")).unwrap(), b"kept");
    assert_eq!(
        report.skipped,
        [SkippedOutput {
            entry_id: Some(0),
            path: "link".into(),
            reason: SkipReason::LinkTargetOutside,
        }]
    );
    assert_eq!(report.links_created, 0);
    assert!(report.warnings[0].contains("outside the destination"));
    assert!(!fixture.0.join("outside").exists());

    // An entry below a link gets a folder of its own, also where the disk
    // takes the two names for one.
    let fixture = Fixture::new(&[
        Entry {
            mode: 0o120777,
            ..Entry::file("link", b".")
        },
        Entry::file("LINK/file", b"through"),
    ]);
    fixture.extract(ExtractionSelection::All).unwrap();
    let name = if one_file(&fixture.0, "link", "LINK") {
        "LINK (1)"
    } else {
        "LINK"
    };
    let folder = fixture.output().join(name);
    assert!(fs::symlink_metadata(&folder).unwrap().is_dir());
    assert_eq!(fs::read(folder.join("file")).unwrap(), b"through");
    assert!(!fixture.output().join("file").exists());
    for directory in [false, true] {
        let fixture = Fixture::new(&[Entry::file("file", b"new")]);
        if directory {
            fs::create_dir(fixture.output()).unwrap();
            fs::write(fixture.output().join("sentinel"), b"keep").unwrap();
        } else {
            fs::write(fixture.output(), b"keep").unwrap();
        }
        assert!(matches!(
            fixture.extract(ExtractionSelection::All),
            Err(ArchiveError::DestinationExists(_))
        ));
        let sentinel = if directory {
            fixture.output().join("sentinel")
        } else {
            fixture.output()
        };
        assert_eq!(fs::read(sentinel).unwrap(), b"keep");
    }
}

#[cfg(unix)]
#[test]
fn zip_links_follow_the_same_rules_as_rar_links() {
    let link = |name, target| Entry {
        mode: 0o120777,
        ..Entry::file(name, target)
    };
    let fixture = Fixture::new(&[
        link("top", b"dir/link"),
        Entry::file("dir/file.txt", b"zip"),
        link("dir/link", b"file.txt"),
        link("dir/up", b"../dir/file.txt"),
        link("dir/around", b"link/../../x"),
        link("dir/text", b"\xff\xfe"),
    ]);
    let report = fixture.extract(ExtractionSelection::All).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    let output = fixture.output();
    let target = |path: &str| fs::read_link(output.join(path)).unwrap();
    assert_eq!(target("top"), Path::new("dir/link"));
    assert_eq!(target("dir/link"), Path::new("file.txt"));
    assert_eq!(target("dir/up"), Path::new("../dir/file.txt"));
    assert_eq!(fs::read(output.join("top")).unwrap(), b"zip");
    let skipped: Vec<_> = report
        .skipped
        .iter()
        .map(|skipped| (skipped.path.as_str(), skipped.reason))
        .collect();
    assert_eq!(
        skipped,
        [
            ("dir/around", SkipReason::LinkTargetUnsupported),
            ("dir/text", SkipReason::LinkTargetUnsupported),
        ]
    );
    assert!(fs::symlink_metadata(output.join("dir/around")).is_err());
    assert_eq!((report.files_written, report.links_created), (1, 3));
    // The targets were read and checked, and count as no file's bytes.
    assert!(report.crc32_verified);
    assert_eq!(report.bytes_written, 3);
}

#[test]
fn limits_invalid_selection_and_precancel_create_no_destination() {
    let fixture = Fixture::new(&[Entry::file("nested/file", b"contents")]);
    let snapshot = fixture.snapshot();
    let mut limits = ExtractionLimits::default();
    limits.stream.max_total_bytes = 2;
    assert!(matches!(
        extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &fixture.output(),
            &limits,
            &CancellationToken::new(),
            &mut |_| {}
        ),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert!(matches!(
        fixture.extract(ExtractionSelection::Entries(vec![9])),
        Err(ArchiveError::EntryNotFound(9))
    ));
    let token = CancellationToken::new();
    token.cancel();
    assert_eq!(
        extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &fixture.output(),
            &ExtractionLimits::default(),
            &token,
            &mut |_| {}
        )
        .unwrap_err(),
        ArchiveError::Cancelled
    );
    assert!(!fixture.output().exists());
}

#[test]
fn path_and_plan_budgets_are_enforced_before_destination_creation() {
    let fixture = Fixture::new(&[Entry::file("one/two/file", b"data")]);
    let snapshot = fixture.snapshot();
    for limits in [
        ExtractionLimits {
            max_plan_bytes: 4,
            ..Default::default()
        },
        ExtractionLimits {
            max_output_paths: 2,
            ..Default::default()
        },
    ] {
        assert!(
            extract_archive(
                &snapshot,
                &ExtractionSelection::All,
                &fixture.output(),
                &limits,
                &CancellationToken::new(),
                &mut |_| {}
            )
            .is_err()
        );
        assert!(!fixture.output().exists());
    }
}

#[cfg(unix)]
#[test]
fn existing_destination_symlink_is_not_followed_or_replaced() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new(&[Entry::file("file", b"new")]);
    let outside = fixture.0.join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("sentinel"), b"keep").unwrap();
    symlink(&outside, fixture.output()).unwrap();
    assert!(matches!(
        fixture.extract(ExtractionSelection::All),
        Err(ArchiveError::DestinationExists(_))
    ));
    assert_eq!(fs::read(outside.join("sentinel")).unwrap(), b"keep");
    assert!(!outside.join("file").exists());
    assert!(
        fs::symlink_metadata(fixture.output())
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[test]
fn a_file_with_a_wrong_crc_is_left_out_and_the_others_are_kept() {
    let fixture = Fixture::new(&[
        Entry::file("good", b"good"),
        Entry {
            bad_crc: true,
            ..Entry::file("broken", b"broken")
        },
        Entry::file("later", b"later"),
    ]);
    let source = fs::read(fixture.archive()).unwrap();
    let report = fixture.extract(ExtractionSelection::All).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!((report.files_written, report.unread()), (2, 1));
    assert_eq!(report.bytes_written, 9);
    assert!(report.incomplete.is_none());
    assert!(matches!(
        report.damage.as_deref(),
        Some(ArchiveError::InvalidArchive(_))
    ));
    assert_eq!(fs::read(fixture.output().join("good")).unwrap(), b"good");
    assert_eq!(fs::read(fixture.output().join("later")).unwrap(), b"later");
    assert!(!fixture.output().join("broken").exists());
    assert_eq!(fs::read(fixture.archive()).unwrap(), source);
}

#[test]
fn cancellation_during_streaming_reports_actual_partial_bytes() {
    let contents = vec![b'x'; 100_000];
    let fixture = Fixture::new(&[
        Entry::file("large", &contents),
        Entry::file("later", b"later"),
    ]);
    let token = CancellationToken::new();
    let report = extract_archive(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &ExtractionLimits::default(),
        &token,
        &mut |value| {
            if value.bytes_written > 0 {
                token.cancel();
            }
        },
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Cancelled);
    assert_eq!(report.error, Some(ArchiveError::Cancelled));
    assert!(report.completed_entries.is_empty());
    let partial = report.incomplete.unwrap();
    assert!(partial.bytes_written > 0 && partial.bytes_written < contents.len() as u64);
    assert_eq!(
        fs::metadata(fixture.output().join("large")).unwrap().len(),
        partial.bytes_written
    );
    assert!(!fixture.output().join("later").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_checking_a_large_extraction_can_stop_on_a_measured_count_before_writing() {
    let names = (0..1025)
        .map(|i| format!("Survey/{i}.txt"))
        .collect::<Vec<_>>();
    let entries = names
        .iter()
        .map(|name| Entry::file(name, b"data"))
        .collect::<Vec<_>>();
    let fixture = Fixture::new(&entries);
    let bytes = fs::read(fixture.archive()).unwrap();
    let snapshot = fixture.snapshot();
    let options = ExtractionOptions {
        list_outputs: true,
        ..ExtractionOptions::default()
    };
    for point in [ReviewPoint::Always, ReviewPoint::OnConflicts] {
        let cancel = CancellationToken::new();
        let mut measured = false;
        let result = extract_archive_reviewed(
            &snapshot,
            &ExtractionSelection::All,
            &fixture.output(),
            &options,
            &ExtractionLimits::default(),
            &cancel,
            &mut |sample| {
                assert_eq!(sample.phase, ExtractionPhase::Checking);
                assert_eq!(sample.total_entries, 0);
                assert_eq!((sample.bytes_written, sample.total_bytes), (0, 0));
                assert!(sample.current_entry.is_none());
                if sample.completed_entries > 0 {
                    assert!(sample.completed_entries < entries.len() as u64);
                    measured = true;
                    cancel.cancel();
                }
            },
            point,
            &mut |_| panic!("a canceled check cannot offer an output review"),
            None,
        );
        assert!(measured, "no count before the full plan");
        assert!(matches!(result, Err(ArchiveError::Cancelled)));
        assert!(!fixture.output().exists());
        assert_eq!(fs::read(fixture.archive()).unwrap(), bytes);
    }
    let mut counts = Vec::new();
    let preview = preview_extraction_with_progress(
        &snapshot,
        &ExtractionSelection::All,
        &fixture.output(),
        &options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |sample| counts.push(sample.completed_entries),
    )
    .unwrap();
    assert_eq!(counts.last(), Some(&1025));
    assert!(counts.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(preview.creations.len(), entries.len() + 1);
    assert!(!fixture.output().exists());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_checking_mixed_sizes_keeps_the_budget_but_hides_the_partial_total() {
    let fixture = Fixture::new(&[
        Entry::file("attachment", b"four"),
        Entry::file("body", b"long text"),
    ]);
    let report = fixture.extract(ExtractionSelection::All).unwrap();
    let mut snapshot = fixture.snapshot();
    let mut limits = ExtractionLimits::default();
    let plan = |source: &ArchiveSnapshot, limits: &ExtractionLimits| {
        plan_extraction(
            source,
            &ExtractionSelection::All,
            limits,
            &CancellationToken::new(),
        )
    };
    let published = |plan: &ExtractionPlan| {
        let mut sample = None;
        publish_progress(
            &mut |value| sample = Some(value),
            plan,
            &report,
            ExtractionPhase::Extracting,
            None,
        );
        let sample = sample.unwrap();
        assert_eq!(sample.bytes_written, 13);
        sample.total_bytes
    };
    assert_eq!(published(&plan(&snapshot, &limits).unwrap()), 13);
    // Like a generated Outlook body, this file has no recorded length.
    snapshot.entries[1].container.size = None;
    snapshot.entries[1].size = 0;
    let mixed = plan(&snapshot, &limits).unwrap();
    assert_eq!(mixed.total_bytes, 4);
    assert_eq!(published(&mixed), 0);
    limits.stream.max_total_bytes = 3;
    assert!(matches!(
        plan(&snapshot, &limits),
        Err(ArchiveError::LimitExceeded(_))
    ));
}

#[test]
fn extraction_deadline_includes_time_spent_before_streaming() {
    use std::time::{Duration, Instant};
    // The deadline counts from the start of the operation. Preflight takes
    // PREFLIGHT, then the first write is reported, and the callback waits
    // until just past the deadline measured from the start. A deadline that
    // restarted after preflight would still have PREFLIGHT left then, so the
    // rest of the file would be written and the test fails. How long the
    // machine takes to reach the first write only matters if it takes longer
    // than DEADLINE - PREFLIGHT.
    const DEADLINE: Duration = Duration::from_secs(3);
    const PREFLIGHT: Duration = Duration::from_millis(1500);
    const PAST: Duration = Duration::from_millis(300);
    let contents = vec![b'x'; 100_000];
    let fixture = Fixture::new(&[Entry::file("large", &contents)]);
    let mut limits = ExtractionLimits::default();
    limits.stream.operation_timeout = DEADLINE;
    let mut delayed_after_write = false;
    let started = Instant::now();
    let report = extract_archive(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &limits,
        &CancellationToken::new(),
        &mut |value| {
            if value.phase == ExtractionPhase::Checking {
                std::thread::sleep(PREFLIGHT);
            } else if value.bytes_written > 0 && !delayed_after_write {
                delayed_after_write = true;
                let past = (started + DEADLINE + PAST).saturating_duration_since(Instant::now());
                std::thread::sleep(past);
            }
        },
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Failed);
    assert!(matches!(report.error, Some(ArchiveError::LimitExceeded(_))));
    // The single operation deadline must stop this file, not restart after
    // preflight and allow its remaining bytes before reporting a late timeout.
    assert!(report.completed_entries.is_empty());
    let incomplete = report.incomplete.unwrap();
    assert!(incomplete.bytes_written > 0 && incomplete.bytes_written < contents.len() as u64);
    assert_eq!(
        fs::metadata(fixture.output().join("large")).unwrap().len(),
        incomplete.bytes_written
    );
}

#[test]
fn extraction_has_no_size_limit_and_keeps_the_disk_reserve_free() {
    use crate::archive::FREE_SPACE_RESERVE;
    use crate::archive::free_space::test_space;

    // Extract and Test are started by the user and can be stopped, so they
    // have no size, read or time budget.
    let limits = ExtractionLimits::default();
    assert_eq!(limits.stream.max_entries, u64::MAX);
    assert_eq!(limits.max_output_paths, usize::MAX);
    assert_eq!(limits.max_plan_bytes, usize::MAX);
    assert_eq!(limits.stream.max_entry_bytes, u64::MAX);
    assert_eq!(limits.stream.max_total_bytes, u64::MAX);
    assert_eq!(limits.stream.max_read_bytes, u64::MAX);
    assert_eq!(limits.stream.deadline(Instant::now()), None);
    assert_eq!(StreamLimits::user_started().deadline(Instant::now()), None);
    assert_eq!(StreamLimits::user_started().max_entry_bytes, u64::MAX);
    assert_eq!(StreamLimits::user_started().max_entries, u64::MAX);

    let fixture = Fixture::new(&[
        Entry::file("a.txt", &[7; 4096]),
        Entry::file("b.txt", b"second"),
    ]);
    let source = fs::read(fixture.archive()).unwrap();
    // The recorded sizes would leave less than the reserve: nothing is
    // created.
    {
        let _space = test_space::set(FREE_SPACE_RESERVE + 4000);
        let result = fixture.extract(ExtractionSelection::All);
        assert_eq!(
            result.unwrap_err(),
            ArchiveError::InsufficientSpace {
                available: FREE_SPACE_RESERVE + 4000,
                needed: Some(4102),
                reserve: FREE_SPACE_RESERVE,
            }
        );
        assert!(!fixture.output().exists());
    }

    // Space that runs out while writing stops the next entry, which is
    // reported as incomplete; the first file is complete.
    let _space = test_space::set(FREE_SPACE_RESERVE + 1024 * 1024);
    let report = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &ExtractionOptions::default(),
        &limits,
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| {
            if stage == TestStage::BeforeEntry(1) {
                test_space::replace(FREE_SPACE_RESERVE - 1);
            }
            Ok(())
        }),
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Failed);
    assert!(
        matches!(
            report.error,
            Some(ArchiveError::InsufficientSpace { needed: None, .. })
        ),
        "{report:?}"
    );
    assert_eq!(
        report.incomplete.as_ref().map(|entry| entry.entry_id),
        Some(1)
    );
    assert_eq!(fs::read(fixture.output().join("a.txt")).unwrap(), [7; 4096]);
    assert_eq!(fs::read(fixture.archive()).unwrap(), source);
}

/// Extract `fixture` with the volume set to `volume`, failing the flush of
/// `failing`. Returns the report and the entries flushed, in order.
fn extract_flushing(
    fixture: &Fixture,
    options: &ExtractionOptions,
    volume: Volume,
    failing: Option<EntryId>,
) -> (ExtractionReport, Vec<EntryId>) {
    let _volume = network_flush::test_volume::set(volume);
    let flushed = std::cell::RefCell::new(Vec::new());
    let destination = match options.placement {
        Placement::NewDirectory => fixture.output(),
        Placement::ExistingDirectory => fixture.0.join("existing"),
    };
    let report = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &destination,
        options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| {
            if let TestStage::Flush(entry_id) = stage {
                flushed.borrow_mut().push(entry_id);
                if Some(entry_id) == failing {
                    return Err(io::Error::other("Disk quota exceeded"));
                }
            }
            Ok(())
        }),
    )
    .unwrap();
    (report, flushed.into_inner())
}

#[test]
fn a_file_whose_flush_fails_on_a_network_destination_is_failed_not_completed() {
    let fixture = Fixture::new(&[
        Entry::file("a.txt", b"first"),
        Entry::file("b.txt", b"second"),
        Entry::file("c.txt", b"third"),
    ]);
    let (report, flushed) = extract_flushing(
        &fixture,
        &ExtractionOptions::default(),
        Volume::Network,
        Some(1),
    );
    // Each file is flushed before it counts; the failed flush stops the job.
    assert_eq!(flushed, [0, 1]);
    assert_eq!(report.status, ExtractionStatus::Failed);
    assert!(
        matches!(&report.error, Some(ArchiveError::Io(message)) if message.contains("b.txt") && message.contains("Disk quota exceeded")),
        "{report:?}"
    );
    assert_eq!(report.completed_entries, [0]);
    assert_eq!(report.files_written, 1);
    assert!(!report.crc32_verified);
    let incomplete = report.incomplete.expect("the failed file is reported");
    assert_eq!(incomplete.entry_id, 1);
    assert_eq!(incomplete.path, "b.txt");
    assert_eq!(incomplete.bytes_written, 6);
    assert!(!incomplete.replacing);
    assert!(!fixture.output().join("c.txt").exists());
}

#[test]
fn only_a_network_destination_flushes_each_new_file() {
    // Entry 1 is the folder, which has no data to flush.
    for (volume, expected) in [(Volume::Local, &[][..]), (Volume::Network, &[0, 2][..])] {
        let fixture = Fixture::new(&[
            Entry::file("a.txt", b"first"),
            Entry::directory("folder/"),
            Entry::file("folder/b.txt", b"second"),
        ]);
        let (report, flushed) =
            extract_flushing(&fixture, &ExtractionOptions::default(), volume, None);
        assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
        assert!(report.crc32_verified);
        assert_eq!(flushed, expected, "{volume:?}");
        assert_eq!(
            fs::read(fixture.output().join("folder/b.txt")).unwrap(),
            b"second"
        );
    }
}

#[test]
fn a_network_destination_flushes_kept_both_and_replacing_files_too() {
    let fixture = Fixture::new(&[
        Entry::file("keep.txt", b"new keep"),
        Entry::file("replace.txt", b"new replace"),
    ]);
    let existing = fixture.0.join("existing");
    fs::create_dir(&existing).unwrap();
    fs::write(existing.join("keep.txt"), b"old").unwrap();
    fs::write(existing.join("replace.txt"), b"old").unwrap();
    let options = ExtractionOptions {
        placement: Placement::ExistingDirectory,
        choices: BTreeMap::from([
            ("keep.txt".to_owned(), ConflictChoice::KeepBoth),
            ("replace.txt".to_owned(), ConflictChoice::Replace),
        ]),
        ..ExtractionOptions::default()
    };
    let (report, flushed) = extract_flushing(&fixture, &options, Volume::Network, None);
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    assert_eq!(flushed, [0, 1]);
    assert_eq!(report.kept_both.len(), 1);
    assert_eq!(report.replaced.len(), 1);
    assert_eq!(fs::read(existing.join("keep.txt")).unwrap(), b"old");
    assert_eq!(
        fs::read(existing.join("replace.txt")).unwrap(),
        b"new replace"
    );

    // A failed flush keeps the file being replaced.
    fs::write(existing.join("replace.txt"), b"old again").unwrap();
    let (report, flushed) = extract_flushing(
        &fixture,
        &ExtractionOptions {
            files: ConflictChoice::Replace,
            choices: BTreeMap::new(),
            ..options
        },
        Volume::Network,
        Some(1),
    );
    assert_eq!(flushed, [0, 1]);
    assert_eq!(report.status, ExtractionStatus::Failed);
    assert_eq!(report.completed_entries, [0]);
    assert!(
        report
            .incomplete
            .as_ref()
            .is_some_and(|entry| entry.replacing)
    );
    assert_eq!(
        fs::read(existing.join("replace.txt")).unwrap(),
        b"old again"
    );
    assert_eq!(fs::read(existing.join("keep.txt")).unwrap(), b"new keep");
}

#[test]
fn concurrent_hardlink_at_output_leaf_is_not_truncated_or_claimed_as_partial() {
    let fixture = Fixture::new(&[Entry::file("file", b"new")]);
    let sentinel = fixture.0.join("sentinel");
    fs::write(&sentinel, b"keep").unwrap();
    for names in [NameChoice::Stop, NameChoice::Change] {
        let report = extract_impl(
            &fixture.snapshot(),
            &ExtractionSelection::All,
            &fixture.output(),
            &ExtractionOptions {
                names,
                ..ExtractionOptions::default()
            },
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
            Some(&|stage| {
                if stage == TestStage::BeforeEntry(0) {
                    fs::hard_link(&sentinel, fixture.output().join("file")).unwrap();
                }
                Ok(())
            }),
        )
        .unwrap();
        assert_eq!(fs::read(&sentinel).unwrap(), b"keep");
        assert!(report.incomplete.is_none());
        if names == NameChoice::Change {
            assert_eq!(report.status, ExtractionStatus::Completed);
            let written = fs::read(fixture.output().join("file (1)")).unwrap();
            assert_eq!(written, b"new");
        } else {
            assert_eq!(report.status, ExtractionStatus::Failed);
            assert_eq!(report.bytes_written, 0);
            fs::remove_dir_all(fixture.output()).unwrap();
        }
    }
}

#[cfg(unix)]
#[test]
fn parent_replacement_is_detected_before_destination_creation() {
    let fixture = Fixture::new(&[Entry::file("file", b"new")]);
    let parent = fixture.0.join("parent");
    let moved = fixture.0.join("moved");
    let outside = fixture.0.join("outside");
    fs::create_dir(&parent).unwrap();
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("sentinel"), b"keep").unwrap();
    let result = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &parent.join("new"),
        &ExtractionOptions::default(),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| {
            if stage == TestStage::ParentOpened {
                fs::rename(&parent, &moved).unwrap();
                std::os::unix::fs::symlink(&outside, &parent).unwrap();
            }
            Ok(())
        }),
    );
    assert_eq!(result.unwrap_err(), ArchiveError::DestinationChanged);
    assert!(!outside.join("new").exists());
    assert!(!moved.join("new").exists());
    assert_eq!(fs::read(outside.join("sentinel")).unwrap(), b"keep");
}

#[cfg(unix)]
#[test]
fn directory_and_destination_symlink_swaps_cannot_escape() {
    for replace_root in [false, true] {
        let fixture = Fixture::new(&[
            Entry::directory("nested/"),
            Entry::file("nested/file", b"new"),
        ]);
        let outside = fixture.0.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("file"), b"keep").unwrap();
        let report = extract_impl(
            &fixture.snapshot(),
            &ExtractionSelection::All,
            &fixture.output(),
            &ExtractionOptions::default(),
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
            Some(&|stage| {
                if replace_root && stage == TestStage::DestinationOpened {
                    fs::rename(fixture.output(), fixture.0.join("retained")).unwrap();
                    std::os::unix::fs::symlink(&outside, fixture.output()).unwrap();
                } else if !replace_root && stage == TestStage::BeforeEntry(1) {
                    fs::remove_dir(fixture.output().join("nested")).unwrap();
                    std::os::unix::fs::symlink(&outside, fixture.output().join("nested")).unwrap();
                }
                Ok(())
            }),
        )
        .unwrap();
        assert_eq!(report.status, ExtractionStatus::Failed);
        assert_eq!(fs::read(outside.join("file")).unwrap(), b"keep");
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn streamed_file_creation_is_exclusive_and_refuses_every_link() {
    let fixture = Fixture::new(&[]);
    let base = fixture.0.join("root");
    let other = fixture.0.join("other");
    fs::create_dir_all(base.join("real")).unwrap();
    fs::create_dir(&other).unwrap();
    std::os::unix::fs::symlink(&other, base.join("outside")).unwrap();
    std::os::unix::fs::symlink("real", base.join("inside")).unwrap();
    std::os::unix::fs::symlink(other.join("new"), base.join("real/link")).unwrap();
    let root = Dir::open_ambient_dir(&base, ambient_authority()).unwrap();
    let absolute = other.join("new");
    for path in [
        "../other/new",
        absolute.to_str().unwrap(),
        "outside/new",
        "inside/new",
        "real/link",
        "real/../next",
    ] {
        assert!(
            !matches!(create_beneath(&root, path, 0o600), Ok(Some(_))),
            "{path}"
        );
    }
    assert!(other.join("new").symlink_metadata().is_err());
    assert!(base.join("real/new").symlink_metadata().is_err());
    assert!(base.join("next").symlink_metadata().is_err());
    if let Some(file) = create_beneath(&root, "real/file", 0o600).unwrap() {
        use std::os::unix::fs::PermissionsExt;
        drop(file);
        let path = base.join("real/file");
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0);
        fs::write(&path, b"before").unwrap();
        assert_eq!(
            create_beneath(&root, "real/file", 0o600)
                .unwrap_err()
                .kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(path).unwrap(), b"before");
    }
}

/// An entry's folder opens with one call where the system refuses links
/// for the whole path. That call opens the folder the walk opens, and
/// refuses what the walk refuses: a link anywhere in the path, even one
/// that stays inside the destination, and `..`.
#[cfg(unix)]
#[test]
fn an_entry_folder_opens_beneath_the_destination_without_links() {
    let fixture = Fixture::new(&[]);
    let root_path = fixture.0.join("root");
    fs::create_dir_all(root_path.join("a/b/c")).unwrap();
    let outside = fixture.0.join("outside");
    fs::create_dir_all(outside.join("c")).unwrap();
    std::os::unix::fs::symlink(&outside, root_path.join("a/out")).unwrap();
    std::os::unix::fs::symlink("b", root_path.join("a/inside")).unwrap();
    let root = Dir::open_ambient_dir(&root_path, ambient_authority()).unwrap();

    let opened = open_path(&root, "a/b/c").unwrap();
    let walked = ["a", "b", "c"]
        .into_iter()
        .fold(root.try_clone().unwrap(), |parent, name| {
            open_search_directory(&parent, name).unwrap()
        });
    assert!(same_directory(&opened, &walked).unwrap());
    // The single call is not always there: Linux before 5.6 and some
    // sandboxes refuse `openat2`, and the walk opens the folder. macOS 11
    // and later always has it.
    #[cfg(target_os = "macos")]
    assert_eq!(open_beneath(&root, "a/b/c").is_some(), nofollow_any());
    if let Some(fast) = open_beneath(&root, "a/b/c") {
        assert!(same_directory(&fast, &walked).unwrap());
    }
    // The handle creates files where the path says.
    drop(create_file_with_read(&opened, "file", false, 0o600).unwrap());
    assert!(root_path.join("a/b/c/file").is_file());

    for refused in [
        "a/out",
        "a/out/c",
        "a/inside",
        "a/inside/c",
        "a/../a/b",
        "a//b",
    ] {
        assert!(open_beneath(&root, refused).is_none(), "{refused}");
    }
    for refused in ["a/out", "a/out/c", "a/inside", "a/inside/c", "a/../a/b"] {
        assert!(open_path(&root, refused).is_err(), "{refused}");
    }
    assert!(!outside.join("c/file").exists());
}

#[test]
fn darwin_releases_name_their_major_version() {
    assert_eq!(darwin_major(c"20.6.0"), Some(20));
    assert_eq!(darwin_major(c"19.6.0"), Some(19));
    assert_eq!(darwin_major(c"27"), Some(27));
    assert_eq!(darwin_major(c""), None);
    assert_eq!(darwin_major(c"x.1"), None);
}

/// Before each entry the new destination must still be the folder this
/// extraction made: a link put in its place stops the extraction, even a
/// link to that same folder moved aside, as the folder walk refused it.
#[cfg(unix)]
#[test]
fn a_link_to_the_moved_destination_stops_the_next_entry() {
    let fixture = Fixture::new(&[
        Entry::file("a.txt", b"first"),
        Entry::file("b.txt", b"second"),
    ]);
    let retained = fixture.0.join("retained");
    let report = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &ExtractionOptions::default(),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| {
            if stage == TestStage::BeforeEntry(1) {
                fs::rename(fixture.output(), &retained).unwrap();
                // Relative, so it stays in the parent folder when followed.
                std::os::unix::fs::symlink("retained", fixture.output()).unwrap();
            }
            Ok(())
        }),
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Failed);
    assert_eq!(report.error, Some(ArchiveError::DestinationChanged));
    assert_eq!(fs::read(retained.join("a.txt")).unwrap(), b"first");
    assert!(!retained.join("b.txt").exists());
}

#[test]
fn unicode_destination_and_empty_archive_work_without_lossy_path_reopening() {
    let fixture = Fixture::new(&[]);
    let destination = fixture.0.join("выход 資料 𐐷");
    let report = extract_archive(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert!(destination.is_dir());
    assert_eq!(report.bytes_written, 0);
}

/// A resource fork stored after its file moves the file's time, so the
/// restored time is set again; when that fails, it is not counted (#591).
#[cfg(target_os = "macos")]
#[test]
fn a_time_not_set_again_after_a_later_member_is_not_counted() {
    use std::time::{Duration, UNIX_EPOCH};

    use crate::archive::AppleDoubleResult;
    let seconds = 1_600_000_000;
    let member = crate::archive::apple_double::build([0; 32], &[], b"fork");
    let fixture = Fixture::new(&[
        Entry {
            extra: placement::extended_time(seconds),
            ..Entry::file("Notes/a.txt", b"a")
        },
        Entry::file("__MACOSX/Notes/._a.txt", &member),
    ]);
    let report = extract_impl(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &ExtractionOptions {
            preserve_metadata: true,
            apple_double: AppleDoubleChoice::Apply,
            ..ExtractionOptions::default()
        },
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
        Some(&|stage| {
            if stage == TestStage::RestoreTimeAgain {
                Err(io::Error::other("Operation not permitted"))
            } else {
                Ok(())
            }
        }),
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    let counts = report.metadata.as_ref().unwrap();
    assert_eq!(counts.modification_times_restored, 0);
    assert_eq!(counts.permissions_restored, 1);
    assert_eq!(
        report.warnings,
        [
            "Could not restore modification time for \"Notes/a.txt\" after applying its macOS metadata: Operation not permitted"
        ]
    );
    assert_eq!(
        report.apple_double[0].result,
        AppleDoubleResult::Applied {
            applied: vec!["com.apple.ResourceFork".to_owned()],
            not_applied: Vec::new(),
        }
    );
    assert_ne!(
        fs::metadata(fixture.output().join("Notes/a.txt"))
            .unwrap()
            .modified()
            .unwrap(),
        UNIX_EPOCH + Duration::from_secs(u64::from(seconds))
    );
}
use std::path::PathBuf;

/// Platform helpers for the download mark tests.
mod marks {
    use std::path::Path;

    pub const VALUE: &[u8] = b"0081;00000000;ArcForge test;";

    /// Mark a file as downloaded from the internet; `false` when the system
    /// or the temporary file system has no such mark.
    pub fn set(path: &Path) -> bool {
        #[cfg(target_os = "macos")]
        return match rustix::fs::setxattr(
            path,
            "com.apple.quarantine",
            VALUE,
            rustix::fs::XattrFlags::empty(),
        ) {
            Ok(()) => true,
            Err(rustix::io::Errno::NOTSUP) => false,
            Err(error) => panic!("set the download mark: {error}"),
        };
        #[cfg(windows)]
        return std::fs::write(stream(path), VALUE).is_ok();
        #[cfg(not(any(target_os = "macos", windows)))]
        return {
            let _ = path;
            false
        };
    }

    pub fn get(path: &Path) -> Option<Vec<u8>> {
        #[cfg(target_os = "macos")]
        return {
            let mut value = vec![0_u8; 4096];
            rustix::fs::getxattr(path, "com.apple.quarantine", &mut value[..])
                .ok()
                .map(|length| value[..length].to_vec())
        };
        #[cfg(windows)]
        return std::fs::read(stream(path)).ok();
        #[cfg(not(any(target_os = "macos", windows)))]
        return {
            let _ = path;
            None
        };
    }

    #[cfg(windows)]
    pub(super) fn stream(path: &Path) -> std::path::PathBuf {
        let mut name = path.as_os_str().to_owned();
        name.push(":Zone.Identifier");
        std::path::PathBuf::from(name)
    }
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn entry_export_keeps_the_download_mark() {
    let fixture = Fixture::new(&[Entry::file("file", b"bytes")]);
    if !marks::set(&fixture.archive()) {
        eprintln!("skipped: the fixture filesystem cannot store a download mark");
        return;
    }
    let snapshot = fixture.snapshot();
    let cancel = CancellationToken::new();
    let mut warnings = Vec::new();
    export_entry(
        &snapshot,
        0,
        &inventory_view_revision(&snapshot),
        &fixture.output(),
        &StreamLimits::default(),
        &cancel,
        &mut warnings,
    )
    .unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(marks::get(&fixture.output()).as_deref(), Some(marks::VALUE));
    assert_eq!(fs::read(fixture.output()).unwrap(), b"bytes");
}

fn output_item(fixture: &Fixture, relative: &str) -> PathBuf {
    relative
        .split('/')
        .filter(|part| !part.is_empty())
        .fold(fixture.output(), |path, part| path.join(part))
}

#[test]
fn extraction_from_a_marked_archive_marks_what_it_creates() {
    let fixture = Fixture::new(&[
        Entry::directory("docs/"),
        Entry::file("docs/guide.txt", b"guide"),
        Entry::file("deep/inner/tool.sh", b"#!/bin/sh\n"),
        Entry::file("top.txt", b"top"),
    ]);
    if !marks::set(&fixture.archive()) {
        eprintln!("skipped: no download mark on this system or temporary file system");
        return;
    }
    let report = fixture.extract(ExtractionSelection::All).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(report.download_mark, DownloadMarkOutcome::Kept);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    for file in ["docs/guide.txt", "deep/inner/tool.sh", "top.txt"] {
        assert_eq!(
            marks::get(&output_item(&fixture, file)).as_deref(),
            Some(marks::VALUE),
            "{file}"
        );
    }
    // macOS marks folders as Archive Utility does; Windows marks files only,
    // as Explorer does.
    for folder in ["", "docs", "deep", "deep/inner"] {
        let mark = marks::get(&output_item(&fixture, folder));
        if cfg!(target_os = "macos") {
            assert_eq!(mark.as_deref(), Some(marks::VALUE), "{folder:?}");
        } else {
            assert!(mark.is_none(), "{folder:?}");
        }
    }
}

#[test]
fn extraction_leaves_the_download_mark_out_only_when_asked() {
    let fixture = Fixture::new(&[
        Entry::directory("docs/"),
        Entry::file("docs/guide.txt", b"guide"),
    ]);
    if !marks::set(&fixture.archive()) {
        eprintln!("skipped: no download mark on this system or temporary file system");
        return;
    }
    let options = ExtractionOptions {
        leave_out_download_mark: true,
        ..ExtractionOptions::default()
    };
    let report = extract_archive_with(
        &fixture.snapshot(),
        &ExtractionSelection::All,
        &fixture.output(),
        &options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(report.download_mark, DownloadMarkOutcome::LeftOut);
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    for item in ["", "docs", "docs/guide.txt"] {
        assert!(
            marks::get(&output_item(&fixture, item)).is_none(),
            "{item:?}"
        );
    }
    // The archive keeps its own mark.
    assert_eq!(
        marks::get(&fixture.archive()).as_deref(),
        Some(marks::VALUE)
    );
}

#[test]
fn extraction_from_an_unmarked_archive_adds_no_mark() {
    let fixture = Fixture::new(&[Entry::file("folder/file.txt", b"data")]);
    let report = fixture.extract(ExtractionSelection::All).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(report.download_mark, DownloadMarkOutcome::Absent);
    assert!(report.warnings.is_empty());
    for item in ["", "folder", "folder/file.txt"] {
        assert!(
            marks::get(&output_item(&fixture, item)).is_none(),
            "{item:?}"
        );
    }
}

#[cfg(windows)]
#[test]
fn oversized_windows_download_mark_stops_extraction_before_writing() {
    let fixture = Fixture::new(&[Entry::file("notes.txt", b"content")]);
    let stream = marks::stream(&fixture.archive());
    let oversized = vec![b' '; 64 * 1024 + 1];
    fs::write(stream, &oversized).unwrap();
    let error = fixture.extract(ExtractionSelection::All).unwrap_err();
    assert!(matches!(error, ArchiveError::Io(detail) if detail.contains("download mark exceeds")));
    assert!(!fixture.output().exists());
}

#[cfg(target_os = "macos")]
#[test]
fn oversized_darwin_download_mark_stops_review_and_extraction_before_writing() {
    let fixture = Fixture::new(&[Entry::file("notes.txt", b"content")]);
    let mark = "com.apple.quarantine";
    let mut value = marks::VALUE.to_vec();
    value.resize(64 * 1024 + 1, b' ');
    rustix::fs::setxattr(
        fixture.archive(),
        mark,
        &value,
        rustix::fs::XattrFlags::empty(),
    )
    .unwrap();
    let snapshot = fixture.snapshot();
    let cancel = CancellationToken::new();
    let selection = ExtractionSelection::All;
    let limits = ExtractionLimits::default();
    let refused = preview_extraction(
        &snapshot,
        &selection,
        &fixture.output(),
        &ExtractionOptions::default(),
        &limits,
        &cancel,
    )
    .unwrap_err();
    assert!(
        matches!(refused, ArchiveError::Io(detail) if detail.contains("download mark exceeds"))
    );
    assert!(!fixture.output().exists());
    let refused = fixture.extract(selection).unwrap_err();
    assert!(
        matches!(refused, ArchiveError::Io(detail) if detail.contains("download mark exceeds"))
    );
    assert!(!fixture.output().exists());
    assert_eq!(
        rustix::fs::getxattr_query(fixture.archive(), mark).unwrap(),
        value.len()
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_mac_extraction_must_read_the_mark_even_when_the_policy_omits_it() {
    use crate::archive::{OpenRequest, TraversalBudget, TraversalLimits};

    let cancel = CancellationToken::new();
    let limits = ExtractionLimits::default();
    let options = ExtractionOptions {
        leave_out_download_mark: true,
        ..Default::default()
    };
    let oversized = vec![b' '; 64 * 1024 + 1];
    let refused = |error: ArchiveError| {
        assert!(
            matches!(error, ArchiveError::Io(detail) if detail.contains("download mark exceeds"))
        );
    };
    for fixture in [
        Fixture::new(&[Entry::file("notes.txt", b"content")]),
        Fixture::tar(&[("notes.txt", b"content")]),
    ] {
        let path = fixture.archive();
        rustix::fs::setxattr(
            &path,
            "com.apple.quarantine",
            &oversized,
            rustix::fs::XattrFlags::empty(),
        )
        .unwrap();
        let snapshot = fixture.snapshot();
        let target = fixture.output();
        let selection = ExtractionSelection::All;
        refused(
            preview_extraction(&snapshot, &selection, &target, &options, &limits, &cancel)
                .unwrap_err(),
        );
        assert!(!target.exists());
        refused(
            extract_archive_with(
                &snapshot,
                &selection,
                &target,
                &options,
                &limits,
                &cancel,
                &mut |_| {},
            )
            .unwrap_err(),
        );
        assert!(!target.exists());
        if path.ends_with("source.tar") {
            let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
            let policy = FilenamePolicy::default();
            let archive_limits = ArchiveLimits::default();
            let request = OpenRequest::new(&policy, &archive_limits, &budget);
            refused(
                extract_archive_streaming(
                    &path,
                    &request,
                    &target,
                    &options,
                    &limits,
                    &cancel,
                    &mut |_| {},
                )
                .unwrap_err(),
            );
            assert!(!target.exists());
        }
    }
}

#[path = "extraction_tests/interrupted.rs"]
mod interrupted;
#[cfg(any(target_os = "macos", target_os = "linux"))]
#[path = "extraction_tests/mc_temporary.rs"]
mod mc_temporary;
#[path = "extraction_tests/names.rs"]
mod names;
#[path = "extraction_tests/placement.rs"]
mod placement;
#[path = "extraction_tests/disk_names.rs"]
mod second_names;
#[cfg(unix)]
#[path = "extraction_tests/stage_homes.rs"]
mod stage_homes;
#[cfg(target_os = "macos")]
#[path = "extraction_tests/unmarked_volume.rs"]
mod unmarked_volume;
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[path = "extraction_tests/without_owners.rs"]
pub(super) mod without_owners;

#[test]
fn metadata_order_keeps_each_folder_together_and_archive_order_among_siblings() {
    // RAR sorts a solid archive by extension, so a folder's files are spread
    // through it. Path order would put "b/w.c" before "b/y.txt" and
    // "flat-a.c" before "flat-b.txt", the reverse of the archive.
    let archived = [
        (0, "a/x.txt", EntryKind::File),
        (1, "b/y.txt", EntryKind::File),
        (2, "a/z.c", EntryKind::File),
        (3, "b/w.c", EntryKind::File),
        (4, "a", EntryKind::Directory),
        (5, "b", EntryKind::Directory),
        (6, "top.txt", EntryKind::File),
        (7, "flat-b.txt", EntryKind::File),
        (8, "flat-a.c", EntryKind::File),
    ];
    let mut entries: Vec<_> = archived
        .iter()
        .map(|&(entry_id, path, kind)| PlannedExtractionEntry {
            entry_id,
            path: path.to_owned(),
            kind,
            size: 0,
        })
        .collect();
    subtree_order(&mut entries, &HashMap::new());
    let order: Vec<_> = entries.iter().map(|entry| entry.path.as_str()).collect();
    assert_eq!(
        order,
        [
            "a",
            "a/x.txt",
            "a/z.c",
            "b",
            "b/y.txt",
            "b/w.c",
            "top.txt",
            "flat-b.txt",
            "flat-a.c"
        ]
    );
}

#[test]
fn metadata_order_follows_the_data_of_a_tar_that_lists_subfolders_first() {
    // tar on macOS (libarchive) lists a folder's subfolders with its files,
    // then the contents of the last subfolder first. Ordering subfolders by
    // their own entries read each one's contents from further back in a
    // TAR.GZ, which restarts decoding: 195 times for a tree of 2487 entries.
    let archived = [
        (0, "top", EntryKind::Directory),
        (1, "top/a", EntryKind::Directory),
        (2, "top/empty", EntryKind::Directory),
        (3, "top/b", EntryKind::Directory),
        (4, "top/c.txt", EntryKind::File),
        (5, "top/b/y.txt", EntryKind::File),
        (6, "top/b/inner", EntryKind::Directory),
        (7, "top/b/inner/z.txt", EntryKind::File),
        (8, "top/a/x.txt", EntryKind::File),
    ];
    let mut entries: Vec<_> = archived
        .iter()
        .map(|&(entry_id, path, kind)| PlannedExtractionEntry {
            entry_id,
            path: path.to_owned(),
            kind,
            size: 1,
        })
        .collect();
    subtree_order(&mut entries, &HashMap::new());
    let order: Vec<_> = entries.iter().map(|entry| entry.path.as_str()).collect();
    assert_eq!(
        order,
        [
            "top",
            "top/empty",
            "top/c.txt",
            "top/b",
            "top/b/y.txt",
            "top/b/inner",
            "top/b/inner/z.txt",
            "top/a",
            "top/a/x.txt"
        ]
    );
}

#[test]
fn a_promised_folder_uses_the_receivers_name_and_excludes_other_folders() {
    let fixture = Fixture::new(&[
        Entry::directory("Archive/Notes/Empty/"),
        Entry::file("Archive/Notes/Guide.txt", b"selected"),
        Entry::file("Archive/NotesBackup/Unselected.txt", b"unselected"),
    ]);
    let snapshot = fixture.snapshot();
    let source = fs::read(fixture.archive()).unwrap();
    let destination = fixture.0.join("Notes 2");
    let entries: Vec<_> = snapshot
        .entries
        .iter()
        .filter(|entry| entry.name.display.starts_with("Archive/Notes/"))
        .map(|entry| entry.id)
        .collect();
    let report = extract_promised(
        &snapshot,
        PromisedExtraction {
            archive_path: "Archive/Notes",
            directory: true,
            entries: &entries,
            destination: &destination,
        },
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(
        fs::read(destination.join("Guide.txt")).unwrap(),
        b"selected"
    );
    assert!(destination.join("Empty").is_dir());
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 2);
    assert!(!fixture.0.join("Archive").exists());
    assert_eq!(fs::read(fixture.archive()).unwrap(), source);
}

#[test]
fn a_promised_file_cannot_overwrite_the_receivers_existing_file() {
    let fixture = Fixture::new(&[Entry::file("Archive/Guide.txt", b"archive")]);
    let snapshot = fixture.snapshot();
    let existing = fixture.0.join("Guide.txt");
    fs::write(&existing, b"existing").unwrap();
    let entries = [snapshot.entries[0].id];
    for (name, destination_exists) in [("Guide.txt", true), ("Guide copy.txt", false)] {
        let destination = fixture.0.join(name);
        let result = extract_promised(
            &snapshot,
            PromisedExtraction {
                archive_path: "Archive/Guide.txt",
                directory: false,
                entries: &entries,
                destination: &destination,
            },
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        );
        if destination_exists {
            assert!(result.is_err());
            assert_eq!(fs::read(&destination).unwrap(), b"existing");
        } else {
            assert_eq!(result.unwrap().status, ExtractionStatus::Completed);
            assert_eq!(fs::read(&destination).unwrap(), b"archive");
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_reviewed_finder_replacement_writes_the_existing_name() {
    let fixture = Fixture::new(&[Entry::file("Archive/Guide.txt", b"archive")]);
    let snapshot = fixture.snapshot();
    let source = fs::read(fixture.archive()).unwrap();
    let destination = fixture.0.join("Guide.txt");
    fs::write(&destination, b"existing").unwrap();
    let reviewed = ReviewedPromiseReplacement::review(&snapshot, &destination).unwrap();
    let report = extract_reviewed_promise(
        &snapshot,
        PromisedExtraction {
            archive_path: "Archive/Guide.txt",
            directory: false,
            entries: &[snapshot.entries[0].id],
            destination: &destination,
        },
        reviewed,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(report.replaced[0].path, "Guide.txt");
    assert_eq!(fs::read(destination).unwrap(), b"archive");
    assert_eq!(fs::read(fixture.archive()).unwrap(), source);
}

#[cfg(target_os = "macos")]
#[test]
fn a_reviewed_finder_replacement_stops_if_the_destination_changed() {
    for during_copy in [false, true] {
        let fixture = Fixture::new(&[Entry::file("Guide.txt", b"archive")]);
        let snapshot = fixture.snapshot();
        let source = fs::read(fixture.archive()).unwrap();
        let destination = fixture.0.join("Guide.txt");
        let later = fixture.0.join("Later.txt");
        fs::write(&destination, b"existing").unwrap();
        fs::write(&later, b"changed").unwrap();
        let reviewed = ReviewedPromiseReplacement::review(&snapshot, &destination).unwrap();
        if !during_copy {
            fs::rename(&later, &destination).unwrap();
        }
        let mut changed = false;
        let result = extract_reviewed_promise(
            &snapshot,
            PromisedExtraction {
                archive_path: "Guide.txt",
                directory: false,
                entries: &[snapshot.entries[0].id],
                destination: &destination,
            },
            reviewed,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |progress| {
                if during_copy && !changed && progress.bytes_written > 0 {
                    fs::rename(&later, &destination).unwrap();
                    changed = true;
                }
            },
        );
        if during_copy {
            assert!(changed);
            let report = result.unwrap();
            assert_eq!(report.status, ExtractionStatus::Failed);
            assert!(matches!(
                report.error,
                Some(ArchiveError::DestinationChanged)
            ));
        } else {
            assert!(matches!(result, Err(ArchiveError::DestinationChanged)));
        }
        assert_eq!(fs::read(destination).unwrap(), b"changed");
        assert_eq!(fs::read(fixture.archive()).unwrap(), source);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_reviewed_finder_replacement_rejects_links_and_the_source_archive() {
    let fixture = Fixture::new(&[Entry::file("Guide.txt", b"archive")]);
    let snapshot = fixture.snapshot();
    let source = fixture.archive();
    let target = fixture.0.join("Guide.txt");
    let alias = fixture.0.join("Alias.txt");
    std::os::unix::fs::symlink(&source, &target).unwrap();
    fs::hard_link(&source, &alias).unwrap();
    for path in [&target, &alias, &source] {
        assert!(ReviewedPromiseReplacement::review(&snapshot, path).is_err());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_reviewed_finder_replacement_preserves_the_original_when_stopped() {
    let fixture = Fixture::new(&[Entry::file("Guide.txt", b"archive")]);
    let snapshot = fixture.snapshot();
    let destination = fixture.0.join("Guide.txt");
    fs::write(&destination, b"existing").unwrap();
    let reviewed = ReviewedPromiseReplacement::review(&snapshot, &destination).unwrap();
    let cancel = CancellationToken::new();
    let report = extract_reviewed_promise(
        &snapshot,
        PromisedExtraction {
            archive_path: "Guide.txt",
            directory: false,
            entries: &[snapshot.entries[0].id],
            destination: &destination,
        },
        reviewed,
        &ExtractionLimits::default(),
        &cancel,
        &mut |progress| {
            if progress.bytes_written > 0 {
                cancel.cancel();
            }
        },
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Cancelled);
    assert_eq!(fs::read(destination).unwrap(), b"existing");
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 2);
}

#[cfg(target_os = "macos")]
#[test]
fn a_reviewed_finder_replacement_stage_can_hold_the_original_after_interruption() {
    let fixture = Fixture::empty();
    let folder = ExistingRoot::open(&fixture.0).unwrap();
    let (review, file) = ReplacementStage::new_reviewed(&folder.dir, &fixture.0, 0o600).unwrap();
    let (normal, normal_file) = ReplacementStage::new(
        &folder.dir,
        &fixture.0,
        &StageHomes::new(&fixture.0),
        (false, 0o600),
    )
    .unwrap();
    let recovery = review.path();
    // Model an interrupted exchange with the original already in the
    // private stage. The next extraction sees both unlocked stages.
    folder.dir.write("Guide.txt", b"original").unwrap();
    let (scratch, staged) = review.location(&folder.dir);
    rustix::fs::renameat_with(
        scratch,
        staged,
        &folder.dir,
        "Guide.txt",
        rustix::fs::RenameFlags::EXCHANGE,
    )
    .unwrap();
    // A child started by another test can inherit the open descriptions
    // until exec (#782). Model that interval even when running alone.
    let inherit = |stage: &ReplacementStage| {
        let ReplacementStage::Private { scratch, .. } = stage else {
            panic!("expected a private stage");
        };
        scratch.lock.as_ref().unwrap().try_clone().unwrap()
    };
    let inherited = [inherit(&review), inherit(&normal)];
    let disposable = normal.path();
    drop((file, normal_file, review, normal));
    assert_eq!(stage::sweep(&folder.dir), 0);
    assert!(Path::new(&disposable).is_file());
    assert_eq!(fs::read(&recovery).unwrap(), b"original");
    // Release both locks explicitly so that no concurrent child can
    // extend either lifetime past the simulated interruption.
    for lock in inherited {
        lock.unlock().unwrap();
    }
    assert_eq!(stage::sweep(&folder.dir), 1);
    assert!(!Path::new(&disposable).try_exists().unwrap());
    assert_eq!(fs::read(recovery).unwrap(), b"original");
}

#[test]
fn a_promised_folder_rejects_unrelated_entries_and_cancellation_before_writing() {
    let fixture = Fixture::new(&[
        Entry::file("Folder/Selected.txt", b"selected"),
        Entry::file("FolderExtra/Other.txt", b"other"),
    ]);
    let snapshot = fixture.snapshot();
    let destination = fixture.output();
    let all: Vec<_> = snapshot.entries.iter().map(|entry| entry.id).collect();
    let attempts = [
        (&all[..], CancellationToken::new()),
        (&all[..1], {
            let cancel = CancellationToken::new();
            cancel.cancel();
            cancel
        }),
    ];
    for (entries, cancel) in attempts {
        assert!(
            extract_promised(
                &snapshot,
                PromisedExtraction {
                    archive_path: "Folder",
                    directory: true,
                    entries,
                    destination: &destination,
                },
                &ExtractionLimits::default(),
                &cancel,
                &mut |_| {},
            )
            .is_err()
        );
        assert!(!destination.exists());
    }
    assert_eq!(fs::read_dir(&fixture.0).unwrap().count(), 1);
}

#[cfg(any(target_os = "macos", target_os = "linux", windows))]
#[test]
fn a_promised_folder_never_writes_to_a_replacement_destination() {
    let fixture = Fixture::new(&[
        Entry::file("Folder/First.txt", b"first"),
        Entry::file("Folder/Second.txt", b"second"),
    ]);
    let snapshot = fixture.snapshot();
    let entries: Vec<_> = snapshot.entries.iter().map(|entry| entry.id).collect();
    let destination = fixture.output();
    let displaced = fixture.0.join("displaced");
    let mut replaced = None;
    let report = extract_promised(
        &snapshot,
        PromisedExtraction {
            archive_path: "Folder",
            directory: true,
            entries: &entries,
            destination: &destination,
        },
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |progress| {
            if replaced.is_none() && progress.completed_entries == 1 {
                match fs::rename(&destination, &displaced) {
                    Ok(()) => {
                        fs::create_dir(&destination).unwrap();
                        fs::write(destination.join("Existing.txt"), b"receiver").unwrap();
                        replaced = Some(true);
                    }
                    // Windows can prevent the rename while extraction holds
                    // the directory open (ERROR_SHARING_VIOLATION).
                    #[cfg(windows)]
                    Err(error) if error.raw_os_error() == Some(32) => replaced = Some(false),
                    Err(error) => panic!("could not move the destination directory: {error}"),
                }
            }
        },
    )
    .unwrap();
    if !replaced.expect("the test tried to move the destination") {
        assert_eq!(report.status, ExtractionStatus::Completed);
        assert!(!displaced.exists());
        assert_eq!(fs::read(destination.join("First.txt")).unwrap(), b"first");
        assert_eq!(fs::read(destination.join("Second.txt")).unwrap(), b"second");
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 2);
        return;
    }
    assert!(matches!(
        report.error,
        Some(ArchiveError::DestinationChanged)
    ));
    assert_eq!(fs::read(displaced.join("First.txt")).unwrap(), b"first");
    assert_eq!(
        fs::read(destination.join("Existing.txt")).unwrap(),
        b"receiver"
    );
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 1);
}

/// The fallback for a file system without an exclusive rename.
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
#[test]
fn a_rename_over_an_empty_file_replaces_nothing_else() {
    let folder = Fixture::empty();
    let dir = Dir::open_ambient_dir(&folder.0, ambient_authority()).unwrap();
    dir.write("staged", b"whole").unwrap();
    dir.write("taken", b"theirs").unwrap();
    let error = rename_over_empty(&dir, "staged", &dir, "taken").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
    assert_eq!(dir.read("taken").unwrap(), b"theirs");
    rename_over_empty(&dir, "staged", &dir, "new").unwrap();
    assert_eq!(dir.read("new").unwrap(), b"whole");
    assert!(!dir.exists("staged"));
    // A rename that fails takes the empty file away again.
    rename_over_empty(&dir, "missing", &dir, "other").unwrap_err();
    assert!(!dir.exists("other"));
}

/// The same for a folder (#1079).
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "freebsd"))]
#[test]
fn a_rename_over_an_empty_folder_replaces_nothing_else() {
    let folder = Fixture::empty();
    let dir = Dir::open_ambient_dir(&folder.0, ambient_authority()).unwrap();
    dir.create_dir("staged").unwrap();
    dir.write("staged/file", b"whole").unwrap();
    dir.create_dir("empty").unwrap();
    dir.create_dir("full").unwrap();
    dir.write("full/file", b"theirs").unwrap();
    dir.write("taken", b"theirs").unwrap();
    for name in ["empty", "full", "taken"] {
        let error = rename_over_empty_folder(&dir, "staged", &dir, name).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists, "{name}");
    }
    assert_eq!(dir.read_dir("empty").unwrap().count(), 0);
    assert_eq!(dir.read("full/file").unwrap(), b"theirs");
    assert_eq!(dir.read("taken").unwrap(), b"theirs");
    rename_over_empty_folder(&dir, "staged", &dir, "new").unwrap();
    assert_eq!(dir.read("new/file").unwrap(), b"whole");
    assert!(!dir.exists("staged"));
    // A rename that fails takes the empty folder away again.
    rename_over_empty_folder(&dir, "missing", &dir, "other").unwrap_err();
    assert!(!dir.exists("other"));
}

#[test]
fn a_path_past_the_bounds_is_left_out_alone() {
    let fixture = Fixture::new(&[
        Entry::file("one/two/file", b"data"),
        Entry::file("a", b"data"),
    ]);
    for (limits, reason) in [
        (
            ExtractionLimits {
                max_path_depth: 2,
                ..Default::default()
            },
            "more folders",
        ),
        (
            ExtractionLimits {
                max_path_bytes: 5,
                ..Default::default()
            },
            "longer than",
        ),
    ] {
        let report = extract_archive(
            &fixture.snapshot(),
            &ExtractionSelection::All,
            &fixture.output(),
            &limits,
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.skipped.len(), 1);
        assert_eq!(report.skipped[0].reason, SkipReason::UnsafePath);
        assert!(report.warnings[0].contains(reason), "{:?}", report.warnings);
        assert_eq!(fs::read(fixture.output().join("a")).unwrap(), b"data");
        fs::remove_dir_all(fixture.output()).unwrap();
    }
}
