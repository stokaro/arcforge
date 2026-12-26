//! A help file made by chmcmd of Free Pascal, and files built here from its
//! parts for what that program does not write: hostile names, wrong lengths,
//! other versions, damaged tables.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use super::format::{Contents, Section, read as read_contents, recognizes};
use crate::archive::members::test_support::{
    cancel_inside, change_bytes, copy, detail, entry, extract_refusal,
    leaves_out_what_a_test_finds, names, open_with, opened, read, refused, test,
};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{open_archive_for_preview, preview_entry};
use crate::archive::source::HostFile;
use crate::archive::{
    ArchiveCapability, ArchiveError, ArchiveLimits, CancellationToken, DecoderMemory, EntryKind,
    FilenamePolicy, OpenProgressSink, StreamLimits, TestOutcome,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/chm")
        .join(name)
}

fn pages() -> Vec<u8> {
    std::fs::read(fixture("pages.chm")).unwrap()
}

const CONTROL: &str = "::DataSpace/Storage/MSCompressed/ControlData";
const TABLE: &str = "::DataSpace/Storage/MSCompressed/Transform/{7FC28940-9D31-11D0-9B27-00A0C91E9C7C}/InstanceData/ResetTable";
const CONTENT: &str = "::DataSpace/Storage/MSCompressed/Content";
const FRAME: usize = 0x8000;
const PAGE: usize = 4096;

/// A directory entry: its name, section, offset and size.
type Entry = (String, u64, u64, u64);

fn number(value: u64) -> Vec<u8> {
    let mut bytes = vec![(value & 0x7f) as u8];
    let mut left = value >> 7;
    while left > 0 {
        bytes.push((left & 0x7f) as u8 | 0x80);
        left >>= 7;
    }
    bytes.reverse();
    bytes
}

/// A CHM file of `version` with these entries and this data.
fn build(version: u32, entries: &[Entry], data: &[u8]) -> Vec<u8> {
    let mut pages: Vec<(Vec<u8>, u16)> = vec![(Vec::new(), 0)];
    for (name, section, offset, size) in entries {
        let mut entry = number(name.len() as u64);
        entry.extend_from_slice(name.as_bytes());
        for value in [*section, *offset, *size] {
            entry.extend(number(value));
        }
        if pages.last().unwrap().0.len() + entry.len() > PAGE - 0x14 - 2 {
            pages.push((Vec::new(), 0));
        }
        let page = pages.last_mut().unwrap();
        page.0.extend(entry);
        page.1 += 1;
    }
    let header_len = if version == 2 { 0x58 } else { 0x60 };
    let directory_len = 0x54 + pages.len() * PAGE;
    let mut bytes = b"ITSF".to_vec();
    for word in [version, header_len, 1, 0, 0x0409] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes.resize(0x48, 0);
    for long in [
        u64::from(header_len),
        directory_len as u64,
        u64::from(header_len) + directory_len as u64,
    ] {
        bytes.extend_from_slice(&long.to_le_bytes());
    }
    bytes.truncate(header_len as usize);
    let at = bytes.len();
    bytes.extend_from_slice(b"ITSP");
    bytes.resize(at + 0x54, 0);
    let mut set = |offset: usize, value: u32| {
        bytes[at + offset..at + offset + 4].copy_from_slice(&value.to_le_bytes());
    };
    set(4, 1);
    set(8, 0x54);
    set(0x10, PAGE as u32);
    set(0x20, 0);
    set(0x2c, pages.len() as u32);
    for (index, (entries, count)) in pages.iter().enumerate() {
        let start = bytes.len();
        bytes.extend_from_slice(b"PMGL");
        bytes.extend_from_slice(&((PAGE - 0x14 - entries.len()) as u32).to_le_bytes());
        bytes.extend_from_slice(&[0; 8]);
        let next = if index + 1 < pages.len() {
            index as u32 + 1
        } else {
            u32::MAX
        };
        bytes.extend_from_slice(&next.to_le_bytes());
        bytes.extend_from_slice(entries);
        bytes.resize(start + PAGE - 2, 0);
        bytes.extend_from_slice(&count.to_le_bytes());
    }
    bytes.extend_from_slice(data);
    bytes
}

fn stored(name: &str, offset: u64, size: u64) -> Entry {
    (name.to_owned(), 0, offset, size)
}

