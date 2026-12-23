//! Members near the end of a compressed TAR, which start at a place that the
//! listing remembered.

use std::cell::Cell;
use std::fs;
use std::io::Write;
use std::path::Path;

use super::super::super::folder_index::{FolderIndex, FolderPlatform};
use super::super::super::positioned::{CacheLimits, DecodedCache, FolderReaders};
use super::super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, ExtractionLimits,
    StreamLimits, StreamTotals, begin_stream, preview_entry,
};
use super::fixtures::{Folder, Magic, Raw, open};
use super::read::noise;

thread_local! {
    /// Make every place of the next archive wrong.
    pub(in crate::archive::tar) static SPOIL: Cell<bool> = const { Cell::new(false) };
}

const FILES: usize = 30;
const SIZE: usize = 1 << 20;

fn data(index: usize) -> Vec<u8> {
    noise(SIZE, index as u64 + 1)
}

/// Thirty files of 1 MiB below one folder.
fn archive(level: flate2::Compression) -> Vec<u8> {
    let mut raw = Raw::default();
    raw.directory(Magic::Ustar, "top/");
    for index in 0..FILES {
        raw.file(Magic::Ustar, &format!("top/{index}.bin"), &data(index));
    }
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), level);
    encoder.write_all(&raw.end()).unwrap();
    encoder.finish().unwrap()
}

fn default_level() -> flate2::Compression {
    flate2::Compression::default()
}

fn preview(snapshot: &ArchiveSnapshot, index: usize) -> Result<Vec<u8>, ArchiveError> {
    let limits = ArchiveLimits {
        max_preview_bytes: SIZE as u64,
        ..ArchiveLimits::default()
    };
    let entry = id(snapshot, index);
    preview_entry(snapshot, entry, &limits, &CancellationToken::new()).map(|found| found.bytes)
}

/// The entry of a numbered file.
fn id(snapshot: &ArchiveSnapshot, index: usize) -> u64 {
    let name = format!("top/{index}.bin");
    let mut entries = snapshot.entries.iter();
    entries.find(|entry| entry.name.display == name).unwrap().id
}

fn copy(snapshot: &ArchiveSnapshot, files: &[usize]) -> Result<StreamTotals, ArchiveError> {
    let limits = StreamLimits::default();
    let mut stream = begin_stream(snapshot, &limits, &CancellationToken::new())?;
    for &index in files {
        let mut found = Vec::new();
        stream.copy_entry(id(snapshot, index), &mut found, &mut |_| {})?;
        assert!(found == data(index), "{index}");
    }
    stream.finish()
}

#[test]
fn a_late_file_needs_only_the_data_near_it() {
    let bytes = archive(default_level());
    let length = bytes.len() as u64;
    let folder = Folder::new();
    let snapshot = open(&folder.write("late.tar.gz", &bytes)).unwrap();
    for index in [FILES - 1, 17, 1] {
        let totals = copy(&snapshot, &[index]).unwrap();
        assert!(totals.bytes_read < length / 4, "{index}: {totals:?}");
        assert!(totals.bytes_discarded < 6 << 20, "{index}: {totals:?}");
    }
    // One reader jumps ahead, back and over a short distance.
    let totals = copy(&snapshot, &[0, 25, 26, 3, 9]).unwrap();
    assert!(totals.bytes_read < length, "{totals:?}");
    assert!(preview(&snapshot, FILES - 1).unwrap() == data(FILES - 1));
    // All of it in one pass reads the archive once.
    let all: Vec<_> = (0..FILES).collect();
    assert!(copy(&snapshot, &all).unwrap().bytes_read <= length);
}

/// The rule of automatic previews counts from the same place as the read.
#[test]
fn a_late_file_gets_an_automatic_preview_within_small_limits() {
    let bytes = archive(default_level());
    let folder = Folder::new();
    let snapshot = open(&folder.write("late.tar.gz", &bytes)).unwrap();
    let limits = ArchiveLimits {
        max_preview_bytes: 8 << 20,
        max_read_bytes: bytes.len() as u64 / 3,
        ..ArchiveLimits::default()
    };
    for index in 0..FILES {
        let entry = id(&snapshot, index);
        assert!(snapshot.preview_within(entry, &limits), "{index}");
        let found = preview_entry(&snapshot, entry, &limits, &CancellationToken::new());
        assert!(found.unwrap().bytes == data(index), "{index}");
    }
    let one = ArchiveLimits {
        max_preview_bytes: 64 << 10,
        ..limits
    };
    let far = (0..FILES).filter(|&index| !snapshot.preview_within(id(&snapshot, index), &one));
    assert!(far.count() > FILES / 2);
}

