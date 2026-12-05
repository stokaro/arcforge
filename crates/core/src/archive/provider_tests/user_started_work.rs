//! Work the user starts on an opened archive (a filename review, a UTF-8
//! conversion check, a listing export, a cleanup review, staged renames and
//! a save with the default ZIP write profile, No Limits) has no entry, size
//! or time limit, reports its progress and stops when canceled, leaving the
//! source and the destination as they were (#458).

use std::sync::{Arc, Mutex};

use super::add_files::no_edits;
use super::*;
use crate::settings::{Settings, ZipWriteProfile};

use super::user_started::many_entries::{
    many_entries_name, write_many_entries, write_named_entries,
};

/// More entries than the old budgets allowed.
const COUNT: u32 = 100_001;
const MIB32: u64 = 32 * 1024 * 1024;

/// The reports a sink passed on, in order.
fn recording() -> (WorkProgressSink, Arc<Mutex<Vec<WorkProgress>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let seen = Arc::clone(&seen);
        WorkProgressSink::new(move |sample| seen.lock().unwrap().push(sample))
    };
    (sink, seen)
}

/// A sink that cancels `cancel` at the first report of `phase`.
fn cancel_at(phase: WorkPhase, cancel: &CancellationToken) -> WorkProgressSink {
    let cancel = cancel.clone();
    WorkProgressSink::new(move |sample| {
        if sample.phase == phase {
            cancel.cancel();
        }
    })
}

fn open_user_started(path: &Path) -> Arc<ArchiveSnapshot> {
    Arc::new(
        open_archive(
            path,
            &FilenamePolicy::default(),
            &ArchiveLimits::user_started(),
            &CancellationToken::new(),
        )
        .unwrap(),
    )
}