/// A file with one stored entry.
fn one(name: &str, data: &[u8]) -> Vec<u8> {
    build(3, &[stored(name, 0, data.len() as u64)], data)
}

/// The directory and the data of the fixture, to build another file from.
fn parts() -> (Vec<Entry>, Vec<u8>) {
    let path = fixture("pages.chm");
    let source =
        HostFile::from_open(path.clone(), std::fs::File::open(path).unwrap(), None, true).unwrap();
    let limits = ArchiveLimits::default();
    let mut reader = BudgetReader::over_source(
        std::sync::Arc::new(source),
        None,
        &limits,
        &CancellationToken::new(),
    );
    let Contents {
        data_at, records, ..
    } = read_contents(&mut reader, &limits, &OpenProgressSink::default()).unwrap();
    let entries = records
        .into_iter()
        .map(|record| {
            let section = match record.section {
                Section::Stored => 0,
                Section::Lzx => 1,
                Section::Other(other) => other,
            };
            let name = String::from_utf8(record.name).unwrap();
            (name, section, record.offset, record.size)
        })
        .collect();
    (entries, pages()[data_at as usize..].to_vec())
}

fn part<'a>(entries: &'a mut [Entry], name: &str) -> &'a mut Entry {
    entries.iter_mut().find(|entry| entry.0 == name).unwrap()
}

/// A frame of LZX with one block that is not compressed. The first frame
/// after a start of the decoder has the header.
fn frame(data: &[u8]) -> Vec<u8> {
    assert!(data.len().is_multiple_of(2) && data.len() <= FRAME);
    // One bit for no x86 translation, three for the kind of block, 24 for
    // its size, four to the next word; then three old distances of 1.
    let bits = (3_u32 << 28) | ((data.len() as u32) << 4);
    let mut bytes = Vec::new();
    for word in [(bits >> 16) as u16, bits as u16] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    for _ in 0..3 {
        bytes.extend_from_slice(&1_u32.to_le_bytes());
    }
    bytes.extend_from_slice(data);
    bytes
}

