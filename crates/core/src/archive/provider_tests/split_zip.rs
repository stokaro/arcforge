//! Split ZIP sets (#491): sets that Info-ZIP and zip4j wrote open from any
//! of their files, read where they are, and list, preview, test and
//! extract what 7-Zip reads from them, ZIP64 sets and directories that run
//! from one file into the next included. A missing, swapped, repeated or
//! cut part is named, a wrong file chosen for a part is refused so another
//! can be chosen, and a part replaced during the open or a later read
//! fails with `SourceChanged`. A split ZIP's file that cannot be read with
//! its set, inside another archive or joined end to end, is still refused
//! as one, and neither ZIP64 nor concatenation is taken for one.

use std::io::Read as _;
#[cfg(target_os = "macos")]
use std::sync::atomic::AtomicUsize;

use super::*;
use crate::archive::source::{RECORDS_OPENS, record_open};

fn diagnose(path: &Path) -> OpenFailure {
    let error = open_with_limits(path, &ArchiveLimits::default()).expect_err("does not open");
    diagnose_open(path, &error).failure
}

fn scan(path: &Path) -> Result<ArchiveSnapshot, ArchiveError> {
    scan_entries(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
}

#[cfg(target_os = "macos")]
#[test]
fn a_reviewed_finder_replacement_cannot_replace_a_split_zip_volume() {
    let folder = sets();
    let snapshot = open_with_limits(
        &folder.directory.join("Field.zip"),
        &ArchiveLimits::default(),
    )
    .unwrap();
    let part = folder.directory.join("Field.z01");
    assert!(matches!(
        ReviewedPromiseReplacement::review(&snapshot, &part),
        Err(ArchiveError::InvalidDestination(_))
    ));
}

/// The files of the sets in `tests/fixtures/split-zip-sets.hex`, written
/// into `folder`: each is its name, then its bytes as raw DEFLATE in
/// hexadecimal (`scripts/generate_split_zip_fixture.py`).
pub(super) fn fixture_sets(folder: &Path) {
    let text = include_str!("../../../../../tests/fixtures/split-zip-sets.hex");
    let mut files: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if line.contains('.') {
            files.push((line.to_owned(), String::new()));
        } else if let Some((_, hex)) = files.last_mut() {
            hex.push_str(line.trim());
        }
    }
    for (name, hex) in files {
        let packed: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect();
        let mut bytes = Vec::new();
        flate2::read::DeflateDecoder::new(packed.as_slice())
            .read_to_end(&mut bytes)
            .unwrap();
        fs::write(folder.join(name), bytes).unwrap();
    }
}

/// What 7-Zip 26.02 lists in a set: its files, and the size and CRC-32 of
/// the ones checked here.
struct Expected {
    parts: &'static [&'static str],
    entries: usize,
    format: &'static str,
    files: &'static [(&'static str, u64, u32)],
}

const FIELD: Expected = Expected {
    parts: &["Field.z01", "Field.z02", "Field.zip"],
    entries: 28,
    format: "zip",
    files: &[
        ("Field Notes/survey.bin", 64800, 0xC14B_2AD3),
        ("Field Notes/readings.csv", 5652, 0x1CC7_AFEC),
        ("Field Notes/log-01.txt", 70, 0xC4E3_660E),
        ("Field Notes/log-24.txt", 36, 0x2474_E8AF),
        ("Field Notes/tide-table.bin", 60745, 0xC3CE_B019),
    ],
};

const TIDE: Expected = Expected {
    parts: &["Tide.z01", "Tide.zip"],
    entries: 14,
    format: "zip64",
    files: &[
        ("Tide/heights.bin", 63600, 0x4DAA_0432),
        ("Tide/note-02.txt", 108, 0xC7D5_BAFC),
        ("Tide/note-12.txt", 37, 0x5948_43F3),
    ],
};

const HARBOR: Expected = Expected {
    parts: &["Harbor.z01", "Harbor.z02", "Harbor.zip"],
    entries: 18,
    format: "zip",
    files: &[
        ("Harbor/readings.csv", 2836, 0x7AC4_0002),
        ("Harbor/survey.bin", 126_500, 0xE987_4268),
        ("Harbor/log-16.txt", 72, 0xB672_5042),
    ],
};

/// A folder holding the three fixture sets.
fn sets() -> TempArchive {
    let folder = TempArchive::new(b"");
    fs::remove_file(&folder.path).unwrap();
    fixture_sets(&folder.directory);
    folder
}

fn entry<'a>(snapshot: &'a ArchiveSnapshot, name: &str) -> &'a ArchiveEntry {
    snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == name)
        .unwrap_or_else(|| panic!("{name} is listed"))
}