#[test]
fn a_folder_reads_a_late_file_without_the_ones_before() {
    let folder = Folder::new();
    let path = folder.write("late.tar.gz", &archive(default_level()));
    let snapshot = open(&path).unwrap();
    let cancel = CancellationToken::new();
    let limits = ArchiveLimits::default();
    let index = FolderIndex::build(
        &snapshot,
        FolderPlatform::MacOs,
        &ExtractionLimits::default(),
        &cancel,
    )
    .unwrap();
    let cache = CacheLimits {
        max_files: 100,
        max_bytes: 64 << 20,
    };
    let late = index.for_entry(id(&snapshot, 28)).unwrap();
    let cache = DecodedCache::for_folder(snapshot, cache, &limits, &cancel).unwrap();
    let readers = FolderReaders::new(cache, 2);
    let limits = StreamLimits::user_started();
    let mut total = 0;
    let found = readers
        .read_at(&index, late, 1000, 5000, &limits, &cancel, &mut |at| {
            assert!(at.decoded <= at.total);
            total = at.total;
        })
        .unwrap();
    assert!(found == data(28)[1000..6000]);
    assert!(total < 20 << 20, "{total}");
}

#[test]
fn headers_on_the_way_are_still_checked_once() {
    let bytes = archive(default_level());
    let folder = Folder::new();
    let snapshot = open(&folder.write("late.tar.gz", &bytes)).unwrap();
    let top = snapshot
        .entries
        .iter()
        .find(|entry| entry.id != id(&snapshot, 0));
    let top = top.filter(|entry| entry.name.display == "top/").unwrap().id;
    let last = id(&snapshot, FILES - 1);
    let limits = StreamLimits::default();
    for order in [[top, last], [last, top]] {
        let mut stream = begin_stream(&snapshot, &limits, &CancellationToken::new()).unwrap();
        stream.preflight_entries(&mut order.into_iter()).unwrap();
        for entry in order {
            stream
                .copy_entry(entry, &mut std::io::sink(), &mut |_| {})
                .unwrap();
        }
        let read = stream.finish().unwrap().bytes_read;
        assert!(read <= bytes.len() as u64, "{order:?}: {read}");
    }
}

#[test]
fn a_test_of_one_late_file_still_checks_the_whole_stream() {
    let bytes = archive(default_level());
    let length = bytes.len() as u64;
    let folder = Folder::new();
    let snapshot = open(&folder.write("late.tar.gz", &bytes)).unwrap();
    let last = id(&snapshot, FILES - 1);
    let limits = StreamLimits::default();
    for before in [None, Some(FILES - 2)] {
        let mut stream = begin_stream(&snapshot, &limits, &CancellationToken::new()).unwrap();
        if let Some(index) = before {
            let entry = id(&snapshot, index);
            stream
                .copy_entry(entry, &mut std::io::sink(), &mut |_| {})
                .unwrap();
        }
        let mut sink = std::io::sink();
        let entry = stream.verify_entry(last, &mut sink, &mut |_| {}).unwrap();
        assert!(entry.crc32_verified);
        let read = stream.finish().unwrap().bytes_read;
        assert!(read >= length, "{before:?}: {read} of {length}");
    }
}

/// Change one byte of the archive in place and keep its size and time.
fn change(path: &Path, at: usize) {
    let modified = fs::metadata(path).unwrap().modified().unwrap();
    let mut bytes = fs::read(path).unwrap();
    bytes[at] ^= 1;
    let mut file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.write_all(&bytes).unwrap();
    file.set_modified(modified).unwrap();
}

#[test]
fn changed_data_behind_a_place_is_refused() {
    // Stored blocks still decode after a change, so only the checksum that
    // the listing took shows it.
    let bytes = archive(flate2::Compression::none());
    let folder = Folder::new();
    let path = folder.write("changed.tar.gz", &bytes);
    let snapshot = open(&path).unwrap();
    change(&path, bytes.len() - SIZE / 2);
    let found = preview(&snapshot, FILES - 1);
    assert_eq!(found, Err(ArchiveError::SourceChanged));
    let last = id(&snapshot, FILES - 1);
    let mut stream = begin_stream(
        &snapshot,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let copied = stream.copy_entry(last, &mut std::io::sink(), &mut |_| {});
    assert_eq!(copied.map(drop), Err(ArchiveError::SourceChanged));
    drop(stream);
    // The files before it are what they were.
    copy(&snapshot, &[FILES - 3]).unwrap();
}

#[test]
fn a_wrong_place_falls_back_to_the_start() {
    let bytes = archive(default_level());
    let length = bytes.len() as u64;
    let folder = Folder::new();
    let path = folder.write("late.tar.gz", &bytes);
    SPOIL.set(true);
    let snapshot = open(&path).unwrap();
    assert!(!SPOIL.get());
    let totals = copy(&snapshot, &[FILES - 1, 20]).unwrap();
    assert!(totals.bytes_read > length, "{totals:?}");
}
