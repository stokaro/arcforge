//! The stages of an open that reported nothing before #563: each reports
//! in the phase the progress contract names, with its totals, and stops
//! when canceled right after a report of its own.

use std::sync::{Arc, Mutex};

use rars::{ArchiveVersion, Builder};

use super::user_started::many_entries::write_many_entries;
use super::*;

/// Every report an open made, however quickly they came.
fn every_report() -> (OpenProgressSink, Arc<Mutex<Vec<OpenProgress>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = {
        let seen = Arc::clone(&seen);
        OpenProgressSink::every_report(move |sample| seen.lock().unwrap().push(sample))
    };
    (sink, seen)
}

fn open_reporting(path: &Path, sink: &OpenProgressSink) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive_with_progress(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
        None,
        sink,
    )
}

/// Open `path` and cancel at the first report `stage` picks; the open must
/// end with `Cancelled`, so the stage checks Cancel after it reports.
fn cancel_at(path: &Path, stage: impl Fn(&OpenProgress) -> bool + Send + Sync + 'static) {
    let cancel = CancellationToken::new();
    let reached = Arc::new(AtomicU64::new(0));
    let sink = {
        let cancel = cancel.clone();
        let reached = Arc::clone(&reached);
        OpenProgressSink::every_report(move |sample| {
            if stage(&sample) {
                reached.fetch_add(1, Ordering::Relaxed);
                cancel.cancel();
            }
        })
    };
    let opened = open_archive_with_progress(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &cancel,
        None,
        &sink,
    );
    assert!(reached.load(Ordering::Relaxed) > 0, "the stage reported");
    assert!(matches!(opened, Err(ArchiveError::Cancelled)), "{opened:?}");
}

