//! An archive the user chose opens without an entry, size or time limit,
//! reports how far it has come and stops when canceled (#454). Work the
//! user is not waiting on keeps its short budget.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;

#[path = "../../../../../tests/support/many_entries.rs"]
mod many_entries;

use many_entries::{many_entries_name, write_many_entries};

/// The reports an open passed on, in order.
fn recording() -> (OpenProgressSink, Arc<Mutex<Vec<OpenProgress>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let seen = Arc::clone(&seen);
        OpenProgressSink::new(move |sample| seen.lock().unwrap().push(sample))
    };
    (sink, seen)
}

#[test]
fn an_archive_over_the_background_budget_opens_when_the_user_starts_it() {
    let file = TempArchive::new(b"");
    // One entry more than the default count, and a central directory over
    // its 32 MiB.
    let count = 100_001;
    let directory = write_many_entries(&file.path, count, 300).unwrap();
    let defaults = ArchiveLimits::default();
    assert!(u64::from(count) > defaults.max_entries);
    assert!(directory > defaults.max_central_directory_bytes);

    assert!(matches!(
        open_with_limits(&file.path, &defaults),
        Err(ArchiveError::LimitExceeded(_))
    ));

    let (sink, seen) = recording();
    let snapshot = open_archive_with_progress(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
        None,
        &sink,
    )
    .unwrap();
    assert_eq!(snapshot.entries.len(), count as usize);
    assert_eq!(snapshot.entries[0].name.display, many_entries_name(0));
    let last = snapshot.entries.last().unwrap();
    assert_eq!(last.name.display, many_entries_name(count - 1));
    assert_eq!(last.size, 1);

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
            OpenPhase::Reading,
            OpenPhase::Checking,
            OpenPhase::Verifying,
            OpenPhase::Listing
        ]
    );
    // The directory is read in pieces, so its progress counts bytes.
    assert!(seen.iter().any(|sample| sample.phase == OpenPhase::Reading
        && sample.total_bytes == Some(directory)
        && sample.bytes < directory));
    assert_eq!(
        seen.last(),
        Some(&OpenProgress::entries(
            OpenPhase::Listing,
            u64::from(count),
            Some(u64::from(count))
        ))
    );

    // An automatic preview is work the user did not start, so it keeps the
    // short budget, which this snapshot is over.
    assert!(matches!(
        preview_entry(&snapshot, 0, &defaults, &CancellationToken::new()),
        Err(ArchiveError::LimitExceeded(_))
    ));
}

#[test]
fn canceling_an_open_stops_it_in_every_phase_and_leaves_nothing() {
    let file = TempArchive::new(b"");
    let count = 20_000;
    write_many_entries(&file.path, count, 0).unwrap();
    for phase in [
        OpenPhase::Reading,
        OpenPhase::Checking,
        OpenPhase::Verifying,
        OpenPhase::Listing,
    ] {
        let cancel = CancellationToken::new();
        let canceled_at = Arc::new(Mutex::new(None));
        let sink = {
            let cancel = cancel.clone();
            let canceled_at = Arc::clone(&canceled_at);
            OpenProgressSink::new(move |sample| {
                if sample.phase == phase && !cancel.is_cancelled() {
                    *canceled_at.lock().unwrap() = Some(Instant::now());
                    cancel.cancel();
                }
            })
        };
        let opened = open_archive_with_progress(
            &file.path,
            &FilenamePolicy::default(),
            &ArchiveLimits::user_started(),
            &cancel,
            None,
            &sink,
        );
        assert!(
            matches!(opened, Err(ArchiveError::Cancelled)),
            "{phase:?}: {opened:?}"
        );
        let canceled_at = canceled_at.lock().unwrap().expect("the phase was reported");
        assert!(
            canceled_at.elapsed() < Duration::from_secs(2),
            "{phase:?} went on for {:?} after Cancel",
            canceled_at.elapsed()
        );
    }
    // Opening writes nothing beside the archive.
    let left: Vec<_> = fs::read_dir(&file.directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, [std::ffi::OsString::from("fixture.zip")]);
}

#[test]
fn canceling_scan_for_entries_stops_it() {
    let file = TempArchive::new(b"");
    write_many_entries(&file.path, 20_000, 0).unwrap();
    let cancel = CancellationToken::new();
    let sink = {
        let cancel = cancel.clone();
        OpenProgressSink::new(move |_| cancel.cancel())
    };
    let scanned = scan_entries_with_progress(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &cancel,
        &sink,
    );
    assert!(
        matches!(scanned, Err(ArchiveError::Cancelled)),
        "{scanned:?}"
    );
}

#[test]
fn user_started_limits_lift_counts_sizes_and_time_but_keep_preview_bounds() {
    let user = ArchiveLimits::user_started();
    let defaults = ArchiveLimits::default();
    assert_eq!(user.max_entries, u64::MAX);
    assert_eq!(user.max_central_directory_bytes, u64::MAX);
    assert_eq!(user.max_metadata_bytes, u64::MAX);
    assert_eq!(user.max_read_bytes, u64::MAX);
    assert_eq!(user.deadline(Instant::now()), None);
    assert!(defaults.deadline(Instant::now()).is_some());
    assert_eq!(user.max_preview_bytes, defaults.max_preview_bytes);
    assert_eq!(
        user.max_preview_compressed_bytes,
        defaults.max_preview_compressed_bytes
    );
}
