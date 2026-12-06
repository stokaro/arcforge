//! An archive the user chose opens without an entry, size or time limit,
//! reports how far it has come and stops when canceled (#454). Work the
//! user is not waiting on keeps its short budget.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;

#[path = "../../../../../tests/support/many_entries.rs"]
pub(in crate::archive) mod many_entries;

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

/// A local header for an empty stored file with `name` and `extra`.
fn push_local(bytes: &mut Vec<u8>, name: &[u8], extra: &[u8]) {
    push32(bytes, 0x0403_4b50);
    for value in [10, 0, 0, 0x6000, 0x5921] {
        push16(bytes, value);
    }
    for _ in 0..3 {
        push32(bytes, 0);
    }
    push16(bytes, u16_len(name));
    push16(bytes, u16_len(extra));
    bytes.extend_from_slice(name);
    bytes.extend_from_slice(extra);
}

/// The central directory and end record for empty stored files named
/// `f0000000`, `f0000001` and so on, at the local offsets given.
fn push_directory(bytes: &mut Vec<u8>, local_offsets: &[u32]) {
    let directory_offset = u32_len(bytes);
    for (index, &offset) in local_offsets.iter().enumerate() {
        let name = format!("f{index:07}");
        push32(bytes, 0x0201_4b50);
        for value in [0x031e, 10, 0, 0, 0x6000, 0x5921] {
            push16(bytes, value);
        }
        for _ in 0..3 {
            push32(bytes, 0);
        }
        push16(bytes, u16_len(name.as_bytes()));
        for _ in 0..4 {
            push16(bytes, 0);
        }
        push32(bytes, 0o100_644 << 16);
        push32(bytes, offset);
        bytes.extend_from_slice(name.as_bytes());
    }
    let size = u32_len(bytes) - directory_offset;
    let count = u16::try_from(local_offsets.len()).unwrap();
    push32(bytes, 0x0605_4b50);
    push16(bytes, 0);
    push16(bytes, 0);
    push16(bytes, count);
    push16(bytes, count);
    push32(bytes, size);
    push32(bytes, directory_offset);
    push16(bytes, 0);
}

fn open_user_started(path: &Path) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive_with_progress(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
        None,
        &OpenProgressSink::default(),
    )
}