#[test]
fn a_zip_reports_the_second_hash_of_its_directory_as_verifying_bytes() {
    let file = TempArchive::new(b"");
    let count = 3_000;
    write_many_entries(&file.path, count, 40).unwrap();
    let length = fs::metadata(&file.path).unwrap().len();
    let (sink, seen) = every_report();
    let snapshot = open_reporting(&file.path, &sink).unwrap();
    assert_eq!(snapshot.entries.len(), count as usize);
    let seen = seen.lock().unwrap();
    let verifying: Vec<&OpenProgress> = seen
        .iter()
        .filter(|sample| sample.phase == OpenPhase::Verifying)
        .collect();
    // The directory and the end records after it, hashed again from the
    // file, then the entries.
    let hashed: Vec<&&OpenProgress> = verifying
        .iter()
        .take_while(|sample| sample.total_entries.is_none())
        .collect();
    assert!(hashed.len() >= 2, "{verifying:?}");
    let total = hashed[0].total_bytes.expect("the bytes to hash");
    assert!(total > 0 && total < length, "{total} of {length}");
    assert_eq!(hashed[0].bytes, 0);
    assert!(
        hashed
            .iter()
            .all(|sample| sample.total_bytes == Some(total))
    );
    assert!(hashed.windows(2).all(|pair| pair[0].bytes <= pair[1].bytes));
    assert_eq!(hashed.last().unwrap().bytes, total);
    assert!(
        verifying[hashed.len()..]
            .iter()
            .all(|sample| sample.total_entries == Some(u64::from(count))),
        "the entries follow the bytes"
    );
    // Names are compared as they are listed, so all of them are counted
    // only when that is done too.
    let listed = |entries| OpenProgress::entries(OpenPhase::Listing, entries, Some(count.into()));
    assert_eq!(
        &seen[seen.len() - 2..],
        [listed(u64::from(count) - 1), listed(count.into())]
    );
    // The fingerprint taken while the directory was copied is the one a
    // later read takes from the file.
    let preview = preview_entry(
        &snapshot,
        0,
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(preview.bytes.len(), 1);
    cancel_at(&file.path, |sample| {
        sample.phase == OpenPhase::Verifying && sample.total_entries.is_none() && sample.bytes > 0
    });
}

/// A RAR 5 volume set rars writes into `folder`, stored, as `name`; the
/// paths of its volumes in order.
fn volume_set(folder: &Path, name: &str) -> Vec<PathBuf> {
    let mut builder = Builder::new(ArchiveVersion::Rar50)
        .store(true)
        .volume_size(Some(16 * 1024));
    for index in 0..6_u32 {
        let data: Vec<u8> = (0..12_000u32)
            .map(|byte| (byte * 7 + index) as u8)
            .collect();
        builder
            .add_bytes(format!("part-{index}.bin").into_bytes(), data, None, None)
            .unwrap();
    }
    let volumes = builder.build_volumes(None).unwrap();
    let base = folder.join(name);
    let naming = rars::volume_name::VolumeNaming::of(ArchiveVersion::Rar50);
    volumes
        .iter()
        .enumerate()
        .map(|(index, bytes)| {
            let path = rars::volume_name::for_writing(&base, naming, index, volumes.len()).unwrap();
            fs::write(&path, bytes).unwrap();
            path
        })
        .collect()
}

#[test]
fn a_rar_volume_set_reports_each_volume_with_its_number_and_count() {
    let folder = TempArchive::new(b"");
    let volumes = volume_set(&folder.directory, "Set.rar");
    let count = volumes.len() as u64;
    assert!(count >= 4, "{count} volumes");
    for selected in [&volumes[0], &volumes[2]] {
        let (sink, seen) = every_report();
        let snapshot = open_reporting(selected, &sink).unwrap();
        assert_eq!(snapshot.entries.len(), 6);
        let seen = seen.lock().unwrap();
        let read: BTreeSet<u64> = seen
            .iter()
            .filter(|sample| sample.phase == OpenPhase::Reading && sample.volume != 0)
            .map(|sample| {
                // The set's count is known once its first volume is: the
                // first volume found from a later one is read without it.
                let known = if sample.volume == 1 && selected != &volumes[0] {
                    None
                } else {
                    Some(count)
                };
                assert_eq!(sample.total_volumes, known, "{sample:?}");
                let length = fs::metadata(&volumes[sample.volume as usize - 1])
                    .unwrap()
                    .len();
                assert_eq!(sample.total_bytes, Some(length), "{sample:?}");
                assert!(sample.bytes <= length, "{sample:?}");
                sample.volume
            })
            .collect();
        // The selected volume's headers were read already; every other one
        // reports, the last included.
        let selected_number = volumes.iter().position(|path| path == selected).unwrap() as u64 + 1;
        let expected: BTreeSet<u64> = (1..=count)
            .filter(|&volume| volume != selected_number)
            .collect();
        assert_eq!(read, expected, "{}", selected.display());
        // Read once, before the set knows its number: the set keeps that
        // parse rather than read the same headers again.
        let unnumbered: Vec<&OpenProgress> = seen
            .iter()
            .filter(|sample| sample.phase == OpenPhase::Reading && sample.volume == 0)
            .collect();
        assert!(!unnumbered.is_empty());
        assert!(
            unnumbered
                .windows(2)
                .all(|pair| pair[0].bytes <= pair[1].bytes),
            "{unnumbered:?}"
        );
    }
    cancel_at(&volumes[0], |sample| sample.volume == 3);
    // The set's count comes from a listing of its folder, which only an
    // open that reports has a use for.
    let listings = || super::super::source::LISTINGS.with(std::cell::Cell::get);
    let before = listings();
    open_reporting(&volumes[0], &OpenProgressSink::default()).unwrap();
    let quiet = listings() - before;
    let (sink, _seen) = every_report();
    let before = listings();
    open_reporting(&volumes[0], &sink).unwrap();
    assert_eq!(listings() - before, quiet + 1);
}

#[test]
fn a_7z_reports_its_header_size_as_the_reading_total() {
    let entries: Vec<(String, Vec<u8>)> = (0..400)
        .map(|index| (format!("notes/file-{index:03}.txt"), vec![b'x'; index % 7]))
        .collect();
    let borrowed: Vec<(&str, &[u8])> = entries
        .iter()
        .map(|(name, data)| (name.as_str(), data.as_slice()))
        .collect();
    let bytes = super::sevenz::sevenz_of(&borrowed);
    let file = TempArchive::new(&bytes);
    let path = file.directory.join("notes.7z");
    fs::rename(&file.path, &path).unwrap();
    // The start header names the next header; an encoded one names the
    // packed header it decodes.
    let next = 32 + u64::from_le_bytes(bytes[12..20].try_into().unwrap()) as usize;
    let size = u64::from_le_bytes(bytes[20..28].try_into().unwrap());
    let descriptor = &bytes[next..next + size as usize];
    assert_eq!(descriptor[..2], [0x17, 0x06], "an encoded header");
    let (sink, seen) = every_report();
    open_reporting(&path, &sink).unwrap();
    let seen = seen.lock().unwrap();
    let reading: Vec<&OpenProgress> = seen
        .iter()
        .filter(|sample| sample.phase == OpenPhase::Reading)
        .collect();
    let total = reading.last().unwrap().total_bytes.expect("a total");
    assert!(total > 32 + size, "{total}: the packed header counts");
    // Every byte the header's reads take is in the total, and no more.
    assert_eq!(reading.last().unwrap().bytes, total);
    assert!(reading.iter().all(|sample| sample.bytes <= total));
    assert!(
        reading
            .iter()
            .all(|sample| sample.total_bytes.is_some_and(|known| known <= total))
    );
}

/// A Windows program of `program` bytes with a stored RAR 5 archive after it.
fn self_extracting(program: usize) -> Vec<u8> {
    let mut builder = Builder::new(ArchiveVersion::Rar50).store(true);
    builder
        .add_bytes(
            b"inside.txt".to_vec(),
            b"after the program".to_vec(),
            None,
            None,
        )
        .unwrap();
    let mut bytes = b"MZ".to_vec();
    bytes.resize(program, 0);
    bytes.extend_from_slice(&builder.to_bytes().unwrap());
    bytes
}

#[test]
fn the_search_for_a_rar_after_a_program_reports_detecting() {
    let file = TempArchive::new(b"");
    let path = file.directory.join("setup.exe");
    let bytes = self_extracting(3 << 20);
    fs::write(&path, &bytes).unwrap();
    let (sink, seen) = every_report();
    let snapshot = open_reporting(&path, &sink).unwrap();
    assert_eq!(snapshot.entries[0].name.display, "inside.txt");
    let seen = seen.lock().unwrap();
    let detecting: Vec<&OpenProgress> = seen
        .iter()
        .filter(|sample| sample.phase == OpenPhase::Detecting)
        .collect();
    let scanned = (rars::SFX_SCAN_LIMIT as u64 + 8).min(bytes.len() as u64);
    assert!(detecting.len() > 4, "{detecting:?}");
    assert!(
        detecting
            .iter()
            .all(|sample| sample.total_bytes == Some(scanned) && sample.bytes <= scanned)
    );
    // Detection searches once, and the open starts where it found the
    // archive: one run that only counts up and ends with all it scanned.
    assert!(
        detecting
            .windows(2)
            .all(|pair| pair[0].bytes <= pair[1].bytes),
        "{detecting:?}"
    );
    let starts = detecting.iter().filter(|sample| sample.bytes == 0).count();
    assert_eq!(starts, 1, "{detecting:?}");
    assert_eq!(detecting.last().unwrap().bytes, scanned, "{detecting:?}");
    // Reading follows the search.
    let first_reading = seen
        .iter()
        .position(|sample| sample.phase == OpenPhase::Reading)
        .unwrap();
    assert!(
        seen[..first_reading]
            .iter()
            .all(|sample| sample.phase == OpenPhase::Detecting)
    );
    cancel_at(&path, |sample| {
        sample.phase == OpenPhase::Detecting && sample.bytes > 0
    });
    // A short program reads less than 1 MiB to search: nothing to report.
    let small = file.directory.join("small.exe");
    fs::write(&small, self_extracting(4096)).unwrap();
    let (sink, seen) = every_report();
    open_reporting(&small, &sink).unwrap();
    assert!(
        !seen
            .lock()
            .unwrap()
            .iter()
            .any(|sample| sample.phase == OpenPhase::Detecting)
    );
}

#[test]
fn scan_for_entries_reports_inside_a_streamed_entry_and_at_its_end() {
    let data: Vec<u8> = (0..3_000_000_u32)
        .map(|value| (value % 251) as u8)
        .collect();
    let mut streamed = EntryFixture::stored(b"large.bin", &data);
    streamed.descriptor = Some(true);
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"first.txt", b"first"),
            streamed,
            EntryFixture::stored(b"last.txt", b"last"),
        ],
        b"",
    );
    let data_start = fixture.data_offsets[1] as u64;
    let data_end = data_start + data.len() as u64;
    // Without its directory the entries are found by scanning.
    let file = TempArchive::new(&fixture.bytes[..fixture.central_offset]);
    let length = fixture.central_offset as u64;
    let (sink, seen) = every_report();
    let snapshot = scan_entries_with_progress(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
        &sink,
    )
    .unwrap();
    assert_eq!(snapshot.entries.len(), 3);
    assert_eq!(snapshot.entries[1].size, data.len() as u64);
    let seen = seen.lock().unwrap();
    let inside = seen
        .iter()
        .filter(|sample| {
            sample.phase == OpenPhase::Reading
                && sample.entries == 1
                && sample.bytes > data_start + 64 * 1024
                && sample.bytes < data_end
        })
        .count();
    assert!(inside >= 10, "{inside} reports inside the streamed entry");
    let reading: Vec<&OpenProgress> = seen
        .iter()
        .filter(|sample| sample.phase == OpenPhase::Reading)
        .collect();
    assert!(
        reading
            .windows(2)
            .all(|pair| pair[0].bytes <= pair[1].bytes)
    );
    assert_eq!(
        **reading.last().unwrap(),
        OpenProgress {
            entries: 3,
            ..OpenProgress::bytes(OpenPhase::Reading, length, Some(length))
        }
    );
    assert_eq!(
        seen.last(),
        Some(&OpenProgress::entries(OpenPhase::Listing, 3, Some(3)))
    );
    let cancel = CancellationToken::new();
    let sink = {
        let cancel = cancel.clone();
        OpenProgressSink::every_report(move |sample| {
            if sample.phase == OpenPhase::Reading && sample.bytes > data_start + 64 * 1024 {
                cancel.cancel();
            }
        })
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
fn a_split_zip_reports_reading_its_directory_across_the_files() {
    let folder = TempArchive::new(b"");
    fs::remove_file(&folder.path).unwrap();
    super::split_zip::fixture_sets(&folder.directory);
    let last = folder.directory.join("Field.zip");
    let bytes = fs::read(&last).unwrap();
    // The end record, after which this set has no comment.
    let end = bytes.len() - 22;
    assert_eq!(bytes[end..end + 4], *b"PK\x05\x06");
    let directory = u64::from(u32::from_le_bytes(
        bytes[end + 12..end + 16].try_into().unwrap(),
    ));
    let (sink, seen) = every_report();
    let snapshot = open_reporting(&last, &sink).unwrap();
    assert_eq!(snapshot.entries.len(), 28);
    let seen = seen.lock().unwrap();
    // Before the ZIP is read from the joined files, its directory is read
    // across them, in a phase of its own: Reading counts the same bytes
    // again from 0.
    let before: Vec<&OpenProgress> = seen
        .iter()
        .take_while(|sample| sample.phase == OpenPhase::Joining)
        .collect();
    assert!(before.len() >= 28, "{seen:?}");
    assert!(
        before
            .iter()
            .all(|sample| sample.total_bytes == Some(directory) && sample.total_entries.is_none())
    );
    assert!(
        seen[before.len()..]
            .iter()
            .all(|sample| sample.phase != OpenPhase::Joining)
    );
    assert_eq!(before[0].bytes, 0);
    assert_eq!(before.last().unwrap().bytes, directory);
    assert!(before.windows(2).all(|pair| pair[0].bytes <= pair[1].bytes));
    cancel_at(&last, move |sample| {
        sample.phase == OpenPhase::Joining && sample.bytes > 0
    });
}
