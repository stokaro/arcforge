//! A RAR or TAR create or save has no limit unless the caller sets one, as
//! the CLI does for the `--max-*` options a script gives (#458). With one it
//! stops at the limit, publishes nothing, leaves no stage and keeps the
//! source. The entries are checked before writing; the time and the
//! archive bytes read, the source and the archive read back, while the
//! work runs and again just before it publishes.

use std::time::Instant;

use super::add_files::no_edits;
use super::*;
use crate::archive::rar::RarWriteOptions;
use crate::archive::tar::{TarVariant, TarWriteOptions};

/// A folder of three files, the largest `LARGEST` bytes, and its plan.
const LARGEST: u64 = 64 * 1024;

/// Bytes that do not compress, so a RAR stores them at their size.
fn noise(length: u64) -> Vec<u8> {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state.to_le_bytes()[0]
        })
        .collect()
}

fn inputs(directory: &Path) -> NewArchiveInputs {
    let root = directory.join("Field Notes");
    fs::create_dir_all(root.join("Journal")).unwrap();
    fs::write(root.join("readings.csv"), noise(LARGEST)).unwrap();
    fs::write(root.join("Journal/monday.txt"), b"calm water\n").unwrap();
    fs::write(root.join("Journal/tuesday.txt"), b"wind from the west\n").unwrap();
    plan_new_archive_inputs(
        &[root],
        &InputLimits::from(&StreamLimits::user_started()),
        &CancellationToken::new(),
    )
    .unwrap()
}

