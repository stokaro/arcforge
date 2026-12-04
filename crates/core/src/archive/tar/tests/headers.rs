//! Headers whose size a user-started open does not limit: many PAX records,
//! many global keys and sparse maps of any length. Memory stays bounded by
//! what the listing keeps, and every long loop stops when canceled.

use std::collections::BTreeSet;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::super::{
    ArchiveError, ArchiveLimits, CancellationToken, ExtractionLimits, ExtractionSelection,
    FilenamePolicy, IntegrityMode, StreamLimits, archive_properties, entry_properties,
    extract_archive, open_archive, test_archive,
};
use super::super::parse::SHOWN;
use super::super::pax::PaxRecord;
use super::super::sparse::inline_segments_for_tests;
use super::fixtures::{Folder, Magic, Raw};

fn open(path: &std::path::Path) -> super::super::super::ArchiveSnapshot {
    open_archive(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::user_started(),
        &CancellationToken::new(),
    )
    .unwrap()
}

fn detail(snapshot: &super::super::super::ArchiveSnapshot, id: usize, label: &str) -> String {
    entry_properties(snapshot, &snapshot.entries[id])
        .format_details
        .into_iter()
        .find(|detail| detail.label == label)
        .map(|detail| detail.value)
        .unwrap_or_default()
}

/// The data of a PAX header too large to build as records one by one.
fn pax_data(records: impl Iterator<Item = (String, Vec<u8>)>) -> Vec<u8> {
    let mut data = Vec::new();
    for (key, value) in records {
        data.extend_from_slice(&PaxRecord::new(&key, value).encode());
    }
    data
}

fn pax_header(raw: &mut Raw, typeflag: u8, data: &[u8]) {
    let header =
        super::fixtures::Header::new(Magic::Ustar, b"./PaxHeaders/x", typeflag, data.len() as u64);
    raw.header(&header).data(data);
}

#[test]
fn many_pax_headers_in_a_row_keep_the_last_value_of_each_key() {
    let mut raw = Raw::default();
    // Sixteen headers, each with a 1 MiB comment and a new path: only the
    // last path and the name of the comment are kept.
    for round in 0..16 {
        raw.pax(
            b'x',
            &[
                PaxRecord::new("comment", vec![b'c'; 1024 * 1024]),
                PaxRecord::new("path", format!("round-{round}.txt")),
                PaxRecord::new("mtime", format!("{}", 1_700_000_000 + round)),
            ],
        );
    }
    raw.file(Magic::Ustar, "short", b"data");
    let folder = Folder::new();
    let snapshot = open(&folder.write("many.tar", &raw.end()));
    assert_eq!(snapshot.entries[0].name.display, "round-15.txt");
    assert_eq!(
        snapshot.entries[0].modified_time.utc_seconds,
        Some(1_700_000_015)
    );
    assert_eq!(detail(&snapshot, 0, "Other PAX records"), "comment");
    // An empty value deletes a key, and the header field applies again.
    let mut raw = Raw::default();
    raw.pax(b'x', &[PaxRecord::new("path", "long-name.txt")])
        .pax(b'x', &[PaxRecord::new("path", "")])
        .file(Magic::Ustar, "short", b"data");
    let snapshot = open(&folder.write("deleted.tar", &raw.end()));
    assert_eq!(snapshot.entries[0].name.display, "short");
}

#[test]
fn unique_keys_are_counted_past_the_names_info_shows() {
    // 160,000 keys in one record: kept as 64 names and a count, in time
    // proportional to the record.
    let count = 160_000;
    let data = pax_data((0..count).map(|index| (format!("VENDOR.key{index}"), b"v".to_vec())));
    let mut raw = Raw::default();
    pax_header(&mut raw, b'x', &data);
    raw.file(Magic::Ustar, "keys.txt", b"k");
    let folder = Folder::new();
    let snapshot = open(&folder.write("keys.tar", &raw.end()));
    let shown = detail(&snapshot, 0, "Other PAX records");
    assert!(shown.starts_with("VENDOR.key0, VENDOR.key1,"), "{shown}");
    assert!(
        shown.ends_with(&format!(", and {} more records", count - SHOWN)),
        "{shown}"
    );
}