#[test]
fn entries_that_share_one_local_header_are_refused_before_its_name_is_copied() {
    // The review's probe: one local header with a 64 KiB name and a 64 KiB
    // extra field, and thousands of small central records pointing at it.
    // Each record used to copy that header's name and extra field, so a
    // file of a few hundred kilobytes made the open hold gigabytes.
    let mut bytes = Vec::new();
    let mut extra = Vec::new();
    push16(&mut extra, 0x6666);
    push16(&mut extra, 65531);
    extra.resize(65535, 0);
    push_local(&mut bytes, &[b'a'; 65535], &extra);
    push_directory(&mut bytes, &[0; 6000]);
    let file = TempArchive::new(&bytes);

    let started = Instant::now();
    let opened = open_user_started(&file.path);
    assert!(
        matches!(&opened, Err(ArchiveError::InvalidArchive(message)) if message.contains("one local header")),
        "{opened:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_local_header_that_runs_into_the_next_one_is_refused() {
    // The first header declares a 40-byte name, but the second header
    // starts 5 bytes after it.
    let mut bytes = Vec::new();
    push_local(&mut bytes, &[b'a'; 40], b"");
    bytes.truncate(35);
    push_local(&mut bytes, b"b", b"");
    push_directory(&mut bytes, &[0, 35]);
    let file = TempArchive::new(&bytes);

    let opened = open_user_started(&file.path);
    assert!(
        matches!(&opened, Err(ArchiveError::InvalidArchive(message)) if message.contains("overlaps the next")),
        "{opened:?}"
    );
}

#[test]
fn disjoint_local_headers_still_open() {
    let mut bytes = Vec::new();
    push_local(&mut bytes, b"f0000000", b"");
    push_local(&mut bytes, b"f0000001", b"");
    push_directory(&mut bytes, &[0, 38]);
    let file = TempArchive::new(&bytes);

    let snapshot = open_user_started(&file.path).unwrap();
    assert_eq!(snapshot.entries.len(), 2);
    assert_eq!(snapshot.entries[1].name.display, "f0000001");
}

#[test]
fn a_zip_preview_says_beforehand_which_limits_its_recheck_would_pass() {
    let mut bytes = Vec::new();
    push_local(&mut bytes, b"f0000000", b"");
    push_local(&mut bytes, b"f0000001", b"");
    push_directory(&mut bytes, &[0, 38]);
    let file = TempArchive::new(&bytes);
    let snapshot = open_user_started(&file.path).unwrap();
    let defaults = ArchiveLimits::default();
    assert!(snapshot.preview_within(0, &defaults));
    assert!(preview_entry(&snapshot, 0, &defaults, &CancellationToken::new()).is_ok());
    // Each budget the recheck uses: one over it refuses the preview, and the
    // check says so before it starts.
    for tight in [
        ArchiveLimits {
            max_entries: 1,
            ..defaults
        },
        ArchiveLimits {
            max_central_directory_bytes: 10,
            ..defaults
        },
        ArchiveLimits {
            max_metadata_bytes: 10,
            ..defaults
        },
    ] {
        assert!(!snapshot.preview_within(0, &tight), "{tight:?}");
        let refused = preview_entry(&snapshot, 0, &tight, &CancellationToken::new());
        assert!(
            matches!(refused, Err(ArchiveError::LimitExceeded(_))),
            "{refused:?}"
        );
    }
}

#[test]
fn a_zip_open_and_a_scan_say_how_many_bytes_they_read() {
    let file = TempArchive::new(b"");
    write_many_entries(&file.path, 2_000, 0).unwrap();
    let length = fs::metadata(&file.path).unwrap().len();
    let snapshot = open_user_started(&file.path).unwrap();
    let opened = snapshot.bytes_read_opening().unwrap();
    // The directory, read more than once, and every local header twice.
    assert!(
        opened > length && opened < length * 4,
        "{opened} of {length}"
    );
    let limited = open_archive(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits {
            max_read_bytes: opened - 1,
            ..ArchiveLimits::user_started()
        },
        &CancellationToken::new(),
    );
    assert!(
        matches!(limited, Err(ArchiveError::LimitExceeded(_))),
        "{limited:?}"
    );

    let scanned = scan_entries(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
    )
    .unwrap();
    // Each local header; the scan steps over data whose size it knows.
    let read = scanned.bytes_read_opening().unwrap();
    assert!(read >= 2_000 * 48 && read < length, "{read} of {length}");
}

/// The spill tests look at the process session's folders, which every
/// thread shares; another test whose open copies a directory takes it too.
pub(super) static SPILLS: Mutex<()> = Mutex::new(());

/// The private folders of the process session that hold a copy of a ZIP
/// directory.
fn spill_folder_paths() -> Vec<std::path::PathBuf> {
    let session = crate::archive::temporary::process_session().unwrap();
    let mut folders = Vec::new();
    for entry in fs::read_dir(session.path()).unwrap() {
        let path = entry.unwrap().path();
        let Ok(record) = fs::read_to_string(path.join("work.json")) else {
            continue;
        };
        if record.contains("zip-directory") {
            folders.push(path);
        }
    }
    folders
}

/// The private folders of the process session that hold a copy of a ZIP
/// directory, with the names of the files in each besides its record.
fn spill_folders() -> Vec<Vec<String>> {
    spill_folder_paths()
        .iter()
        .map(|path| {
            let mut files: Vec<String> = fs::read_dir(path)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|name| name != "work.json")
                .collect();
            files.sort();
            files
        })
        .collect()
}

/// Spill directories over `bytes` on this thread until the value drops.
struct SpillAt;

impl SpillAt {
    fn set(bytes: u64) -> Self {
        crate::archive::provider::spill_at_for_tests(Some(bytes));
        Self
    }
}

impl Drop for SpillAt {
    fn drop(&mut self) {
        crate::archive::provider::spill_at_for_tests(None);
    }
}