fn formats() -> [(&'static str, CreateFormat); 2] {
    [
        ("RAR", CreateFormat::Rar(RarWriteOptions::default())),
        (
            "TAR",
            CreateFormat::Tar(TarWriteOptions {
                variant: TarVariant::Pax,
                compression: None,
            }),
        ),
    ]
}

fn options(format: CreateFormat) -> CreateOptions {
    CreateOptions {
        format,
        ..CreateOptions::default()
    }
}

fn limited(change: impl FnOnce(&mut StreamLimits)) -> StreamLimits {
    let mut limits = StreamLimits::user_started();
    change(&mut limits);
    limits
}

fn left_in(directory: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// The limit a create or save stopped at, named as the work names it.
fn stopped<T: std::fmt::Debug>(result: Result<T, ArchiveError>) -> String {
    match result {
        Err(ArchiveError::LimitExceeded(limit)) => limit,
        other => panic!("expected a limit, got {other:?}"),
    }
}

#[test]
fn a_rar_or_tar_create_stops_at_each_limit_it_is_given_and_leaves_nothing() {
    for (name, format) in formats() {
        let scratch = TempArchive::new(b"");
        let directory = scratch.directory.join("work");
        fs::create_dir(&directory).unwrap();
        let planned = inputs(&directory);
        let output = directory.join("new.archive");
        let lower = name.to_lowercase();
        let create = |limits: &StreamLimits, progress: &mut dyn FnMut(CreateProgress)| {
            create_archive(
                &planned,
                &output,
                &options(format),
                limits,
                &CancellationToken::new(),
                progress,
            )
        };
        let creation = format!("{name} creation");

        // The entries are checked before anything is written.
        for (limits, limit) in [
            (limited(|limits| limits.max_entries = 4), "entry count"),
            (
                limited(|limits| limits.max_entry_bytes = LARGEST - 1),
                "entry size",
            ),
            (
                limited(|limits| limits.max_total_bytes = LARGEST),
                "total size",
            ),
        ] {
            assert_eq!(
                check_creation(
                    &planned,
                    &output,
                    &options(format),
                    false,
                    &limits,
                    &CancellationToken::new(),
                ),
                Err(ArchiveError::LimitExceeded(format!("{creation} {limit}"))),
                "{lower}: {limit}"
            );
            let mut reports = 0;
            assert_eq!(
                stopped(create(&limits, &mut |_| reports += 1)),
                format!("{creation} {limit}")
            );
            assert_eq!(reports, 0, "{lower}: {limit}");
        }
        // Reading the archive back counts against the read limit.
        assert_eq!(
            stopped(create(
                &limited(|limits| limits.max_read_bytes = 1_000),
                &mut |_| {}
            )),
            format!("{creation} archive bytes read")
        );
        assert_eq!(left_in(&directory), ["Field Notes"], "{lower}");
        // The time limit stops the work while it runs.
        let started = Instant::now();
        assert_eq!(
            stopped(create(
                &limited(|limits| limits.operation_timeout = Duration::from_millis(100)),
                &mut |_| std::thread::sleep(Duration::from_millis(150))
            )),
            format!("{creation} time")
        );
        assert!(started.elapsed() < Duration::from_secs(60));
        assert_eq!(left_in(&directory), ["Field Notes"], "{lower}");

        // Limits the work stays within, and none at all, let it publish.
        let roomy = StreamLimits {
            max_entries: 5,
            max_entry_bytes: LARGEST,
            max_total_bytes: LARGEST + 1_000,
            max_read_bytes: 10 * LARGEST,
            operation_timeout: Duration::from_secs(3_600),
            decoder_memory: crate::archive::DecoderMemory::Available,
        };
        create(&roomy, &mut |_| {}).unwrap();
        fs::remove_file(&output).unwrap();
        create(&StreamLimits::user_started(), &mut |_| {}).unwrap();
        assert_eq!(left_in(&directory), ["Field Notes", "new.archive"]);
    }
}

#[test]
fn a_rar_or_tar_save_stops_at_each_limit_it_is_given_and_keeps_the_source() {
    for (name, format) in formats() {
        let scratch = TempArchive::new(b"");
        let directory = scratch.directory.join("work");
        fs::create_dir(&directory).unwrap();
        let planned = inputs(&directory);
        let source = directory.join("source.archive");
        create_archive(
            &planned,
            &source,
            &options(format),
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        let original = fs::read(&source).unwrap();
        let snapshot = open_archive(
            &source,
            &FilenamePolicy::default(),
            &ArchiveLimits::user_started(),
            &CancellationToken::new(),
        )
        .unwrap();
        let removed: BTreeSet<EntryId> = snapshot
            .entries
            .iter()
            .filter(|entry| entry.name.display.ends_with("monday.txt"))
            .map(|entry| entry.id)
            .collect();
        assert_eq!(removed.len(), 1);
        let edits = no_edits(&removed, &NO_STAGED_FILES);
        let output = directory.join("saved.archive");
        let lower = name.to_lowercase();
        let save = format!("{name} save");
        let saved = |limits: &StreamLimits, target: SaveTarget<'_>, progress: &WorkProgressSink| {
            save_archive_with_progress(
                &snapshot,
                edits,
                target,
                limits,
                &CancellationToken::new(),
                progress,
            )
        };
        let quiet = WorkProgressSink::default();
        let slow = WorkProgressSink::new(|_| std::thread::sleep(Duration::from_millis(150)));
        for target in [SaveTarget::NewFile(&output), SaveTarget::ReplaceSource] {
            for (limits, limit, progress) in [
                // The folders, the readings and Tuesday stay: four entries.
                (
                    limited(|limits| limits.max_entries = 3),
                    "entry count",
                    &quiet,
                ),
                (
                    limited(|limits| limits.max_entry_bytes = LARGEST - 1),
                    "entry size",
                    &quiet,
                ),
                (
                    limited(|limits| limits.max_total_bytes = LARGEST),
                    "total size",
                    &quiet,
                ),
                // The save reads the readings from the source, and again
                // from the archive it wrote.
                (
                    limited(|limits| limits.max_read_bytes = LARGEST),
                    "archive bytes read",
                    &quiet,
                ),
                (
                    limited(|limits| limits.operation_timeout = Duration::from_millis(100)),
                    "time",
                    &slow,
                ),
            ] {
                assert_eq!(
                    stopped(saved(&limits, target, progress)),
                    format!("{save} {limit}"),
                    "{lower}: {target:?}"
                );
                assert_eq!(fs::read(&source).unwrap(), original, "{lower}: {limit}");
                assert_eq!(
                    left_in(&directory),
                    ["Field Notes", "source.archive"],
                    "{lower}: {limit}"
                );
            }
        }
        let roomy = StreamLimits {
            max_entries: 4,
            max_entry_bytes: LARGEST,
            max_total_bytes: LARGEST + 1_000,
            max_read_bytes: 10 * LARGEST,
            operation_timeout: Duration::from_secs(3_600),
            decoder_memory: crate::archive::DecoderMemory::Available,
        };
        let kept = saved(&roomy, SaveTarget::NewFile(&output), &quiet).unwrap();
        assert_eq!(kept.snapshot.entries.len(), snapshot.entries.len() - 1);
        fs::remove_file(&output).unwrap();
        saved(
            &StreamLimits::user_started(),
            SaveTarget::NewFile(&output),
            &quiet,
        )
        .unwrap();
        assert_eq!(fs::read(&source).unwrap(), original);
    }
}