/// A file with `files` of the decoded section, whose frames are `frames`.
/// The decoder starts anew at each. The table says that the section has
/// `span` bytes in `count` frames.
fn compressed(files: &[Entry], frames: &[Vec<u8>], span: u64, count: u32) -> Vec<u8> {
    let mut control = [0_u8; 28];
    control[..4].copy_from_slice(&6_u32.to_le_bytes());
    control[4..8].copy_from_slice(b"LZXC");
    for (at, value) in [(8, 2_u32), (12, 1), (16, 2), (20, 1)] {
        control[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    let content: Vec<u8> = frames.concat();
    let mut table = Vec::new();
    for word in [2, count, 8, 0x28] {
        table.extend_from_slice(&word.to_le_bytes());
    }
    for long in [span, content.len() as u64, FRAME as u64] {
        table.extend_from_slice(&long.to_le_bytes());
    }
    let mut at = 0_u64;
    for frame in frames {
        table.extend_from_slice(&at.to_le_bytes());
        at += frame.len() as u64;
    }
    let table_size = 0x28 + u64::from(count) * 8;
    let mut entries = files.to_vec();
    entries.push(stored(CONTENT, 0, content.len() as u64));
    entries.push(stored(CONTROL, content.len() as u64, 28));
    entries.push(stored(TABLE, content.len() as u64 + 28, table_size));
    let mut data = content;
    data.extend_from_slice(&control);
    data.extend(table);
    build(3, &entries, &data)
}

fn packed(name: &str, offset: u64, size: u64) -> Entry {
    (name.to_owned(), 1, offset, size)
}

fn invalid_archive(error: &ArchiveError) -> bool {
    matches!(error, ArchiveError::InvalidArchive(_))
}

#[test]
fn chm_lists_the_pages_and_not_the_streams_of_the_viewer() {
    let snapshot = open_with(&fixture("pages.chm"), &ArchiveLimits::default()).unwrap();
    assert_eq!(snapshot.capabilities.provider, "chm-rs");
    assert_eq!(snapshot.capabilities.format.id, "chm");
    assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    assert_eq!(
        names(&snapshot),
        [
            "sub/",
            "_#_README_#_",
            "index.html",
            "sub/long.html",
            "noise.bin"
        ]
    );
    assert_eq!(snapshot.entries[0].kind, EntryKind::Directory);
    let codecs: Vec<_> = snapshot
        .entries
        .iter()
        .map(|entry| entry.container.codec.as_deref())
        .collect();
    assert_eq!(
        codecs,
        [None, Some("stored"), Some("lzx"), Some("lzx"), Some("lzx")]
    );
    let manifest = std::fs::read_to_string(fixture("manifest.txt")).unwrap();
    for entry in &snapshot.entries[1..] {
        let bytes = read(&snapshot, entry.id).unwrap();
        let digest = format!("{:x}", Sha256::digest(&bytes));
        let line = format!(
            "entry pages.chm {} {digest} {}",
            bytes.len(),
            entry.name.shown()
        );
        assert!(manifest.lines().any(|row| row == line), "{line}");
    }
    for (label, value) in [
        ("Title", "Pages"),
        ("First page", "index.html"),
        ("Written by", "HHA Version 4.74.8702"),
        ("Windows language ID", "0x0409"),
        ("Format version", "3"),
        ("Internal streams", "12, not listed"),
        ("LZX window", "64 KiB"),
    ] {
        assert_eq!(
            detail(&snapshot, None, label).as_deref(),
            Some(value),
            "{label}"
        );
    }
}

#[test]
fn chm_test_says_that_nothing_checks_the_data() {
    let snapshot = open_with(&fixture("pages.chm"), &ArchiveLimits::default()).unwrap();
    assert!(snapshot.capabilities.supports(ArchiveCapability::Test));
    let report = test(&snapshot);
    assert!(
        matches!(report.outcome, TestOutcome::Unverified),
        "{report:?}"
    );
    assert_eq!((report.damaged, report.verified), (0, 0), "{report:?}");
    assert!(
        report
            .checks
            .iter()
            .any(|text| text.contains("no checksum")),
        "{:?}",
        report.checks
    );
}

#[test]
fn chm_a_file_is_read_from_the_last_start_of_the_decoder() {
    let snapshot = open_with(&fixture("pages.chm"), &ArchiveLimits::default()).unwrap();
    let noise = entry(&snapshot, "noise.bin").id;
    // It starts at byte 92,688, and the decoder starts anew at 65,536.
    assert_eq!(snapshot.session.decoded_before(noise), 92_688 - 65_536);
    let policy = FilenamePolicy::default();
    let mut stream = snapshot
        .session
        .begin_stream(&policy, &StreamLimits::default(), &CancellationToken::new())
        .unwrap();
    let mut bytes = Vec::new();
    stream.copy_entry(noise, &mut bytes, &mut |_| {}).unwrap();
    assert_eq!(bytes.len(), 2056);
    let totals = stream.finish().unwrap();
    assert_eq!(totals.bytes_discarded, 92_688 - 65_536);
    // The first two of its frames, with 10,910 packed bytes, are not read.
    assert!(totals.bytes_read < 17_490 - 10_000, "{totals:?}");
}

#[test]
fn chm_one_pass_decodes_each_frame_once() {
    let snapshot = open_with(&fixture("pages.chm"), &ArchiveLimits::default()).unwrap();
    let policy = FilenamePolicy::default();
    let mut stream = snapshot
        .session
        .begin_stream(&policy, &StreamLimits::default(), &CancellationToken::new())
        .unwrap();
    for entry in &snapshot.entries {
        stream
            .copy_entry(entry.id, &mut io::sink(), &mut |_| {})
            .unwrap();
    }
    let totals = stream.finish().unwrap();
    assert!(totals.bytes_read < 17_490 + 1024, "{totals:?}");
}

#[test]
fn chm_is_recognized_by_its_signature_and_version() {
    let bytes = pages();
    assert!(recognizes(&bytes));
    assert!(!recognizes(b"ITSF"));
    assert!(!recognizes(b""));
    assert!(!recognizes(b"ITSF\0\0\0\0"));
    // Microsoft Help 2 is another container.
    assert!(!recognizes(b"ITOLITLS\x01\0\0\0"));

    let mut other = bytes.clone();
    other[4] = 4;
    let error = refused(&other);
    assert!(
        matches!(&error, ArchiveError::Unsupported(text) if text.contains("version 4")),
        "{error:?}"
    );
}

/// No program that writes version 2 was found, so its layout is taken from
/// chm-rs: a shorter header, and the data where the directory ends.
#[test]
fn chm_version_2_has_its_data_after_the_directory() {
    let bytes = build(2, &[stored("/page.html", 0, 4)], b"page");
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(names(&snapshot), ["page.html"]);
    assert_eq!(read(&snapshot, 0).unwrap(), b"page");
    assert_eq!(
        detail(&snapshot, None, "Format version").as_deref(),
        Some("2")
    );
}

#[test]
fn chm_a_title_follows_the_language_of_the_file() {
    // "Привет" in Windows-1251, with the language ID of Russian.
    let mut system = vec![3, 0, 0, 0];
    system.extend_from_slice(&[4, 0, 4, 0, 0x19, 4, 0, 0]);
    system.extend_from_slice(&[3, 0, 7, 0, 0xcf, 0xf0, 0xe8, 0xe2, 0xe5, 0xf2, 0]);
    let title = |system: &[u8]| {
        let entries = [stored("/#SYSTEM", 0, system.len() as u64)];
        let (_folder, snapshot) = opened(&build(3, &entries, system));
        assert!(snapshot.entries.is_empty());
        detail(&snapshot, None, "Title")
    };
    assert_eq!(title(&system).as_deref(), Some("Привет"));
    // The same bytes in the code pages of Greek and of Polish.
    for (language, expected) in [(0x08, "Οπθβες"), (0x15, "Ďđčâĺň")] {
        system[8] = language;
        assert_eq!(title(&system).as_deref(), Some(expected));
    }
    system[8] = 0x19;
    // A length past the end of the stream ends what is read of it.
    system[14] = 200;
    assert_eq!(title(&system), None);
}

#[test]
fn chm_dangerous_names_are_not_extracted() {
    for name in [
        "/../evil",
        "/sub/../../evil",
        "//evil",
        "/C:/evil",
        "/..\\evil",
        // The format starts every name with a slash. Without one it is
        // listed all the same.
        "../evil",
    ] {
        let (_folder, snapshot) = opened(&one(name, b"1"));
        // The file can still be read.
        assert_eq!(read(&snapshot, 0).unwrap(), b"1", "{name}");
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{name}: {error:?}"
        );
    }
}

#[test]
fn chm_a_backslash_separates_folders() {
    let (_folder, snapshot) = opened(&one("/sub\\page.htm", b"1"));
    assert_eq!(snapshot.entries[0].name.display, "sub/page.htm");
}

#[test]
fn chm_names_that_occur_twice_and_unknown_sections_are_reported() {
    let entries = [
        stored("/a", 0, 1),
        stored("/a", 1, 1),
        ("/b".to_owned(), 7, 0, 1),
    ];
    let (_folder, snapshot) = opened(&build(3, &entries, b"12"));
    assert!(snapshot.entries[1].warnings[0].contains("also occurs at entry 0"));
    assert_eq!(read(&snapshot, 1).unwrap(), b"2");
    let error = read(&snapshot, 2).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::Unsupported(text) if text.contains("section 7")),
        "{error:?}"
    );
    assert!(snapshot.session.extraction_skip(2).is_some());
}