fn test_all(snapshot: &ArchiveSnapshot) -> Result<TestReport, ArchiveError> {
    test_archive(
        snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

fn extract_all(snapshot: &ArchiveSnapshot, out: &Path) -> Result<ExtractionReport, ArchiveError> {
    let _ = fs::remove_dir_all(out);
    extract_archive(
        snapshot,
        &ExtractionSelection::All,
        out,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

/// Open `path` with the files `chosen` names given for those names, as
/// Choose File… and `--sidecar` give them.
fn open_choosing(path: &Path, chosen: &[(&str, &Path)]) -> Result<ArchiveSnapshot, ArchiveError> {
    let mut sidecars = SidecarPolicy::siblings_of(path);
    for (name, file) in chosen {
        sidecars.approve(
            &SidecarReference::Derived((*name).into()),
            file.to_path_buf(),
        );
    }
    let cancel = CancellationToken::new();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.sidecars = Some(&sidecars);
    builtin_registry().open_request(path, &request)
}

fn invalid(result: Result<ArchiveSnapshot, ArchiveError>) -> String {
    match result {
        Err(ArchiveError::InvalidArchive(reason)) => reason,
        other => panic!("{:?}", other.map(|snapshot| snapshot.entries.len())),
    }
}

/// Each set opens from each of its files and lists what 7-Zip lists: the
/// same entries with the same sizes and CRC-32s, in the ZIP or ZIP64
/// format, read only, with every file counted in the archive's size and
/// in what Info shows.
#[test]
fn info_zip_and_zip4j_sets_open_from_any_file_and_list_what_7_zip_lists() {
    let folder = sets();
    for set in [&FIELD, &TIDE, &HARBOR] {
        let total: u64 = set
            .parts
            .iter()
            .map(|part| fs::metadata(folder.directory.join(part)).unwrap().len())
            .sum();
        for (index, part) in set.parts.iter().enumerate() {
            let path = folder.directory.join(part);
            let snapshot = open_with_limits(&path, &ArchiveLimits::default())
                .unwrap_or_else(|error| panic!("{part}: {error:?}"));
            assert_eq!(snapshot.entries.len(), set.entries, "{part}");
            assert_eq!(snapshot.capabilities().format.id, set.format, "{part}");
            for (name, size, crc) in set.files {
                let listed = entry(&snapshot, name);
                assert_eq!((listed.size, listed.crc32), (*size, *crc), "{part}: {name}");
            }
            assert_eq!(snapshot.archive_bytes(), total, "{part}");
            assert!(!snapshot.capabilities().supports(ArchiveCapability::Rename));
            assert!(
                !snapshot
                    .capabilities()
                    .supports(ArchiveCapability::SaveCopy)
            );
            let reason = snapshot
                .capabilities()
                .read_only_reason(ArchiveCapability::Delete)
                .unwrap_or_default();
            assert!(
                reason.contains(&format!("split into {} volumes", set.parts.len())),
                "{part}: {reason}"
            );
            let properties = archive_properties(
                &snapshot,
                &BTreeSet::new(),
                &BTreeSet::new(),
                &CancellationToken::new(),
            )
            .unwrap();
            assert_eq!(properties.volume_count, Some(set.parts.len() as u32));
            let value = |label: &str| {
                properties
                    .format_details
                    .iter()
                    .find(|detail| detail.label == label)
                    .map(|detail| detail.value.clone())
                    .unwrap_or_default()
            };
            assert_eq!(
                value("Opened from"),
                format!("volume {} ({part})", index + 1)
            );
            // Each file on its own item, sized as Size of all volumes is.
            let files = properties
                .format_details
                .iter()
                .find(|detail| detail.label == "Volume files")
                .unwrap();
            let expected: Vec<String> = set
                .parts
                .iter()
                .enumerate()
                .map(|(number, part)| {
                    let length = fs::metadata(folder.directory.join(part)).unwrap().len();
                    format!(
                        "{}. {part}, {}",
                        number + 1,
                        crate::archive::free_space::size_with_bytes(length)
                    )
                })
                .collect();
            assert_eq!(files.items, expected, "{part}");
            assert_eq!(files.value, expected.join("; "), "{part}");
            assert_eq!(
                value("Size of all volumes"),
                crate::archive::free_space::size_with_bytes(total)
            );
        }
    }
}

/// Preview, Test and Extract read entries whose data runs from one file
/// into the next: stored and deflated, in a set whose directory starts in
/// one file and ends in the next, in a ZIP64 set and in zip4j's.
#[test]
fn preview_test_and_extract_read_entries_across_the_files_of_a_set() {
    let folder = sets();
    for set in [&FIELD, &TIDE, &HARBOR] {
        let snapshot = open_with_limits(
            &folder.directory.join(set.parts[1]),
            &ArchiveLimits::default(),
        )
        .unwrap();
        for (name, size, crc) in set.files {
            let id = entry(&snapshot, name).id;
            let previewed = preview_entry(
                &snapshot,
                id,
                &ArchiveLimits {
                    max_preview_bytes: 1 << 20,
                    ..ArchiveLimits::default()
                },
                &CancellationToken::new(),
            )
            .unwrap_or_else(|error| panic!("{name}: {error:?}"));
            assert_eq!(previewed.bytes.len() as u64, *size, "{name}");
            assert_eq!(crc32fast::hash(&previewed.bytes), *crc, "{name}");
        }
        let report = test_all(&snapshot).unwrap();
        assert_eq!(report.damaged, 0, "{}: {report:?}", set.parts[0]);
        assert_eq!(report.unverified, 0, "{}: {report:?}", set.parts[0]);
        let out = folder.directory.join("out");
        let extracted = extract_all(&snapshot, &out).unwrap();
        assert_eq!(extracted.status, ExtractionStatus::Completed);
        for (name, size, crc) in set.files {
            let bytes = fs::read(out.join(name)).unwrap();
            assert_eq!((bytes.len() as u64, crc32fast::hash(&bytes)), (*size, *crc));
        }
        // The deflated entry that runs from the first file into the second.
        if set.parts[0] == "Field.z01" {
            let readings = fs::read_to_string(out.join("Field Notes/readings.csv")).unwrap();
            assert!(readings.starts_with("time,depth_m,temperature_c\n0000,"));
        }
    }
}

/// An open reads each file of the set under its budget: what it read is
/// charged, every file is held within the set's limit of open handles, and
/// a budget too small for the set refuses it.
#[test]
fn the_open_charges_every_file_of_the_set_to_its_budget() {
    let folder = sets();
    let path = folder.directory.join("Field.z02");
    let cancel = CancellationToken::new();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let request = OpenRequest::new(&policy, &limits, &budget);
    let snapshot = builtin_registry().open_request(&path, &request).unwrap();
    assert_eq!(snapshot.entries.len(), FIELD.entries);
    let usage = budget.usage();
    // The end records, the directory across two files and every local
    // header in all three.
    assert!(usage.read_bytes > 3000, "{usage:?}");
    assert!(budget.open_file_handles() <= source::MAX_OPEN_PARTS);
    let small = TraversalBudget::new(
        TraversalLimits {
            max_read_bytes: 2000,
            ..TraversalLimits::default()
        },
        &cancel,
    );
    let request = OpenRequest::new(&policy, &limits, &small);
    assert!(matches!(
        builtin_registry().open_request(&path, &request),
        Err(ArchiveError::LimitExceeded(_))
    ));
}

/// A missing file is named, as the volume it is, for Choose File… and
/// `--sidecar`: a part before the last from any other, and the last from a
/// part before it. A file chosen for the name opens the set.
#[test]
fn a_missing_file_is_named_and_a_chosen_one_takes_its_place() {
    let folder = sets();
    let elsewhere = folder.directory.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let moved = elsewhere.join("copy of Field.z02");
    fs::rename(folder.directory.join("Field.z02"), &moved).unwrap();
    for part in ["Field.z01", "Field.zip"] {
        match open_with_limits(&folder.directory.join(part), &ArchiveLimits::default()) {
            Err(ArchiveError::MissingSidecar {
                kind, reference, ..
            }) => {
                assert_eq!(
                    (kind.as_str(), reference.as_str()),
                    ("volume 2", "Field.z02")
                );
            }
            other => panic!("{part}: {:?}", other.map(|snapshot| snapshot.entries.len())),
        }
    }
    let snapshot = open_choosing(
        &folder.directory.join("Field.zip"),
        &[("Field.z02", &moved)],
    )
    .unwrap();
    assert_eq!(snapshot.entries.len(), FIELD.entries);
    assert_eq!(test_all(&snapshot).unwrap().damaged, 0);
    fs::rename(&moved, folder.directory.join("Field.z02")).unwrap();

    let last = elsewhere.join("Field.zip");
    fs::rename(folder.directory.join("Field.zip"), &last).unwrap();
    match open_with_limits(
        &folder.directory.join("Field.z01"),
        &ArchiveLimits::default(),
    ) {
        Err(ArchiveError::MissingSidecar {
            kind, reference, ..
        }) => assert_eq!(
            (kind.as_str(), reference.as_str()),
            ("last volume", "Field.zip")
        ),
        other => panic!("{:?}", other.map(|snapshot| snapshot.entries.len())),
    }
    let snapshot =
        open_choosing(&folder.directory.join("Field.z01"), &[("Field.zip", &last)]).unwrap();
    assert_eq!(snapshot.entries.len(), FIELD.entries);
}

/// A file chosen for a part that does not fit the set is refused as the
/// choice, so the user can choose again; a file already read for another
/// part is refused as a cycle.
#[test]
fn a_wrong_file_chosen_for_a_part_is_refused_as_the_choice() {
    let folder = sets();
    let missing = folder.directory.join("Field.z02");
    fs::remove_file(&missing).unwrap();
    let path = folder.directory.join("Field.zip");
    for wrong in ["Harbor.z02", "Tide.z01"] {
        match open_choosing(&path, &[("Field.z02", &folder.directory.join(wrong))]) {
            Err(ArchiveError::SidecarDenied {
                kind,
                reference,
                reason,
                selectable,
                ..
            }) => {
                assert_eq!(
                    (kind.as_str(), reference.as_str()),
                    ("volume 2", "Field.z02")
                );
                assert!(selectable, "{wrong}");
                assert!(
                    reason.contains(wrong) && reason.contains("does not fit"),
                    "{reason}"
                );
            }
            other => panic!(
                "{wrong}: {:?}",
                other.map(|snapshot| snapshot.entries.len())
            ),
        }
    }
    match open_choosing(&path, &[("Field.z02", &folder.directory.join("Field.z01"))]) {
        Err(ArchiveError::SidecarDenied { reason, .. }) => {
            assert!(reason.contains("cycle"), "{reason}");
        }
        other => panic!("{:?}", other.map(|snapshot| snapshot.entries.len())),
    }
}

/// Files in the wrong order, a part repeated in place of another, and a
/// part cut short are named before any entry's data is read, from every
/// file of the set.
#[test]
fn swapped_repeated_and_cut_files_are_named() {
    let folder = sets();
    let path = |name: &str| folder.directory.join(name);
    let original: Vec<Vec<u8>> = FIELD
        .parts
        .iter()
        .map(|part| fs::read(path(part)).unwrap())
        .collect();
    let restore = || {
        for (part, bytes) in FIELD.parts.iter().zip(&original) {
            fs::write(path(part), bytes).unwrap();
        }
    };
    // Each is a damaged split ZIP, from whichever file it is opened, and
    // no file of it is offered to Scan for Entries.
    let from_every_part = |expected: &str| {
        for part in FIELD.parts {
            let reason = invalid(open_with_limits(&path(part), &ArchiveLimits::default()));
            assert!(reason.contains(expected), "{part}: {reason}");
            let failure = diagnose(&path(part));
            assert_eq!(
                failure,
                OpenFailure::BrokenArchive {
                    format: "split ZIP",
                    problem: reason
                },
                "{part}"
            );
            assert!(!failure.can_scan());
            assert_eq!(failure.exit_code(), 9);
            assert_eq!(failure.summary(part), format!("“{part}” is damaged."));
        }
    };

    fs::write(path("Field.z01"), &original[1]).unwrap();
    fs::write(path("Field.z02"), &original[0]).unwrap();
    from_every_part(
        "volume 2 (“Field.z02”) starts as a split ZIP's first volume does, and volume 1 (“Field.z01”) does not: the volumes are out of order",
    );
    restore();

    // The last two files' places swapped: the last has no end record.
    fs::write(path("Field.z02"), &original[2]).unwrap();
    fs::write(path("Field.zip"), &original[1]).unwrap();
    for part in ["Field.z01", "Field.z02"] {
        let reason = invalid(open_with_limits(&path(part), &ArchiveLimits::default()));
        assert!(
            reason.contains("the last volume “Field.zip” has no ZIP end record"),
            "{part}: {reason}"
        );
    }
    restore();

    fs::write(path("Field.z02"), &original[0]).unwrap();
    from_every_part("volume 2 (“Field.z02”) starts as a split ZIP's first volume does");
    restore();

    // The first file ends inside readings.csv's data.
    fs::write(path("Field.z01"), &original[0][..original[0].len() - 100]).unwrap();
    from_every_part(
        "volume 1 (“Field.z01”) is 100 bytes short of the data of “Field Notes/readings.csv”",
    );
    restore();

    // The second file holds the start of the directory.
    fs::write(path("Field.z02"), &original[1][..original[1].len() - 100]).unwrap();
    from_every_part("the central directory starts in volume 2 (“Field.z02”) and does not end");
    restore();

    // A second file cut before the directory starts.
    fs::write(path("Field.z02"), &original[1][..60_000]).unwrap();
    from_every_part("volume 2 (“Field.z02”) ends before byte 64636");
    restore();

    // The last file cut short has no end record: from another file it is
    // named; alone it is not taken for a set's last file.
    fs::write(path("Field.zip"), &original[2][..original[2].len() - 10]).unwrap();
    for part in ["Field.z01", "Field.z02"] {
        let reason = invalid(open_with_limits(&path(part), &ArchiveLimits::default()));
        assert!(
            reason.contains("the last volume “Field.zip” has no ZIP end record"),
            "{reason}"
        );
    }
    restore();

    // zip4j's set, with its first two files swapped.
    let harbor: Vec<Vec<u8>> = ["Harbor.z01", "Harbor.z02"]
        .iter()
        .map(|part| fs::read(path(part)).unwrap())
        .collect();
    fs::write(path("Harbor.z01"), &harbor[1]).unwrap();
    fs::write(path("Harbor.z02"), &harbor[0]).unwrap();
    let reason = invalid(open_with_limits(
        &path("Harbor.zip"),
        &ArchiveLimits::default(),
    ));
    assert!(reason.contains("(“Harbor.z0"), "{reason}");
}

/// A file of the set replaced while the set is open fails the next read
/// with `SourceChanged`: a copy with the same bytes and time renamed over
/// it, during the open and after it, before Test and Extract.
#[test]
fn a_file_replaced_during_the_open_or_a_read_fails_with_source_changed() {
    let folder = sets();
    let replace = |name: &str| {
        let path = folder.directory.join(name);
        let copy = folder.directory.join("copy");
        fs::copy(&path, &copy).unwrap();
        let modified = fs::metadata(&path).unwrap().modified().unwrap();
        File::options()
            .write(true)
            .open(&copy)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        fs::rename(&copy, &path).unwrap();
    };
    let snapshot = open_with_limits(
        &folder.directory.join("Field.z02"),
        &ArchiveLimits::default(),
    )
    .unwrap();
    replace("Field.z01");
    assert!(matches!(
        test_all(&snapshot),
        Err(ArchiveError::SourceChanged)
    ));
    let out = folder.directory.join("out");
    assert!(matches!(
        extract_all(&snapshot, &out),
        Err(ArchiveError::SourceChanged)
    ));
    assert_eq!(
        snapshot
            .session
            .verify_metadata(&ArchiveLimits::default(), &CancellationToken::new()),
        Err(ArchiveError::SourceChanged)
    );

    // Replaced once the provider starts reading the set.
    let replaced = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let sink = {
        let replaced = std::sync::Arc::clone(&replaced);
        let folder = folder.directory.clone();
        OpenProgressSink::new(move |_| {
            if !replaced.swap(true, Ordering::SeqCst) {
                let path = folder.join("Field.zip");
                let copy = folder.join("copy during the open");
                fs::copy(&path, &copy).unwrap();
                fs::rename(&copy, &path).unwrap();
            }
        })
    };
    let opened = open_archive_with_progress(
        &folder.directory.join("Field.z01"),
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
        None,
        &sink,
    );
    assert!(replaced.load(Ordering::SeqCst));
    assert!(
        matches!(opened, Err(ArchiveError::SourceChanged)),
        "{:?}",
        opened.map(|snapshot| snapshot.entries.len())
    );
}

/// What the opens on a thread did while an [`on_opens`] guard was held.
#[cfg(target_os = "macos")]
#[derive(Default)]
struct Opens {
    /// Files opened before an attempt failed on a change, and after.
    before: AtomicUsize,
    after: AtomicUsize,
    changes: AtomicUsize,
}

/// Count the files the opens on this thread open, and run `change` on the
/// first open of a file named `name`, until the guard is dropped.
#[cfg(target_os = "macos")]
fn on_opens(
    name: &'static str,
    change: impl Fn(&Path) + 'static,
) -> (std::sync::Arc<Opens>, source::OpenStepGuard) {
    let opens = std::sync::Arc::new(Opens::default());
    let seen = std::sync::Arc::clone(&opens);
    let changed_once = std::sync::atomic::AtomicBool::new(false);
    let guard = source::on_open_step_for_tests(move |step| match step {
        source::OpenStep::Opened(path) => {
            if seen.changes.load(Ordering::SeqCst) == 0 {
                seen.before.fetch_add(1, Ordering::SeqCst);
            } else {
                seen.after.fetch_add(1, Ordering::SeqCst);
            }
            if path.file_name() == Some(std::ffi::OsStr::new(name))
                && !changed_once.swap(true, Ordering::SeqCst)
            {
                change(path);
            }
        }
        source::OpenStep::Changed => {
            seen.changes.fetch_add(1, Ordering::SeqCst);
        }
    });
    (opens, guard)
}

/// Launch Services stamps each file it hands to an application, which
/// moves its change time. A set whose other file Launch Services records
/// while the open reads it is read again, every file of it, and opens. A
/// directory the first reading wrote to a private file is removed.
#[cfg(target_os = "macos")]
#[test]
fn launch_services_record_on_another_file_of_the_set_reads_the_set_again() {
    let folder = sets();
    // Names of their own, so the directory's private file is this test's.
    for part in FIELD.parts {
        fs::rename(
            folder.directory.join(part),
            folder
                .directory
                .join(part.replacen("Field", "Restamped", 1)),
        )
        .unwrap();
    }
    let selected = folder.directory.join("Restamped.z01");
    let spool = "Restamped.zip directory";
    for in_file in [false, true] {
        let _tail = in_file.then(TailInFile::set);
        // How many files one reading opens.
        let (plain, guard) = on_opens("Restamped.zip", |_| {});
        drop(open_with_limits(&selected, &ArchiveLimits::default()).unwrap());
        drop(guard);
        let once = plain.before.load(Ordering::SeqCst);
        assert!(once >= FIELD.parts.len(), "{once}");

        let (opens, guard) = on_opens("Restamped.zip", record_open);
        let opened = open_with_limits(&selected, &ArchiveLimits::default());
        drop(guard);
        let snapshot = opened.unwrap_or_else(|error| panic!("{in_file}: {error:?}"));
        assert_eq!(opens.changes.load(Ordering::SeqCst), 1, "{in_file}");
        // The second reading opened every file the first one would have.
        assert_eq!(opens.after.load(Ordering::SeqCst), once, "{in_file}");
        assert_eq!(snapshot.entries.len(), FIELD.entries, "{in_file}");
        assert_eq!(
            snapshot
                .session
                .verify_metadata(&ArchiveLimits::default(), &CancellationToken::new()),
            Ok(()),
            "{in_file}"
        );
        // Only the second reading's directory is left, and it goes with
        // the set.
        assert_eq!(session_files(spool), usize::from(in_file), "{in_file}");
        drop(snapshot);
        assert_eq!(session_files(spool), 0, "{in_file}");
    }
}

/// Launch Services' record of the open can land just after the open
/// returns. A set whose selected file and another file it recorded then
/// still lists, tests and checks its directory. Elsewhere a change of
/// status is a change.
#[test]
fn launch_services_record_just_after_a_set_opens_keeps_its_snapshot() {
    let folder = sets();
    let selected = folder.directory.join("Field.z01");
    let snapshot = open_with_limits(&selected, &ArchiveLimits::default()).unwrap();
    record_open(&selected);
    record_open(&folder.directory.join("Field.zip"));
    let verified = snapshot
        .session
        .verify_metadata(&ArchiveLimits::default(), &CancellationToken::new());
    if !RECORDS_OPENS {
        assert_eq!(verified, Err(ArchiveError::SourceChanged));
        return;
    }
    assert_eq!(verified, Ok(()));
    let report = test_all(&snapshot).unwrap();
    assert_eq!(report.outcome, TestOutcome::Verified, "{report:?}");
    assert_eq!(report.damaged, 0, "{report:?}");
    snapshot.check_backing().unwrap();
}

/// A set read again charges its rewritten directory to the traversal once:
/// what a failed reading charged is given back, so an open read again
/// fits the metadata limit that a single open fits. Two directories and
/// the entries' metadata of the Field set pass 5,322 bytes; one of each
/// does not.
#[cfg(target_os = "macos")]
#[test]
fn a_set_read_again_charges_its_directory_once() {
    let folder = sets();
    let path = folder.directory.join("Field.z01");
    let cancel = CancellationToken::new();
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let open = |budget: &TraversalBudget| {
        builtin_registry().open_request(&path, &OpenRequest::new(&policy, &limits, budget))
    };
    let unlimited = TraversalBudget::new(TraversalLimits::default(), &cancel);
    drop(open(&unlimited).unwrap());
    let once = unlimited.usage().metadata_bytes;
    assert!(once < 5_322, "{once}");

    let limited = TraversalBudget::new(
        TraversalLimits {
            max_metadata_bytes: 5_322,
            ..TraversalLimits::default()
        },
        &cancel,
    );
    let (opens, guard) = on_opens("Field.zip", record_open);
    let opened = open(&limited);
    drop(guard);
    assert_eq!(opens.changes.load(Ordering::SeqCst), 1);
    assert_eq!(
        opened.map(|snapshot| snapshot.entries.len()),
        Ok(FIELD.entries)
    );
    assert_eq!(limited.usage().metadata_bytes, once);
}

/// Reopening a set, as the desktop's Reopen does, reads it again from the
/// file it was opened from; a file of it replaced by another set's makes
/// the reopen a change.
#[test]
fn a_set_reopens_from_the_file_it_was_opened_from() {
    let folder = sets();
    for part in FIELD.parts {
        let snapshot =
            open_with_limits(&folder.directory.join(part), &ArchiveLimits::default()).unwrap();
        let reopened = revalidate_archive(
            &snapshot,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap_or_else(|error| panic!("{part}: {error:?}"));
        assert_eq!(
            reopened.metadata_revision, snapshot.metadata_revision,
            "{part}"
        );
        assert_eq!(reopened.entries.len(), FIELD.entries);
    }
    let snapshot = open_with_limits(
        &folder.directory.join("Field.z01"),
        &ArchiveLimits::default(),
    )
    .unwrap();
    let other = folder.directory.join("other");
    fs::copy(folder.directory.join("Harbor.z02"), &other).unwrap();
    fs::rename(&other, folder.directory.join("Field.z02")).unwrap();
    assert_eq!(
        revalidate_archive(
            &snapshot,
            &ArchiveLimits::default(),
            &CancellationToken::new()
        )
        .err(),
        Some(ArchiveError::SourceChanged)
    );
}

/// A set ArcForge builds itself, as `zip -s` lays one out, opens too: the
/// spanning signature starts the first file, the first file's data runs on
/// into the second, which holds the second file, and the last holds the
/// directory.
#[test]
fn a_hand_built_set_opens_and_previews_from_each_file() {
    let file = TempArchive::new(b"");
    let parts = split_zip_set(&file.directory);
    for part in &parts {
        let snapshot = open_with_limits(part, &ArchiveLimits::default()).unwrap();
        assert_eq!(snapshot.entries.len(), 2);
        assert_eq!(preview(&snapshot, 0).bytes, b"time,depth\n".repeat(30));
        assert_eq!(preview(&snapshot, 1).bytes, b"calm water\n".repeat(5));
    }
}

/// A local header for a stored, unencrypted `name` holding `data`.
fn local_header(name: &[u8], data: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    push32(&mut bytes, 0x0403_4b50);
    push16(&mut bytes, 20);
    push16(&mut bytes, 0);
    push16(&mut bytes, 0);
    push16(&mut bytes, 0);
    push16(&mut bytes, 0x5821);
    push32(&mut bytes, crc32fast::hash(data));
    push32(&mut bytes, u32_len(data));
    push32(&mut bytes, u32_len(data));
    push16(&mut bytes, u16_len(name));
    push16(&mut bytes, 0);
    bytes.extend_from_slice(name);
    bytes
}

/// A central-directory record for a stored `name` whose local header is
/// at `offset` of disk `disk`.
fn central_record(name: &[u8], data: &[u8], disk: u16, offset: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    push32(&mut bytes, 0x0201_4b50);
    push16(&mut bytes, 0x0314);
    push16(&mut bytes, 20);
    push16(&mut bytes, 0);
    push16(&mut bytes, 0);
    push16(&mut bytes, 0);
    push16(&mut bytes, 0x5821);
    push32(&mut bytes, crc32fast::hash(data));
    push32(&mut bytes, u32_len(data));
    push32(&mut bytes, u32_len(data));
    push16(&mut bytes, u16_len(name));
    push16(&mut bytes, 0);
    push16(&mut bytes, 0);
    push16(&mut bytes, disk);
    push16(&mut bytes, 0);
    push32(&mut bytes, 0);
    push32(&mut bytes, offset);
    bytes.extend_from_slice(name);
    bytes
}

/// A split ZIP of two stored files in three parts, `Notes.z01`,
/// `Notes.z02` and `Notes.zip`, laid out as Info-ZIP's `zip -s` writes
/// one: the spanning signature starts the first part, the first file's
/// data runs on into the second, which holds the second file, and the
/// last part holds the central directory, whose end record names its own
/// disk, the third, as the one the directory starts on.
fn split_zip_set(folder: &Path) -> [PathBuf; 3] {
    let first = (
        b"Field Notes/readings.csv".as_slice(),
        b"time,depth\n".repeat(30),
    );
    let second = (
        b"Field Notes/notes.txt".as_slice(),
        b"calm water\n".repeat(5),
    );
    let mut stream = b"PK\x07\x08".to_vec();
    let first_offset = stream.len();
    stream.extend(local_header(first.0, &first.1));
    stream.extend_from_slice(&first.1);
    let second_offset = stream.len();
    stream.extend(local_header(second.0, &second.1));
    stream.extend_from_slice(&second.1);
    // The first part ends inside the first file's data.
    let cut = 160;
    assert!(first_offset < cut && cut < second_offset);
    let mut directory = central_record(first.0, &first.1, 0, u32::try_from(first_offset).unwrap());
    directory.extend(central_record(
        second.0,
        &second.1,
        1,
        u32::try_from(second_offset - cut).unwrap(),
    ));
    let mut last = directory.clone();
    push32(&mut last, 0x0605_4b50);
    push16(&mut last, 2);
    push16(&mut last, 2);
    push16(&mut last, 2);
    push16(&mut last, 2);
    push32(&mut last, u32_len(&directory));
    push32(&mut last, 0);
    push16(&mut last, 0);
    let parts = [
        folder.join("Notes.z01"),
        folder.join("Notes.z02"),
        folder.join("Notes.zip"),
    ];
    fs::write(&parts[0], &stream[..cut]).unwrap();
    fs::write(&parts[1], &stream[cut..]).unwrap();
    fs::write(&parts[2], last).unwrap();
    parts
}

fn refused_as_split_zip(path: &Path) {
    let name = path.file_name().unwrap().to_string_lossy();
    match open_with_limits(path, &ArchiveLimits::default()) {
        Err(ArchiveError::UnsupportedLayout(UnsupportedLayout::SplitZip)) => {}
        other => panic!("{name}: {:?}", other.map(|snapshot| snapshot.entries.len())),
    }
    let failure = diagnose(path);
    assert_eq!(
        failure,
        OpenFailure::UnsupportedLayout {
            layout: UnsupportedLayout::SplitZip
        },
        "{name}"
    );
    // Nothing offers to read one file of the set as a damaged ZIP.
    assert!(!failure.can_scan(), "{name}");
    assert_eq!(failure.exit_code(), 7, "{name}");
    assert_eq!(
        failure.summary(&name),
        format!(
            "“{name}” is part of a split ZIP archive, which ArcForge opens only from its own files in a folder."
        )
    );
    assert!(
        failure.explanation().contains("open any of them there"),
        "{name}"
    );
}

/// `path` asks for the set's file `reference` as the volume `kind`.
fn missing(path: &Path, kind: &str, reference: &str) {
    match open_with_limits(path, &ArchiveLimits::default()) {
        Err(ArchiveError::MissingSidecar {
            kind: missing_kind,
            reference: missing_reference,
            ..
        }) => assert_eq!(
            (missing_kind.as_str(), missing_reference.as_str()),
            (kind, reference),
            "{}",
            path.display()
        ),
        other => panic!(
            "{}: {:?}",
            path.display(),
            other.map(|snapshot| snapshot.entries.len())
        ),
    }
}

/// A split ZIP's files joined end to end are no ZIP of one file: the
/// joined file's end record asks for the set's other files by its own
/// name, and Scan for Entries does not take the first file for a damaged
/// ZIP. A file without the spanning signature still names its other disks.
#[test]
fn a_split_zips_files_joined_are_not_read_as_one_zip() {
    let file = TempArchive::new(b"");
    let parts = split_zip_set(&file.directory);
    assert!(matches!(
        scan(&parts[0]),
        Err(ArchiveError::UnsupportedLayout(UnsupportedLayout::SplitZip))
    ));
    let joined = file.directory.join("Joined.zip");
    let bytes: Vec<u8> = parts
        .iter()
        .flat_map(|part| fs::read(part).unwrap())
        .collect();
    fs::write(&joined, &bytes).unwrap();
    missing(&joined, "volume 1", "Joined.z01");
    let unmarked = file.directory.join("Unmarked.zip");
    fs::write(&unmarked, &bytes[4..]).unwrap();
    missing(&unmarked, "volume 1", "Unmarked.z01");
    // Named otherwise, its other files cannot be found.
    let other = file.directory.join("Joined.bin");
    fs::write(&other, &bytes).unwrap();
    refused_as_split_zip(&other);
}

/// A ZIP whose end record or ZIP64 locator names a disk other than the
/// first is a split ZIP's last file: it asks for the set's other files
/// when it says how many there are, and is refused as a split ZIP's file
/// when its records do not, rather than read as a damaged ZIP or as one
/// with its directory where it says.
#[test]
fn an_end_record_or_zip64_locator_naming_another_disk_is_a_split_zips_last_file() {
    let plain = zip_fixture(&[EntryFixture::stored(b"notes.txt", b"calm water")], b"");
    assert_eq!(TempArchive::new(&plain.bytes).open().entries.len(), 1);
    // This disk says the set has two.
    let mut bytes = plain.bytes.clone();
    bytes[plain.eocd_offset + 4..plain.eocd_offset + 6].copy_from_slice(&1_u16.to_le_bytes());
    missing(&TempArchive::new(&bytes).path, "volume 1", "fixture.z01");
    // The disk the directory starts on, beside this disk 0.
    let mut bytes = plain.bytes.clone();
    bytes[plain.eocd_offset + 6..plain.eocd_offset + 8].copy_from_slice(&1_u16.to_le_bytes());
    refused_as_split_zip(&TempArchive::new(&bytes).path);
    let zip64 = zip64_fixture();
    assert_eq!(TempArchive::new(&zip64.bytes).open().entries.len(), 1);
    let locator = zip64.eocd_offset - 20;
    // The disk with the ZIP64 end record, then the number of disks.
    for (field, value) in [(4, 1_u32), (16, 2)] {
        let mut bytes = zip64.bytes.clone();
        bytes[locator + field..locator + field + 4].copy_from_slice(&value.to_le_bytes());
        refused_as_split_zip(&TempArchive::new(&bytes).path);
    }
}

fn not_an_archive(path: &Path) {
    let name = path.file_name().unwrap().to_string_lossy();
    let failure = diagnose(path);
    assert!(
        matches!(failure, OpenFailure::NotArchive { .. }),
        "{name}: {failure:?}"
    );
    assert_eq!(failure.exit_code(), 6, "{name}");
}

/// A `.zNN` name shows a split ZIP only beside another file of the set:
/// another `.zNN` of the same name, or a `.zip` whose end record names
/// another disk. A lone `game.z64` or `snapshot.z80`, or a `game.z64`
/// beside a ZIP of one disk of the same name, is not an archive; so is the
/// middle file of a split ZIP alone, which neither starts nor ends as one.
/// Beside another file of its set, the middle file asks for the one that
/// is missing.
#[test]
fn a_z_number_name_shows_a_split_zip_only_beside_another_file_of_the_set() {
    let file = TempArchive::new(b"");
    let rom = file.directory.join("game.z64");
    fs::write(&rom, b"\x80\x37\x12\x40 a cartridge image").unwrap();
    let snapshot = file.directory.join("snapshot.z80");
    fs::write(&snapshot, b"a ZX Spectrum snapshot").unwrap();
    not_an_archive(&rom);
    not_an_archive(&snapshot);
    let one_disk = zip_fixture(&[EntryFixture::stored(b"game.z64", b"cartridge")], b"");
    fs::write(file.directory.join("game.zip"), &one_disk.bytes).unwrap();
    not_an_archive(&rom);

    let set = file.directory.join("set");
    fs::create_dir(&set).unwrap();
    let [first, middle, last] = split_zip_set(&set);
    let (first_bytes, last_bytes) = (fs::read(&first).unwrap(), fs::read(&last).unwrap());
    fs::remove_file(&first).unwrap();
    missing(&middle, "volume 1", "Notes.z01");
    fs::remove_file(&last).unwrap();
    fs::write(&first, &first_bytes).unwrap();
    missing(&middle, "last volume", "Notes.zip");
    fs::remove_file(&first).unwrap();
    not_an_archive(&middle);
    // The last file is found by its name in any case.
    fs::write(set.join("NOTES.ZIP"), &last_bytes).unwrap();
    missing(&middle, "volume 1", "Notes.z01");
    fs::write(&first, &first_bytes).unwrap();
    assert_eq!(
        open_with_limits(&middle, &ArchiveLimits::default())
            .unwrap()
            .entries
            .len(),
        2
    );
}

/// A ZIP64 archive whose locator counts no disks, as some writers store
/// it, is one file, and it opens as in Python's zipfile and 7-Zip.
#[test]
fn a_zip64_locator_that_counts_no_disks_is_one_file() {
    let zip64 = zip64_fixture();
    let locator = zip64.eocd_offset - 20;
    let mut bytes = zip64.bytes;
    bytes[locator + 16..locator + 20].copy_from_slice(&0_u32.to_le_bytes());
    let archive = TempArchive::new(&bytes);
    let snapshot = archive.open();
    assert_eq!(snapshot.entries.len(), 1);
    assert_eq!(preview(&snapshot, 0).bytes, b"small ZIP64 payload");
}

/// In the end records of a ZIP of one file, a placeholder or damage where
/// a disk number belongs, and an entry count on this disk that differs
/// from the total, are damage: the open says the ZIP is damaged and offers
/// Scan for Entries, which lists the entry. Only a number that names
/// another disk makes a file part of a split ZIP.
#[test]
fn damaged_disk_fields_or_entry_counts_are_damage_that_the_scan_reads_past() {
    let plain = zip_fixture(&[EntryFixture::stored(b"notes.txt", b"calm water")], b"");
    let zip64 = zip64_fixture();
    let locator = zip64.eocd_offset - 20;
    let record = locator - 56;
    let patched = |fixture: &ZipFixture, at: usize, value: &[u8]| {
        let mut bytes = fixture.bytes.clone();
        bytes[at..at + value.len()].copy_from_slice(value);
        bytes
    };
    let cases = [
        (
            "this disk is a placeholder without ZIP64",
            patched(&plain, plain.eocd_offset + 4, &u16::MAX.to_le_bytes()),
        ),
        (
            "the directory's disk is a placeholder without ZIP64",
            patched(&plain, plain.eocd_offset + 6, &u16::MAX.to_le_bytes()),
        ),
        (
            "the entries on this disk differ from the total",
            patched(&plain, plain.eocd_offset + 8, &2_u16.to_le_bytes()),
        ),
        (
            "the ZIP64 locator's disk is damaged",
            patched(&zip64, locator + 4, &u32::MAX.to_le_bytes()),
        ),
        (
            "the ZIP64 locator's count of disks is damaged",
            patched(&zip64, locator + 16, &u32::MAX.to_le_bytes()),
        ),
        (
            "the ZIP64 record's disk is damaged",
            patched(&zip64, record + 16, &u32::MAX.to_le_bytes()),
        ),
        (
            "the ZIP64 record's directory disk is damaged",
            patched(&zip64, record + 20, &0xFFFF_u32.to_le_bytes()),
        ),
        (
            "the ZIP64 entries on this disk differ from the total",
            patched(&zip64, record + 24, &2_u64.to_le_bytes()),
        ),
    ];
    for (case, bytes) in cases {
        let archive = TempArchive::new(&bytes);
        match open_with_limits(&archive.path, &ArchiveLimits::default()) {
            Err(ArchiveError::InvalidArchive(_)) => {}
            other => panic!("{case}: {:?}", other.map(|snapshot| snapshot.entries.len())),
        }
        let failure = diagnose(&archive.path);
        assert!(
            matches!(failure, OpenFailure::Damaged { .. }),
            "{case}: {failure:?}"
        );
        assert!(failure.can_scan(), "{case}");
        assert_eq!(failure.exit_code(), 9, "{case}");
        let scanned = scan(&archive.path).unwrap_or_else(|error| panic!("{case}: {error}"));
        assert_eq!(scanned.entries.len(), 1, "{case}");
    }
}

/// A ZIP of one file that starts with the spanning signature and whose end
/// record names only its own disk is not a split ZIP. As any ZIP with
/// bytes before its first entry, it is reported damaged with Scan for
/// Entries offered, and the scan reads its entry after the signature;
/// 7-Zip reads the four bytes as a stub. Without an end record, a file
/// that starts so is a split ZIP's first file, which named `.zip` is not
/// taken for a set's last file.
#[test]
fn a_zip_that_starts_with_the_spanning_signature_and_names_one_disk_is_not_split() {
    let (name, data) = (b"notes.txt".as_slice(), b"calm water".as_slice());
    let mut bytes = b"PK\x07\x08".to_vec();
    let offset = u32_len(&bytes);
    bytes.extend(local_header(name, data));
    bytes.extend_from_slice(data);
    let directory = central_record(name, data, 0, offset);
    let directory_offset = u32_len(&bytes);
    bytes.extend_from_slice(&directory);
    push32(&mut bytes, 0x0605_4b50);
    push16(&mut bytes, 0);
    push16(&mut bytes, 0);
    push16(&mut bytes, 1);
    push16(&mut bytes, 1);
    push32(&mut bytes, u32_len(&directory));
    push32(&mut bytes, directory_offset);
    push16(&mut bytes, 0);
    let archive = TempArchive::new(&bytes);
    let failure = diagnose(&archive.path);
    assert_eq!(
        failure,
        OpenFailure::Damaged {
            problem: "self-extracting or prefixed ZIP archives".into()
        }
    );
    assert!(failure.can_scan());
    assert_eq!(failure.exit_code(), 9);
    let scanned = scan(&archive.path).unwrap();
    assert_eq!(scanned.entries.len(), 1);
    assert_eq!(scanned.entries[0].name.display, "notes.txt");
    assert_eq!(preview(&scanned, 0).bytes, data);

    let first = TempArchive::new(&bytes[..bytes.len() - 22]);
    refused_as_split_zip(&first.path);
    assert!(matches!(
        scan(&first.path),
        Err(ArchiveError::UnsupportedLayout(UnsupportedLayout::SplitZip))
    ));
}

/// Two ZIPs end to end are not a split ZIP: the end record of the second
/// names the first disk, and its directory is not where it says. The file
/// is refused as damaged, with that reason, and the entries of neither are
/// listed. A ZIP64 archive end to end with another is refused the same way.
#[test]
fn concatenated_zips_are_refused_as_damaged_and_never_as_a_split_zip() {
    let one = zip_fixture(&[EntryFixture::stored(b"one.txt", b"first archive")], b"");
    let two = zip_fixture(&[EntryFixture::stored(b"two.txt", b"second archive")], b"");
    let file = TempArchive::new(&[one.bytes.clone(), two.bytes].concat());
    match open_with_limits(&file.path, &ArchiveLimits::default()) {
        Err(ArchiveError::Unsupported(reason)) => {
            assert_eq!(
                reason,
                "central directory must end immediately at the ZIP footer"
            );
        }
        other => panic!("{:?}", other.map(|snapshot| snapshot.entries.len())),
    }
    assert_eq!(
        diagnose(&file.path),
        OpenFailure::Damaged {
            problem: "central directory must end immediately at the ZIP footer".into()
        }
    );
    let file = TempArchive::new(&[one.bytes, zip64_fixture().bytes].concat());
    let failure = diagnose(&file.path);
    assert!(
        matches!(failure, OpenFailure::Damaged { .. }),
        "{failure:?}"
    );
}

/// How many private folders of the process session hold a file `name`.
fn session_files(name: &str) -> usize {
    let session = crate::archive::temporary::process_session().unwrap();
    fs::read_dir(session.path())
        .unwrap()
        .filter(|folder| folder.as_ref().unwrap().path().join(name).exists())
        .count()
}

/// Write the rewritten directories of the sets this thread opens to a
/// private file until the value drops.
struct TailInFile;

impl TailInFile {
    fn set() -> Self {
        crate::archive::source::split_zip::tail_in_memory_for_tests(Some(0));
        Self
    }
}

impl Drop for TailInFile {
    fn drop(&mut self) {
        crate::archive::source::split_zip::tail_in_memory_for_tests(None);
    }
}

/// A rewritten directory written to a private file reads as one kept in
/// memory: each set lists, previews, tests, extracts and reopens the same,
/// the file is in the process session while the set is open and goes with
/// it, and a set replaced since still fails as changed.
#[test]
fn a_directory_rewritten_to_a_private_file_reads_as_one_in_memory() {
    let folder = sets();
    // Only this thread writes directories this small to a file, so the
    // private file of each set name is this test's.
    for set in [&FIELD, &TIDE, &HARBOR] {
        let parts = set.parts;
        let spool = format!("{} directory", parts[parts.len() - 1]);
        let in_memory =
            open_with_limits(&folder.directory.join(parts[1]), &ArchiveLimits::default()).unwrap();
        assert_eq!(session_files(&spool), 0);
        let _tail = TailInFile::set();
        for part in parts {
            let snapshot =
                open_with_limits(&folder.directory.join(part), &ArchiveLimits::default())
                    .unwrap_or_else(|error| panic!("{part}: {error:?}"));
            assert_eq!(session_files(&spool), 1, "{part}");
            assert_eq!(
                snapshot.metadata_revision, in_memory.metadata_revision,
                "{part}"
            );
            assert_eq!(snapshot.entries.len(), set.entries, "{part}");
            for (name, size, crc) in set.files {
                let id = entry(&snapshot, name).id;
                let previewed = preview_entry(
                    &snapshot,
                    id,
                    &ArchiveLimits {
                        max_preview_bytes: 1 << 20,
                        ..ArchiveLimits::default()
                    },
                    &CancellationToken::new(),
                )
                .unwrap_or_else(|error| panic!("{part}: {name}: {error:?}"));
                assert_eq!(
                    (
                        previewed.bytes.len() as u64,
                        crc32fast::hash(&previewed.bytes)
                    ),
                    (*size, *crc),
                    "{part}: {name}"
                );
            }
            let report = test_all(&snapshot).unwrap();
            assert_eq!((report.damaged, report.unverified), (0, 0), "{part}");
            let out = folder.directory.join("out");
            let extracted = extract_all(&snapshot, &out).unwrap();
            assert_eq!(extracted.status, ExtractionStatus::Completed, "{part}");
            let reopened = revalidate_archive(
                &snapshot,
                &ArchiveLimits::default(),
                &CancellationToken::new(),
            )
            .unwrap_or_else(|error| panic!("{part}: {error:?}"));
            assert_eq!(reopened.metadata_revision, in_memory.metadata_revision);
            drop(reopened);
            drop(snapshot);
            assert_eq!(session_files(&spool), 0, "{part}");
        }
    }
    let _tail = TailInFile::set();
    let snapshot = open_with_limits(
        &folder.directory.join("Field.z01"),
        &ArchiveLimits::default(),
    )
    .unwrap();
    let copy = folder.directory.join("copy");
    fs::copy(folder.directory.join("Field.z02"), &copy).unwrap();
    fs::rename(&copy, folder.directory.join("Field.z02")).unwrap();
    assert!(matches!(
        test_all(&snapshot),
        Err(ArchiveError::SourceChanged)
    ));
}

/// A set whose central directory passes 64 MiB, all the memory an open
/// holds for its buffers, opens from each of its files, as a ZIP of one
/// file with such a directory does: the rewritten directory is written to
/// a private file. Its records' comments are holes, so the files take
/// little disk. A background open, whose limits stop at 32 MiB of
/// directory, refuses it by that limit.
#[test]
fn a_set_whose_directory_passes_64_mib_opens_from_each_of_its_files() {
    // The ZIP provider copies a directory this large to a private file too.
    let _serial = super::user_started::SPILLS
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    const COUNT: usize = 1040;
    const COMMENT: u16 = 65_000;
    let file = TempArchive::new(b"");
    let folder = &file.directory;
    let mut entries = b"PK\x07\x08".to_vec();
    let mut records = Vec::new();
    for index in 0..COUNT {
        let name = format!("f{index:04}");
        let offset = u32_len(&entries);
        entries.extend(local_header(name.as_bytes(), b""));
        let mut record = central_record(name.as_bytes(), b"", 0, offset);
        record[32..34].copy_from_slice(&COMMENT.to_le_bytes());
        records.push(record);
    }
    fs::write(folder.join("Atlas.z01"), &entries).unwrap();
    // Half the records in the second file and half in the last, each
    // followed by its comment as a hole of zeros.
    let write_records = |path: &Path, records: &[Vec<u8>]| -> File {
        let mut out = File::create(path).unwrap();
        for record in records {
            out.write_all(record).unwrap();
            out.seek(SeekFrom::Current(i64::from(COMMENT))).unwrap();
        }
        let end = out.stream_position().unwrap();
        out.set_len(end).unwrap();
        out
    };
    let (first, second) = records.split_at(COUNT / 2);
    write_records(&folder.join("Atlas.z02"), first);
    let mut last = write_records(&folder.join("Atlas.zip"), second);
    let size = COUNT as u64 * (46 + 5 + u64::from(COMMENT));
    assert!(size > 64 << 20, "{size}");
    let mut end = Vec::new();
    push32(&mut end, 0x0605_4b50);
    push16(&mut end, 2);
    push16(&mut end, 1);
    push16(&mut end, u16::try_from(second.len()).unwrap());
    push16(&mut end, u16::try_from(COUNT).unwrap());
    push32(&mut end, u32::try_from(size).unwrap());
    push32(&mut end, 0);
    push16(&mut end, 0);
    last.write_all(&end).unwrap();
    drop(last);
    for part in ["Atlas.z01", "Atlas.z02", "Atlas.zip"] {
        let path = folder.join(part);
        let snapshot = open_with_limits(&path, &ArchiveLimits::user_started())
            .unwrap_or_else(|error| panic!("{part}: {error:?}"));
        assert_eq!(snapshot.entries.len(), COUNT, "{part}");
        assert_eq!(entry(&snapshot, "f1039").size, 0, "{part}");
        assert_eq!(session_files("Atlas.zip directory"), 1, "{part}");
        // Each operation checks the whole directory again, so one file's
        // set is enough to show that it previews and tests.
        if part == "Atlas.zip" {
            // A background preview's limits refuse a directory this
            // large, as for a ZIP of one file.
            let previewed = preview_entry(
                &snapshot,
                entry(&snapshot, "f1039").id,
                &ArchiveLimits::user_started(),
                &CancellationToken::new(),
            )
            .unwrap();
            assert!(previewed.bytes.is_empty());
            let report = test_all(&snapshot).unwrap();
            assert_eq!((report.damaged, report.unverified), (0, 0));
        }
        drop(snapshot);
        assert_eq!(session_files("Atlas.zip directory"), 0, "{part}");
    }
    match open_with_limits(&folder.join("Atlas.z02"), &ArchiveLimits::default()) {
        Err(ArchiveError::LimitExceeded(reason)) => {
            assert_eq!(reason, "central-directory bytes");
        }
        other => panic!("{:?}", other.map(|snapshot| snapshot.entries.len())),
    }
}

/// A set whose first file is a sparse 4.4 GB places the second entry at
/// 4,399,999,996 of the bytes read as one disk, past what a ZIP field of
/// 32 bits holds: the rewritten record gives its offset in a ZIP64 field
/// and ZIP64 end records follow. It lists, previews, tests and extracts
/// from each of its files.
#[cfg(unix)]
#[test]
fn an_entry_past_4_gib_of_the_set_reads_through_a_zip64_offset() {
    let file = TempArchive::new(b"");
    let folder = &file.directory;
    let a = (b"a.txt".as_slice(), b"alpha alpha\n".repeat(3));
    let b = (b"b.txt".as_slice(), b"bravo\n".repeat(4));
    let first_length: u64 = 4_400_000_000;
    let mut first = b"PK\x07\x08".to_vec();
    first.extend(local_header(a.0, &a.1));
    first.extend_from_slice(&a.1);
    fs::write(folder.join("Big.z01"), &first).unwrap();
    File::options()
        .write(true)
        .open(folder.join("Big.z01"))
        .unwrap()
        .set_len(first_length)
        .unwrap();
    let mut second = local_header(b.0, &b.1);
    second.extend_from_slice(&b.1);
    fs::write(folder.join("Big.z02"), &second).unwrap();
    let mut directory = central_record(a.0, &a.1, 0, 4);
    directory.extend(central_record(b.0, &b.1, 1, 0));
    let mut last = directory.clone();
    push32(&mut last, 0x0605_4b50);
    push16(&mut last, 2);
    push16(&mut last, 2);
    push16(&mut last, 2);
    push16(&mut last, 2);
    push32(&mut last, u32_len(&directory));
    push32(&mut last, 0);
    push16(&mut last, 0);
    fs::write(folder.join("Big.zip"), last).unwrap();
    let total = first_length + second.len() as u64 + directory.len() as u64 + 22;
    for part in ["Big.z01", "Big.z02", "Big.zip"] {
        let snapshot = open_with_limits(&folder.join(part), &ArchiveLimits::user_started())
            .unwrap_or_else(|error| panic!("{part}: {error:?}"));
        assert_eq!(snapshot.capabilities().format.id, "zip64", "{part}");
        assert_eq!(snapshot.archive_bytes(), total, "{part}");
        assert_eq!(snapshot.entries.len(), 2, "{part}");
        assert_eq!(
            entry(&snapshot, "b.txt").local_header_offset,
            first_length - 4,
            "{part}"
        );
        assert_eq!(preview(&snapshot, 0).bytes, a.1, "{part}");
        assert_eq!(preview(&snapshot, 1).bytes, b.1, "{part}");
        let report = test_all(&snapshot).unwrap();
        assert_eq!(
            (report.damaged, report.unverified),
            (0, 0),
            "{part}: {report:?}"
        );
        let out = folder.join("out");
        let extracted = extract_all(&snapshot, &out).unwrap();
        assert_eq!(extracted.status, ExtractionStatus::Completed, "{part}");
        assert_eq!(fs::read(out.join("a.txt")).unwrap(), a.1, "{part}");
        assert_eq!(fs::read(out.join("b.txt")).unwrap(), b.1, "{part}");
    }
}

/// A preview reads a set in place, and names the volumes it lacks as a
/// state of its own, which a Quick Look extension shows when its sandbox
/// keeps the other parts from it (#96).
#[test]
fn a_preview_reads_a_set_in_place_and_needs_every_volume() {
    let folder = sets();
    let preview = |part: &str| {
        load_preview(
            PreviewSource::Path(folder.directory.join(part)),
            &PreviewRequests::new().begin(),
            &PreviewLimits::default(),
        )
    };
    let whole = preview("Field.zip");
    assert_eq!(whole.model.state, PreviewState::Complete);
    assert_eq!(
        whole.model.summary(true).loaded.records,
        FIELD.entries as u64
    );
    fs::remove_file(folder.directory.join("Field.z02")).unwrap();
    let partial = preview("Field.zip");
    assert_eq!(
        partial.model.state,
        PreviewState::Unavailable(PreviewFailure::VolumesUnavailable)
    );
    assert!(
        partial.diagnostic.as_deref().unwrap().contains("Field.z02"),
        "{:?}",
        partial.diagnostic
    );
}