#[test]
fn global_keys_are_kept_once_for_the_archive() {
    let data = pax_data((0..2_000).map(|index| (format!("VENDOR.global{index}"), b"g".to_vec())));
    let mut raw = Raw::default();
    pax_header(&mut raw, b'g', &data);
    for index in 0..1_000 {
        raw.file(Magic::Ustar, &format!("file-{index}.txt"), b"f");
    }
    let folder = Folder::new();
    let snapshot = open(&folder.write("globals.tar", &raw.end()));
    assert_eq!(snapshot.entries.len(), 1_000);
    // No member carries the global keys; the archive shows them once.
    assert_eq!(detail(&snapshot, 999, "Other PAX records"), "");
    assert_eq!(
        detail(&snapshot, 999, "PAX global records"),
        "From the global header at byte 0"
    );
    let archive = archive_properties(
        &snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap()
    .format_details;
    let globals = archive
        .iter()
        .find(|detail| detail.label == "PAX global records")
        .unwrap();
    assert!(
        globals
            .value
            .ends_with(&format!(", and {} more records", 2_000 - SHOWN)),
        "{}",
        globals.value
    );
}

/// A PAX 0.1 sparse member of `segments` empty segments and one stored
/// segment of 512 bytes at the end.
fn many_segments(segments: u64) -> Vec<u8> {
    let mut map = String::with_capacity(segments as usize * 16);
    for index in 0..segments {
        map.push_str(&format!("{},0,", index * 2));
    }
    map.push_str(&format!("{},512", segments * 2));
    let mut raw = Raw::default();
    raw.pax(
        b'x',
        &[
            PaxRecord::new("GNU.sparse.size", (segments * 2 + 512).to_string()),
            PaxRecord::new("GNU.sparse.map", map),
            PaxRecord::new("GNU.sparse.name", "fragmented.img"),
        ],
    )
    .file(Magic::Ustar, "GNUSparseFile.1/fragmented.img", &[9; 512]);
    raw.end()
}

#[test]
fn a_sparse_map_of_more_than_a_million_segments_opens_and_extracts() {
    // The 16 MiB record and the million-segment caps refused this.
    let segments = 1_100_000;
    let folder = Folder::new();
    let snapshot = open(&folder.write("fragmented.tar", &many_segments(segments)));
    assert_eq!(snapshot.entries[0].name.display, "fragmented.img");
    assert!(
        detail(&snapshot, 0, "Sparse").starts_with(&format!("{} segments", segments + 1)),
        "{}",
        detail(&snapshot, 0, "Sparse")
    );
    let output = folder.path("out");
    extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &output,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let written = fs::read(output.join("fragmented.img")).unwrap();
    assert_eq!(written.len() as u64, segments * 2 + 512);
    assert!(written[..written.len() - 512].iter().all(|&byte| byte == 0));
    assert!(written[written.len() - 512..].iter().all(|&byte| byte == 9));
}

/// Restores the inline map size when a test ends.
struct InlineMaps;

impl InlineMaps {
    fn at(segments: usize) -> Self {
        inline_segments_for_tests(Some(segments));
        Self
    }
}

impl Drop for InlineMaps {
    fn drop(&mut self) {
        inline_segments_for_tests(None);
    }
}

#[test]
fn maps_in_the_map_file_read_back_in_every_format() {
    let _maps = InlineMaps::at(2);
    let expected = {
        let mut bytes = vec![0_u8; 8192];
        bytes[1024..1536].fill(b'a');
        bytes[4096..4608].fill(b'b');
        bytes[6000..6100].fill(b'c');
        bytes
    };
    let stored: Vec<u8> = [vec![b'a'; 512], vec![b'b'; 512], vec![b'c'; 100]].concat();
    let folder = Folder::new();
    let check = |name: &str, bytes: Vec<u8>| {
        let path = folder.write(name, &bytes);
        let snapshot = open(&path);
        assert_eq!(snapshot.entries[0].size, 8192, "{name}");
        let output = folder.path(&format!("{name}-out"));
        extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &output,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        let file = fs::read_dir(&output)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        assert_eq!(fs::read(file).unwrap(), expected, "{name}");
    };
    // PAX 0.1, one record.
    let mut raw = Raw::default();
    raw.pax(
        b'x',
        &[
            PaxRecord::new("GNU.sparse.size", "8192"),
            PaxRecord::new("GNU.sparse.map", "1024,512,4096,512,6000,100"),
        ],
    )
    .file(Magic::Ustar, "pax01.bin", &stored);
    check("pax01.tar", raw.end());
    // PAX 0.0 pairs, spread over two headers.
    let mut raw = Raw::default();
    raw.pax(
        b'x',
        &[
            PaxRecord::new("GNU.sparse.size", "8192"),
            PaxRecord::new("GNU.sparse.offset", "1024"),
            PaxRecord::new("GNU.sparse.numbytes", "512"),
            PaxRecord::new("GNU.sparse.offset", "4096"),
            PaxRecord::new("GNU.sparse.numbytes", "512"),
        ],
    )
    .pax(
        b'x',
        &[
            PaxRecord::new("GNU.sparse.offset", "6000"),
            PaxRecord::new("GNU.sparse.numbytes", "100"),
        ],
    )
    .file(Magic::Ustar, "pax00.bin", &stored);
    check("pax00.tar", raw.end());
}

#[test]
fn testing_a_sparse_file_stops_inside_a_hole_when_canceled() {
    // A 2^50-byte hole: the test reads zeros until it is canceled.
    let mut raw = Raw::default();
    raw.pax(
        b'x',
        &[
            PaxRecord::new("GNU.sparse.size", (1_u64 << 50).to_string()),
            PaxRecord::new("GNU.sparse.map", "0,512"),
        ],
    )
    .file(Magic::Ustar, "huge", &[1; 512]);
    let folder = Folder::new();
    let snapshot = open(&folder.write("huge.tar", &raw.end()));
    for mode in [IntegrityMode::Test, IntegrityMode::Sha256] {
        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        let reported = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&reported);
        let result = test_archive(
            &snapshot,
            &BTreeSet::new(),
            mode,
            &StreamLimits::user_started(),
            &cancel,
            &mut |progress| {
                // Progress goes on through the hole.
                if progress.bytes_done > 64 * 1024 * 1024 {
                    seen.store(true, Ordering::Relaxed);
                    stop.cancel();
                }
            },
        );
        assert!(
            matches!(result, Err(ArchiveError::Cancelled)),
            "{mode:?}: {result:?}"
        );
        assert!(reported.load(Ordering::Relaxed), "{mode:?}");
    }
}