#[test]
fn chm_a_directory_that_is_damaged_does_not_open() {
    let good = one("/a", b"1");
    let page = 0x60 + 0x54;
    let change = |at: usize, bytes: &[u8]| {
        let mut other = good.clone();
        other[at..at + bytes.len()].copy_from_slice(bytes);
        other
    };
    let many: Vec<Entry> = (0..400)
        .map(|index| stored(&format!("/page {index}.html"), 0, 1))
        .collect();
    let mut cycle = build(3, &many, b"1");
    // The second page names itself as the next one.
    let second = page + PAGE + 0x10;
    cycle[second..second + 4].copy_from_slice(&1_u32.to_le_bytes());
    for (what, bytes) in [
        ("cut in the header", good[..0x50].to_vec()),
        ("cut in the directory", good[..page + 100].to_vec()),
        ("directory past the end", change(0x50, &[0xff; 8])),
        ("data past the end", change(0x58, &[0xff; 4])),
        ("no directory header", change(0x60, b"XXXX")),
        ("tiny pages", change(0x60 + 0x10, &1_u32.to_le_bytes())),
        ("huge pages", change(0x60 + 0x10, &[0xff; 4])),
        ("too many pages", change(0x60 + 0x2c, &[0xff; 4])),
        ("no such page", change(0x60 + 0x20, &5_u32.to_le_bytes())),
        ("no page header", change(page, b"PMGI")),
        ("free space past the page", change(page + 4, &[0xff; 4])),
        ("too many entries", change(page + PAGE - 2, &[9, 0])),
        ("too few entries", change(page + PAGE - 2, &[0, 0])),
        ("a name past the page", change(page + 0x14, &[0xff, 0x7f])),
        ("a cycle of pages", cycle),
    ] {
        let error = refused(&bytes);
        assert!(invalid_archive(&error), "{what}: {error:?}");
    }
}