#[test]
fn a_large_directory_is_copied_to_a_private_file_gone_after_the_open() {
    let _serial = SPILLS.lock().unwrap_or_else(|error| error.into_inner());
    let file = TempArchive::new(b"");
    // Larger than the part of the copy the reader holds in memory.
    let directory = write_many_entries(&file.path, 5_000, 300).unwrap();
    assert!(directory > 1024 * 1024);
    let in_memory = open_user_started(&file.path).unwrap();
    let _spill = SpillAt::set(64 * 1024);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let seen = Arc::clone(&seen);
        OpenProgressSink::new(move |sample| {
            // The copy reports the bytes it has copied.
            if sample.phase == OpenPhase::Reading && sample.total_entries.is_none() {
                seen.lock().unwrap().push(spill_folders());
                // A ZIP inside an encrypted archive is read from a
                // decrypted copy, so the folder is marked sensitive (#458).
                for path in spill_folder_paths() {
                    let record: serde_json::Value =
                        serde_json::from_slice(&fs::read(path.join("work.json")).unwrap()).unwrap();
                    assert_eq!(record["sensitive"], true, "{record}");
                }
            }
        })
    };
    let spilled = open_archive_with_progress(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
        None,
        &sink,
    )
    .unwrap();
    // While the directory was copied, the copy was in one private folder;
    // on Unix the file had no name there.
    let seen = seen.lock().unwrap();
    assert!(!seen.is_empty());
    let expected: Vec<Vec<String>> = if cfg!(unix) {
        vec![vec![]]
    } else {
        vec![vec!["directory".into()]]
    };
    assert!(seen.iter().all(|folders| *folders == expected), "{seen:?}");
    // The copy is gone with the open, and the listing is the same.
    assert!(spill_folders().is_empty());
    assert_eq!(spilled.metadata_revision, in_memory.metadata_revision);
    assert_eq!(spilled.entries.len(), in_memory.entries.len());
    for (left, right) in spilled.entries.iter().zip(&in_memory.entries) {
        assert_eq!(left.name.display, right.name.display);
        assert_eq!(left.raw_name_hex, right.raw_name_hex);
        assert_eq!(left.raw_comment_hex, right.raw_comment_hex);
        assert_eq!(left.local_header_offset, right.local_header_offset);
    }
}

#[test]
fn a_directory_copy_keeps_the_free_space_reserve_and_leaves_nothing() {
    let _serial = SPILLS.lock().unwrap_or_else(|error| error.into_inner());
    let file = TempArchive::new(b"");
    write_many_entries(&file.path, 5_000, 0).unwrap();
    let _spill = SpillAt::set(64 * 1024);
    let _space = crate::archive::free_space::test_space::set(crate::archive::FREE_SPACE_RESERVE);
    let opened = open_user_started(&file.path);
    assert!(
        matches!(opened, Err(ArchiveError::InsufficientSpace { .. })),
        "{opened:?}"
    );
    assert!(spill_folders().is_empty());
}

/// A process ending on a signal removes the private copies it holds, and
/// with them the folder of a directory copy, so the CLI can then remove its
/// session folder too.
#[test]
fn the_directory_copy_is_removed_with_the_private_copies() {
    let _serial = SPILLS.lock().unwrap_or_else(|error| error.into_inner());
    let file = TempArchive::new(b"");
    write_many_entries(&file.path, 5_000, 0).unwrap();
    let _spill = SpillAt::set(64 * 1024);
    let removed = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let removed = Arc::clone(&removed);
        OpenProgressSink::new(move |sample| {
            let mut removed = removed.lock().unwrap();
            if sample.phase == OpenPhase::Reading
                && sample.total_entries.is_none()
                && removed.is_empty()
            {
                for path in spill_folder_paths() {
                    let listed = crate::archive::source::remove_listed_at(&path);
                    removed.push((listed, path.exists()));
                }
            }
        })
    };
    let opened = open_archive_with_progress(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
        None,
        &sink,
    );
    let removed = removed.lock().unwrap();
    assert_eq!(removed.len(), 1, "{removed:?}");
    assert!(removed[0].0, "the directory copy's folder was not listed");
    // Unix removes the folder at once; the copy has no name there, and
    // the open goes on with its handle. Windows keeps a folder whose file
    // is open, and offers it after the process ends.
    if cfg!(unix) {
        assert!(!removed[0].1, "the folder was left");
        opened.unwrap();
        assert!(spill_folders().is_empty());
    }
}

#[test]
fn canceling_while_the_directory_is_copied_removes_the_copy() {
    let _serial = SPILLS.lock().unwrap_or_else(|error| error.into_inner());
    let file = TempArchive::new(b"");
    write_many_entries(&file.path, 5_000, 0).unwrap();
    let _spill = SpillAt::set(64 * 1024);
    let cancel = CancellationToken::new();
    let sink = {
        let cancel = cancel.clone();
        OpenProgressSink::new(move |sample| {
            if sample.phase == OpenPhase::Reading && sample.total_entries.is_none() {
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
    assert!(matches!(opened, Err(ArchiveError::Cancelled)), "{opened:?}");
    assert!(spill_folders().is_empty());
}