fn left_in(directory: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn saw_entries(seen: &[WorkProgress], total: u64) -> bool {
    seen.iter()
        .any(|sample| sample.phase == WorkPhase::Entries && sample.total == total)
}

#[test]
fn review_export_conversion_and_cleanup_have_no_entry_or_size_limit() {
    let file = TempArchive::new(b"");
    let directory = write_many_entries(&file.path, COUNT, 300).unwrap();
    assert!(directory > MIB32);
    let snapshot = open_user_started(&file.path);
    assert_eq!(snapshot.entries.len(), COUNT as usize);
    let none = BTreeSet::new();
    let edits = no_edits(&none, &NO_STAGED_FILES);
    let cancel = CancellationToken::new();

    // Filename review: the old budget refuses it, the user's review does not.
    let policy = FilenamePolicy::default();
    assert!(matches!(
        preview_filename_policy(
            &snapshot,
            edits,
            &FilenameDecisionScope::Archive,
            &policy,
            &FilenameDecisionLimits::default(),
            &cancel,
        ),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let (sink, seen) = recording();
    let review = preview_filename_policy_with_progress(
        &snapshot,
        edits,
        &FilenameDecisionScope::Archive,
        &policy,
        &FilenameDecisionLimits::user_started(),
        &cancel,
        &sink,
    )
    .unwrap();
    assert_eq!(review.rows.len(), COUNT as usize);
    assert!(review.can_apply);
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.first(), Some(&WorkProgress::verifying()));
    assert_eq!(seen.last(), Some(&WorkProgress::verifying()));
    assert!(saw_entries(&seen, u64::from(COUNT)), "{seen:?}");
    let applied = apply_filename_decision(
        &snapshot,
        edits,
        &review,
        &ArchiveLimits::user_started(),
        &cancel,
    )
    .unwrap();
    assert_eq!(applied.entries.len(), COUNT as usize);

    // Listing export.
    let listing = file.directory.join("listing.csv");
    assert!(matches!(
        export_listing(
            &snapshot,
            &ListingRequest::all(&snapshot),
            ListingFormat::Csv,
            &listing,
            &ListingLimits::default(),
            &cancel,
        ),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let (sink, seen) = recording();
    let report = export_listing_with_progress(
        &snapshot,
        &ListingRequest::all(&snapshot),
        ListingFormat::Csv,
        &listing,
        &ListingLimits::user_started(),
        &cancel,
        &sink,
    )
    .unwrap();
    assert_eq!(report.records, COUNT as usize);
    assert_eq!(fs::metadata(&listing).unwrap().len(), report.bytes_written);
    let text = fs::read_to_string(&listing).unwrap();
    assert!(text.contains(&many_entries_name(COUNT - 1)));
    assert!(saw_entries(&seen.lock().unwrap(), u64::from(COUNT)));
    fs::remove_file(&listing).unwrap();
    assert_eq!(left_in(&file.directory), ["fixture.zip"]);

    // UTF-8 conversion check: it used the old budget internally.
    let (sink, seen) = recording();
    let plan = plan_utf8_conversion_with(
        &snapshot,
        edits,
        &BTreeSet::new(),
        CommentChoice::default(),
        &ArchiveLimits::user_started(),
        &cancel,
        &sink,
    )
    .unwrap();
    assert_eq!(plan.rows.len(), COUNT as usize);
    assert_eq!(plan.conversions.len(), COUNT as usize);
    assert!(saw_entries(&seen.lock().unwrap(), u64::from(COUNT)));
    // The CLI's limit flags still bound it when a script sets them.
    assert!(matches!(
        plan_utf8_conversion_with(
            &snapshot,
            edits,
            &BTreeSet::new(),
            CommentChoice::default(),
            &ArchiveLimits {
                max_entries: 100_000,
                ..ArchiveLimits::user_started()
            },
            &cancel,
            &WorkProgressSink::default(),
        ),
        Err(ArchiveError::LimitExceeded(_))
    ));

    // Portable cleanup review.
    assert!(matches!(
        plan_portable_cleanup(&snapshot, edits, &StreamLimits::default(), &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let (sink, seen) = recording();
    let cleanup = plan_portable_cleanup_with_progress(
        &snapshot,
        edits,
        &StreamLimits::user_started(),
        &cancel,
        &sink,
    )
    .unwrap();
    assert!(cleanup.removals.is_empty());
    assert!(saw_entries(&seen.lock().unwrap(), u64::from(COUNT)));
    assert_eq!(left_in(&file.directory), ["fixture.zip"]);
}

/// Names of entries in one top folder, long enough that their renames
/// stage more than 32 MiB.
fn deep_name(index: u32) -> String {
    format!(
        "top/{}/{}/{}",
        "n".repeat(210),
        "m".repeat(110),
        many_entries_name(index)
    )
}

#[test]
fn renaming_the_top_folder_of_a_large_archive_saves_with_default_settings() {
    let file = TempArchive::new(b"");
    write_named_entries(&file.path, COUNT, 0, deep_name).unwrap();
    let original = fs::read(&file.path).unwrap();
    let snapshot = open_user_started(&file.path);
    let none = BTreeSet::new();
    let cancel = CancellationToken::new();
    let renamed = plan_rename(
        &snapshot,
        &none,
        RenameTarget::Folder("top"),
        "renamed-top",
        &cancel,
    )
    .unwrap();
    assert_eq!(renamed.len(), COUNT as usize);
    let staged: u64 = renamed.values().map(|name| name.len() as u64).sum();
    assert!(staged > MIB32, "{staged} bytes of staged names");
    let edits = ArchiveEdits {
        renamed: &renamed,
        ..no_edits(&none, &NO_STAGED_FILES)
    };

    // Standard keeps its documented entry limit and writes nothing.
    let refused = file.directory.join("standard.zip");
    let standard = ZipWriteProfile::Standard.limits();
    assert_eq!(standard.max_entries, 100_000);
    assert!(matches!(
        save_archive(
            &snapshot,
            edits,
            SaveTarget::NewFile(&refused),
            &standard,
            &cancel
        ),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert_eq!(left_in(&file.directory), ["fixture.zip"]);

    // Settings without a saved profile, as on a first start, give No Limits.
    let output = file.directory.join("default.zip");
    let unlimited = Settings::default().zip_write_profile().limits();
    // The review the desktop shows before it publishes lists every entry,
    // more than the 32 MiB its rows were once limited to.
    let reviewed = std::cell::Cell::new(0);
    let (sink, seen) = recording();
    let saved = save_archive_reviewed_with_progress(
        &snapshot,
        edits,
        SaveTarget::NewFile(&output),
        &unlimited,
        &cancel,
        &|preview| {
            reviewed.set(preview.entries.len());
            Ok(RewriteReviewDecision::Proceed)
        },
        &sink,
    )
    .unwrap();
    assert_eq!(reviewed.get(), COUNT as usize);
    // The save reports its steps in order, each over every entry, and how
    // many entries and bytes it has written and checked.
    let seen = seen.lock().unwrap();
    let phases: Vec<_> =
        seen.iter()
            .map(|sample| sample.phase)
            .fold(Vec::new(), |mut phases, phase| {
                if phases.last() != Some(&phase) {
                    phases.push(phase);
                }
                phases
            });
    assert_eq!(
        phases,
        [
            WorkPhase::Checking,
            WorkPhase::Writing,
            WorkPhase::CheckingWritten
        ]
    );
    assert!(
        seen.iter()
            .all(|sample| sample.total == u64::from(COUNT) && sample.done <= sample.total)
    );
    assert!(
        seen.iter().any(|sample| sample.phase == WorkPhase::Writing
            && sample.done > 0
            && sample.bytes > 0)
    );
    assert!(
        seen.iter()
            .any(|sample| sample.phase == WorkPhase::CheckingWritten && sample.done > 0)
    );
    assert_eq!(saved.report.entries_renamed, COUNT as usize);
    assert_eq!(saved.snapshot.entries.len(), COUNT as usize);
    assert_eq!(
        saved.snapshot.entries[COUNT as usize - 1].name.display,
        deep_name(COUNT - 1).replacen("top/", "renamed-top/", 1)
    );
    assert_eq!(fs::read(&file.path).unwrap(), original);
    assert_eq!(left_in(&file.directory), ["default.zip", "fixture.zip"]);
}

/// With No Limits nothing else bounds a ZIP write, so its stage keeps the
/// free-space reserve of its volume, as extraction does. A create or a save
/// that would go below it is refused and leaves nothing behind.
#[test]
fn a_zip_create_and_a_zip_save_keep_the_free_space_reserve() {
    let file = TempArchive::new(b"");
    write_many_entries(&file.path, 3, 0).unwrap();
    let original = fs::read(&file.path).unwrap();
    let snapshot = open_user_started(&file.path);
    let inputs = file.directory.join("in");
    fs::create_dir(&inputs).unwrap();
    fs::write(inputs.join("a.txt"), b"a").unwrap();
    let cancel = CancellationToken::new();
    let unlimited = ZipWriteProfile::default().limits();
    let plan = plan_new_archive_inputs(&[inputs], &InputLimits::from(&unlimited), &cancel).unwrap();
    let none = BTreeSet::new();
    let removed = BTreeSet::from([0]);
    let edits = ArchiveEdits {
        removed: &removed,
        ..no_edits(&none, &NO_STAGED_FILES)
    };

    let _space = crate::archive::free_space::test_space::set(crate::archive::FREE_SPACE_RESERVE);
    let created = create_archive(
        &plan,
        &file.directory.join("created.zip"),
        &CreateOptions::default(),
        &unlimited,
        &cancel,
        &mut |_| {},
    );
    assert!(
        matches!(created, Err(ArchiveError::InsufficientSpace { .. })),
        "{created:?}"
    );
    for target in [
        SaveTarget::NewFile(&file.directory.join("saved.zip")),
        SaveTarget::ReplaceSource,
    ] {
        let saved = save_archive(&snapshot, edits, target, &unlimited, &cancel);
        assert!(
            matches!(saved, Err(ArchiveError::InsufficientSpace { .. })),
            "{saved:?}"
        );
    }
    assert_eq!(fs::read(&file.path).unwrap(), original);
    assert_eq!(left_in(&file.directory), ["fixture.zip", "in"]);
}

#[test]
fn a_new_zip_can_hold_more_than_32_mib_of_metadata() {
    let file = TempArchive::new(b"");
    // 23,000 files whose paths are about 760 bytes: each path is written in
    // both headers, so the metadata passes 32 MiB with 23 KB of data. Each
    // component stays under the 255 bytes a file system takes.
    let inputs = file.directory.join("in");
    let long = |prefix: String| format!("{prefix}{}", "n".repeat(250 - prefix.len()));
    for folder in 0..23 {
        let folder = inputs
            .join(long(format!("a{folder:02}")))
            .join(long(String::from("b")));
        fs::create_dir_all(&folder).unwrap();
        for index in 0..1000 {
            fs::write(folder.join(long(format!("{index:04}"))), b"x").unwrap();
        }
    }
    let cancel = CancellationToken::new();
    let plan = plan_new_archive_inputs(
        &[inputs],
        &InputLimits::from(&StreamLimits::default()),
        &cancel,
    )
    .unwrap();
    let output = file.directory.join("created.zip");
    // The Standard profile's limits still apply, and none of them is on the
    // headers' size.
    create_archive(
        &plan,
        &output,
        &CreateOptions {
            compression: CreateCompression::Stored,
            ..CreateOptions::default()
        },
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let length = fs::metadata(&output).unwrap().len();
    assert!(length > MIB32 + 23_000, "{length} bytes");
    // Opening it is the user's and has no metadata limit; background work
    // keeps its short budget.
    let created = open_user_started(&output);
    let files = created
        .entries
        .iter()
        .filter(|entry| !entry.is_directory)
        .count();
    assert_eq!(files, 23_000);
    assert!(matches!(
        open_archive(
            &output,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &cancel,
        ),
        Err(ArchiveError::LimitExceeded(_))
    ));
}

#[test]
fn canceling_user_started_work_leaves_the_source_the_destination_and_no_temporary_file() {
    let file = TempArchive::new(b"");
    let count = 20_000;
    write_many_entries(&file.path, count, 0).unwrap();
    let original = fs::read(&file.path).unwrap();
    let snapshot = open_user_started(&file.path);
    let none = BTreeSet::new();
    let edits = no_edits(&none, &NO_STAGED_FILES);
    let listing = file.directory.join("listing.txt");

    for phase in [WorkPhase::Verifying, WorkPhase::Entries] {
        let cancel = CancellationToken::new();
        let review = preview_filename_policy_with_progress(
            &snapshot,
            edits,
            &FilenameDecisionScope::Archive,
            &FilenamePolicy::default(),
            &FilenameDecisionLimits::user_started(),
            &cancel,
            &cancel_at(phase, &cancel),
        );
        assert!(matches!(review, Err(ArchiveError::Cancelled)), "{phase:?}");

        let cancel = CancellationToken::new();
        let exported = export_listing_with_progress(
            &snapshot,
            &ListingRequest::all(&snapshot),
            ListingFormat::Text,
            &listing,
            &ListingLimits::user_started(),
            &cancel,
            &cancel_at(phase, &cancel),
        );
        assert!(
            matches!(exported, Err(ArchiveError::Cancelled)),
            "{phase:?}"
        );

        let cancel = CancellationToken::new();
        let plan = plan_utf8_conversion_with(
            &snapshot,
            edits,
            &BTreeSet::new(),
            CommentChoice::default(),
            &ArchiveLimits::user_started(),
            &cancel,
            &cancel_at(phase, &cancel),
        );
        assert!(matches!(plan, Err(ArchiveError::Cancelled)), "{phase:?}");

        let cancel = CancellationToken::new();
        let cleanup = plan_portable_cleanup_with_progress(
            &snapshot,
            edits,
            &StreamLimits::user_started(),
            &cancel,
            &cancel_at(phase, &cancel),
        );
        assert!(matches!(cleanup, Err(ArchiveError::Cancelled)), "{phase:?}");
        assert_eq!(left_in(&file.directory), ["fixture.zip"], "{phase:?}");
    }

    // A save canceled while it writes, or at its review just before it
    // publishes, leaves no stage, no destination and the source as it was.
    let renamed = plan_rename(
        &snapshot,
        &none,
        RenameTarget::Folder("d0000"),
        "renamed",
        &CancellationToken::new(),
    )
    .unwrap();
    let edits = ArchiveEdits {
        renamed: &renamed,
        ..edits
    };
    let large = ZipWriteProfile::LargeArchives.limits();
    let output = file.directory.join("saved.zip");
    for target in [SaveTarget::NewFile(&output), SaveTarget::ReplaceSource] {
        let cancel = CancellationToken::new();
        let saved = save_archive_reviewed(&snapshot, edits, target, &large, &cancel, &|_| {
            cancel.cancel();
            Err(ArchiveError::Cancelled)
        });
        assert!(matches!(saved, Err(ArchiveError::Cancelled)), "{saved:?}");
        assert_eq!(fs::read(&file.path).unwrap(), original);
        assert_eq!(left_in(&file.directory), ["fixture.zip"]);
        // Stop at each step the save reports: while it checks the entries
        // it keeps, while it writes them and while it reads them back.
        for phase in [
            WorkPhase::Checking,
            WorkPhase::Writing,
            WorkPhase::CheckingWritten,
        ] {
            let cancel = CancellationToken::new();
            let saved = save_archive_with_progress(
                &snapshot,
                edits,
                target,
                &large,
                &cancel,
                &cancel_at(phase, &cancel),
            );
            assert!(
                matches!(saved, Err(ArchiveError::Cancelled)),
                "{phase:?}: {saved:?}"
            );
            assert_eq!(fs::read(&file.path).unwrap(), original, "{phase:?}");
            assert_eq!(left_in(&file.directory), ["fixture.zip"], "{phase:?}");
        }
        // Cancel after each delay. A save that wins the race published a
        // complete archive: put the files back as they were, with a new
        // snapshot of a replaced source, and go on with the next delay.
        let mut current = Arc::clone(&snapshot);
        for delay in [0, 2, 10, 50] {
            let renamed = plan_rename(
                &current,
                &none,
                RenameTarget::Folder("d0000"),
                "renamed",
                &CancellationToken::new(),
            )
            .unwrap();
            let edits = ArchiveEdits {
                renamed: &renamed,
                ..no_edits(&none, &NO_STAGED_FILES)
            };
            let cancel = CancellationToken::new();
            let canceler = {
                let cancel = cancel.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(delay));
                    cancel.cancel();
                })
            };
            let saved = save_archive(&current, edits, target, &large, &cancel);
            canceler.join().unwrap();
            match saved {
                Ok(saved) => {
                    assert_eq!(saved.snapshot.entries.len(), count as usize);
                    drop(saved);
                    match target {
                        SaveTarget::NewFile(path) => fs::remove_file(path).unwrap(),
                        _ => {
                            fs::write(&file.path, &original).unwrap();
                            current = open_user_started(&file.path);
                        }
                    }
                }
                Err(error) => assert_eq!(error, ArchiveError::Cancelled, "{delay} ms"),
            }
            assert_eq!(fs::read(&file.path).unwrap(), original, "{delay} ms");
            assert_eq!(left_in(&file.directory), ["fixture.zip"], "{delay} ms");
        }
    }
}

/// A 7z create has no size limit unless the caller sets one, so its stage
/// keeps the free-space reserve of its volume, and a create that reaches
/// it publishes nothing and leaves no stage.
#[test]
fn a_7z_create_keeps_the_free_space_reserve() {
    let file = TempArchive::new(b"");
    let inputs = file.directory.join("in");
    fs::create_dir(&inputs).unwrap();
    fs::write(inputs.join("a.txt"), b"a").unwrap();
    let cancel = CancellationToken::new();
    let limits = StreamLimits::user_started();
    let plan = plan_new_archive_inputs(&[inputs], &InputLimits::from(&limits), &cancel).unwrap();
    let options = CreateOptions {
        format: CreateFormat::SevenZip(crate::archive::sevenz::SevenZipWriteOptions { level: 5 }),
        ..CreateOptions::default()
    };

    let _space = crate::archive::free_space::test_space::set(crate::archive::FREE_SPACE_RESERVE);
    let created = create_archive(
        &plan,
        &file.directory.join("created.7z"),
        &options,
        &limits,
        &cancel,
        &mut |_| {},
    );
    assert!(
        matches!(created, Err(ArchiveError::InsufficientSpace { .. })),
        "{created:?}"
    );
    let mut left: Vec<_> = fs::read_dir(&file.directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, ["fixture.zip", "in"]);
}