#[test]
fn chm_a_file_cut_short_lists_everything_and_reads_what_is_there() {
    let whole = pages();
    let (_folder, snapshot) = opened(&whole[..whole.len() - 3000]);
    assert_eq!(snapshot.entries.len(), 5);
    assert!(
        snapshot.warnings[0].contains("bytes before its data does"),
        "{:?}",
        snapshot.warnings
    );
    assert_eq!(
        read(&snapshot, entry(&snapshot, "_#_README_#_").id)
            .unwrap()
            .len(),
        136
    );
    let report = test(&snapshot);
    assert!(matches!(report.outcome, TestOutcome::Damaged), "{report:?}");
}

#[test]
fn chm_offsets_past_the_data_are_damage_of_that_file() {
    let (_folder, snapshot) = opened(&build(
        3,
        &[stored("/good", 0, 4), stored("/long", 2, 1 << 40)],
        b"good",
    ));
    assert_eq!(read(&snapshot, 0).unwrap(), b"good");
    let error = copy(
        &snapshot,
        1,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut io::sink(),
    )
    .unwrap_err();
    assert!(invalid_archive(&error), "{error:?}");
    assert!(snapshot.entries[1].warnings[0].starts_with("Damaged: "));

    // The same in the compressed section.
    let (mut entries, data) = parts();
    part(&mut entries, "/noise.bin").3 = 1 << 40;
    let (_folder, snapshot) = opened(&build(3, &entries, &data));
    let long = entry(&snapshot, "noise.bin");
    assert!(long.warnings[0].contains("past the end"), "{long:?}");
    assert_eq!(
        read(&snapshot, entry(&snapshot, "index.html").id)
            .unwrap()
            .len(),
        64
    );
}

/// The table can claim any size for the compressed section. Reading ends
/// where its frames do.
#[test]
fn chm_a_declared_size_larger_than_the_data_ends_as_damage() {
    let frames = [frame(&[b'a'; FRAME]), frame(&[b'b'; FRAME])];
    let span = 1_u64 << 40;
    let count = (span / FRAME as u64) as u32;
    let bytes = compressed(&[packed("/huge", 0, span)], &frames, span, count);
    let (_folder, snapshot) = opened(&bytes);
    let began = Instant::now();
    let mut output = Vec::new();
    let error = copy(
        &snapshot,
        0,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut output,
    )
    .unwrap_err();
    assert!(invalid_archive(&error), "{error:?}");
    assert!(output.len() <= 2 * FRAME, "{}", output.len());
    assert!(began.elapsed() < Duration::from_secs(20));
}

#[test]
fn chm_the_last_frame_can_be_shorter() {
    let frames = [frame(&[b'a'; FRAME]), frame(b"the end.")];
    let span = FRAME as u64 + 8;
    let files = [packed("/a", 0, FRAME as u64), packed("/b", FRAME as u64, 8)];
    let (_folder, snapshot) = opened(&compressed(&files, &frames, span, 2));
    assert_eq!(read(&snapshot, 0).unwrap(), [b'a'; FRAME]);
    assert_eq!(read(&snapshot, 1).unwrap(), b"the end.");
}

#[test]
fn chm_a_damaged_description_of_the_compressed_files_leaves_the_others() {
    let (entries, data) = parts();
    let offset = |name: &str| {
        let at = entries.iter().find(|entry| entry.0 == name).unwrap().2;
        usize::try_from(at).unwrap()
    };
    let (control, table) = (offset(CONTROL), offset(TABLE));
    let with = |at: usize, bytes: &[u8]| {
        let mut data = data.clone();
        data[at..at + bytes.len()].copy_from_slice(bytes);
        build(3, &entries, &data)
    };
    let missing: Vec<Entry> = entries
        .iter()
        .filter(|entry| entry.0 != TABLE)
        .cloned()
        .collect();
    for (what, bytes) in [
        ("signature", with(control + 4, b"XXXX")),
        ("reset interval", with(control + 12, &[0; 4])),
        ("table size", with(table + 4, &[0xff; 4])),
        ("table offset", with(table + 12, &[0xff; 4])),
        ("section size", with(table + 16, &[0xff; 8])),
        ("packed size", with(table + 24, &[0xff; 8])),
        ("no table", build(3, &missing, &data)),
    ] {
        let (_folder, snapshot) = opened(&bytes);
        let page = entry(&snapshot, "index.html").id;
        let error = read(&snapshot, page).unwrap_err();
        assert!(invalid_archive(&error), "{what}: {error:?}");
        let readme = entry(&snapshot, "_#_README_#_").id;
        assert_eq!(read(&snapshot, readme).unwrap().len(), 136, "{what}");
        let report = test(&snapshot);
        assert!(
            matches!(report.outcome, TestOutcome::Damaged),
            "{what}: {report:?}"
        );
    }
    for (what, bytes) in [
        ("version", with(control + 8, &[9, 0, 0, 0])),
        ("window", with(control + 16, &[3, 0, 0, 0])),
        ("frame size", with(table + 32, &[1, 0, 0, 0])),
    ] {
        let (_folder, snapshot) = opened(&bytes);
        let page = entry(&snapshot, "index.html");
        assert!(page.warnings[0].starts_with("Not read: "), "{what}");
        let error = read(&snapshot, page.id).unwrap_err();
        assert!(
            matches!(error, ArchiveError::Unsupported(_)),
            "{what}: {error:?}"
        );
    }
}

/// lzxd can panic on such data. Nothing of that leaves the reader.
#[test]
fn chm_damaged_lzx_data_is_an_error_of_its_files() {
    let (entries, data) = parts();
    let content = entries.iter().find(|entry| entry.0 == CONTENT).unwrap().2 as usize;
    for fill in [0_u8, 0x55, 0xaa, 0xff] {
        let mut data = data.clone();
        data[content..content + 2000].fill(fill);
        let (_folder, snapshot) = opened(&build(3, &entries, &data));
        let error = read(&snapshot, entry(&snapshot, "sub/long.html").id).unwrap_err();
        assert!(invalid_archive(&error), "{fill:#x}: {error:?}");
        // This file is after the next start of the decoder.
        let noise = read(&snapshot, entry(&snapshot, "noise.bin").id).unwrap();
        assert_eq!(noise.len(), 2056, "{fill:#x}");
        leaves_out_what_a_test_finds(&snapshot);
    }
}

#[test]
fn chm_limits_stop_the_list_and_the_output() {
    let path = fixture("pages.chm");
    for limits in [
        ArchiveLimits {
            max_entries: 3,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_read_bytes: 200,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 100,
            ..ArchiveLimits::default()
        },
    ] {
        let error = open_with(&path, &limits).unwrap_err();
        assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    }
    let snapshot = open_with(&path, &ArchiveLimits::default()).unwrap();
    let long = entry(&snapshot, "sub/long.html").id;
    for limits in [
        StreamLimits {
            max_entry_bytes: 89_872,
            ..StreamLimits::user_started()
        },
        StreamLimits {
            max_total_bytes: 89_872,
            ..StreamLimits::user_started()
        },
    ] {
        let mut output = Vec::new();
        let error = copy(
            &snapshot,
            long,
            &limits,
            &CancellationToken::new(),
            &mut output,
        )
        .unwrap_err();
        assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
        assert!(output.len() <= 89_872);
    }
    let limits = ArchiveLimits {
        max_preview_bytes: 1000,
        ..ArchiveLimits::default()
    };
    assert!(matches!(
        preview_entry(&snapshot, long, &limits, &CancellationToken::new()),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let limits = ArchiveLimits {
        decoder_memory: DecoderMemory::Background(16 * 1024),
        ..ArchiveLimits::default()
    };
    assert!(matches!(
        preview_entry(&snapshot, long, &limits, &CancellationToken::new()),
        Err(ArchiveError::MemoryNeeded { .. })
    ));
}

#[test]
fn chm_cancel_stops_inside_one_file() {
    const FRAMES: usize = 256;
    let size = (FRAMES * FRAME) as u64;
    let frames = vec![frame(&[b'a'; FRAME]); FRAMES];
    let bytes = compressed(&[packed("/large", 0, size)], &frames, size, FRAMES as u32);
    let (_folder, snapshot) = opened(&bytes);
    cancel_inside(&snapshot, 0, 1 << 20);

    let (_folder, snapshot) = opened(&one("/stored", &vec![b'a'; 8 << 20]));
    cancel_inside(&snapshot, 0, 1 << 20);
}

#[test]
fn chm_opens_without_a_private_copy_for_a_preview() {
    let snapshot = open_archive_for_preview(
        &fixture("pages.chm"),
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(snapshot.capabilities.provider, "chm-rs");
    let record = crate::archive::support::format_record("chm").unwrap();
    assert!(crate::archive::support::read_by_preview_hosts(record));
}

/// Every byte of the headers, the directory, the control data and the tables
/// is changed in a small file, and a sample in the fixture, whose data takes
/// longer to decode.
#[test]
fn chm_changed_bytes_never_panic_or_hang() {
    let files = [stored("/stored", 0, 4), packed("/page", 0, 8)];
    let small = compressed(&files, &[frame(b"the end.")], 8, 1);
    let page = 0x60 + 0x54;
    let unused = page + 400..page + PAGE - 2;
    assert!(small[unused.clone()].iter().all(|&byte| byte == 0));
    let positions = (0..small.len()).filter(|at| !unused.contains(at));
    let opened = change_bytes(&small, positions);
    assert!(opened > 500, "only {opened} copies opened");

    let original = pages();
    let opened = change_bytes(&original, (0..original.len()).step_by(211));
    assert!(opened > 100, "only {opened} copies opened");
}

/// 600 files on several pages of the directory.
fn many_pages() -> (Vec<u8>, usize) {
    let files: Vec<Entry> = (0..600)
        .map(|index| stored(&format!("/page {index:03}.html"), 0, 1))
        .collect();
    let bytes = build(3, &files, b"1");
    let pages = u32::from_le_bytes(bytes[0x60 + 0x2c..][..4].try_into().unwrap());
    assert!(pages > 2);
    (bytes, pages as usize)
}

const FIRST_PAGE: usize = 0x60 + 0x54;

#[test]
fn chm_the_list_is_read_from_its_first_page_whatever_the_header_names() {
    let (good, pages) = many_pages();
    let revision = |bytes: &[u8]| {
        let (_folder, snapshot) = opened(bytes);
        assert_eq!(snapshot.entries.len(), 600);
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
    };
    revision(&good);
    for named in 1..pages {
        let mut bytes = good.clone();
        bytes[0x60 + 0x20..][..4].copy_from_slice(&(named as u32).to_le_bytes());
        for index in 1..pages {
            let before = FIRST_PAGE + index * PAGE + 0x0c;
            bytes[before..before + 4].copy_from_slice(&(index as u32 - 1).to_le_bytes());
        }
        revision(&bytes);
    }
}

#[test]
fn chm_a_page_beside_the_chain_is_damage_and_its_files_are_listed() {
    let (mut bytes, pages) = many_pages();
    // The first page says that it is the last one.
    bytes[FIRST_PAGE + 0x10..][..4].copy_from_slice(&u32::MAX.to_le_bytes());
    let (_folder, snapshot) = opened(&bytes);
    assert_eq!(snapshot.entries.len(), 600);
    let expected = format!(
        "{} pages of its directory are not linked with the others",
        pages - 1
    );
    assert!(
        snapshot.warnings[0].contains(&expected),
        "{:?}",
        snapshot.warnings
    );
    assert!(snapshot.session.damage().unwrap().contains(&expected));
}

/// chmcmd of Free Pascal 3.2.2 wrote this file. 7-Zip lists all of its files.
#[test]
fn chm_every_file_of_a_help_by_free_pascal_is_listed() {
    let bytes = crate::archive::provider_tests::everyday::corpus("chmcmd-pages.chm");
    let (_folder, snapshot) = opened(&bytes);
    let names = names(&snapshot);
    assert_eq!(
        names
            .iter()
            .filter(|name| name.starts_with("page-"))
            .count(),
        60
    );
    assert!(snapshot.session.damage().is_none());
    for index in 0..60 {
        let name = names
            .iter()
            .position(|name| name.starts_with(&format!("page-{index:02}")))
            .unwrap();
        let text = String::from_utf8(read(&snapshot, name as u64).unwrap()).unwrap();
        assert!(text.contains(&format!("text {index}")), "{text}");
    }
}
