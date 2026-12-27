//! Damaged and hostile files: every length, offset and count of a file is
//! checked, a failure names what is wrong, and nothing panics or takes
//! memory for data that is not there.

use std::collections::BTreeSet;

use super::super::super::{
    ArchiveError, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryVerdict,
    ExtractionLimits, ExtractionSelection, IntegrityMode, StreamLimits, TestOutcome, TestReport,
    extract_archive, preview_entry, test_archive,
};
use super::build::{
    Newc, Value, ar, ar_header, cpio, gzip, rpm, rpm_files, rpm_header, xar, xar_file, zlib,
};
use super::fixtures::{Folder, fixture, fixtures, open_bytes};
use crate::archive::members::test_support::extract_refusal;
use crate::archive::tar::input::THREADS;

fn test(snapshot: &ArchiveSnapshot) -> Result<TestReport, ArchiveError> {
    test_archive(
        snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

/// The reason the file is refused.
fn refused(folder: &Folder, bytes: &[u8]) -> String {
    match open_bytes(folder, "case.bin", bytes) {
        Err(ArchiveError::InvalidArchive(reason) | ArchiveError::Unsupported(reason)) => reason,
        other => panic!("not refused: {other:?}"),
    }
}

/// The damage the document reports, with the entries that are still listed.
fn damage(folder: &Folder, bytes: &[u8]) -> (String, Vec<String>) {
    let snapshot = open_bytes(folder, "case.bin", bytes).unwrap();
    let names = snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.clone())
        .collect();
    let report = test(&snapshot).unwrap();
    assert_eq!(report.outcome, TestOutcome::Damaged);
    (
        report.archive_damage.expect("the archive is damaged"),
        names,
    )
}

/// Read all of it; only a panic, a hang or memory is a failure here.
fn exercise(folder: &Folder, name: &str, bytes: &[u8]) {
    let Ok(snapshot) = open_bytes(folder, name, bytes) else {
        return;
    };
    let _ = test(&snapshot);
    for entry in snapshot.entries.iter().take(4) {
        let _ = preview_entry(
            &snapshot,
            entry.id,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        );
        let _ = snapshot.session.metadata_properties(Some(entry.id));
    }
}

/// A small generator, so that a failure repeats.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit.max(1) as u64) as usize
    }
}

#[test]
fn files_cut_anywhere_fail_or_list_what_is_there() {
    let folder = Folder::new();
    for fixture in fixtures() {
        let length = fixture.bytes.len();
        let step = (length / 48).max(1);
        for cut in (0..length).step_by(step).chain(length - 8..length) {
            exercise(&folder, fixture.name, &fixture.bytes[..cut]);
        }
    }
}

#[test]
fn changed_bytes_never_panic() {
    let folder = Folder::new();
    let mut random = Random(0x5eed_0085);
    for fixture in fixtures() {
        for _ in 0..40 {
            let mut bytes = fixture.bytes.clone();
            // Half of the changes are in the first headers.
            let range = if random.below(2) == 0 {
                bytes.len().min(512)
            } else {
                bytes.len()
            };
            for _ in 0..=random.below(4) {
                let at = random.below(range);
                bytes[at] = match random.below(4) {
                    0 => 0xff,
                    1 => 0,
                    2 => bytes[at] ^ (1 << random.below(8)),
                    _ => random.next() as u8,
                };
            }
            exercise(&folder, fixture.name, &bytes);
        }
    }
}

/// Changes inside a compressed table of contents rarely decode, so change
/// the table before it is compressed, with a checksum that matches.
#[test]
fn changed_tables_of_contents_never_panic() {
    let folder = Folder::new();
    let files = format!(
        "{}{}<file id=\"7\"><name>l</name><type link=\"0\">hardlink</type></file>",
        xar_file("a", 0, 4, 4, "application/octet-stream"),
        xar_file("b", 4, 4, 4, "application/x-gzip")
    );
    let mut random = Random(0x5eed_4a12);
    for _ in 0..400 {
        let mut table = files.clone().into_bytes();
        for _ in 0..=random.below(3) {
            let at = random.below(table.len());
            table[at] = b"<>/\"0123456789abcxyz&; "[random.below(23)];
        }
        let Ok(table) = String::from_utf8(table) else {
            continue;
        };
        exercise(&folder, "case.xar", &xar(&table, b"textdata"));
    }
}

#[test]
fn ar_lengths_and_offsets_are_checked() {
    let folder = Folder::new();
    let after = |header: Vec<u8>| [b"!<arch>\n".to_vec(), header].concat();
    for (bytes, reason) in [
        (after(ar_header("a", "99999")), "more than the file has"),
        (after(ar_header("a", "")), "records no size"),
        (after(ar_header("a", "-4")), "malformed number"),
        (
            after([ar_header("#1/9999999", "4"), b"abcd".to_vec()].concat()),
            "impossible name length",
        ),
        (after(ar_header("/12", "0")), "outside the name table"),
        (after(b"short".to_vec()), "is cut off"),
        (after(vec![b' '; 60]), "does not end as one"),
    ] {
        let found = refused(&folder, &bytes);
        assert!(found.contains(reason), "{found}");
    }
    // A name offset past the table, after a member that is fine.
    let mut bytes = ar(&[("ok/", b"fine"), ("//", b"x/\n\n")]);
    bytes.extend(ar_header("/400", "0"));
    let (reason, names) = damage(&folder, &bytes);
    assert!(reason.contains("outside the name table"), "{reason}");
    assert_eq!(names, ["ok"]);
}

#[test]
fn cpio_lengths_are_checked() {
    let folder = Folder::new();
    let file = Newc {
        name: "a.txt",
        data: b"alpha\n",
        ..Newc::default()
    };
    // A size the file does not have: the members before it are listed.
    let mut bytes = file.bytes();
    bytes.extend(
        Newc {
            name: "b.txt",
            size: Some(u32::MAX),
            ..Newc::default()
        }
        .bytes(),
    );
    for stored in [bytes.clone(), gzip(&bytes)] {
        let (reason, names) = damage(&folder, &stored);
        assert!(reason.contains("ends inside the data"), "{reason}");
        assert_eq!(names, ["a.txt"]);
    }
    // A name length that is none, in the second header.
    let mut bytes = file.bytes();
    let at = bytes.len();
    bytes.extend(file.bytes());
    bytes[at + 94..at + 102].copy_from_slice(b"FFFFFFFF");
    let (reason, _) = damage(&folder, &bytes);
    assert!(reason.contains("impossible name length"), "{reason}");
    // A header RPM alone can read.
    let mut bytes = file.bytes();
    bytes.extend(b"07070X00000000\0\0");
    let (reason, _) = damage(&folder, &bytes);
    assert!(reason.contains("only an RPM can resolve"), "{reason}");
}

#[test]
fn a_wrong_sum_fails_the_one_file() {
    let folder = Folder::new();
    let bytes = cpio(&[
        Newc {
            magic: "070702",
            name: "good",
            data: b"abc",
            sum: 294,
            ..Newc::default()
        },
        Newc {
            magic: "070702",
            name: "bad",
            data: b"abc",
            sum: 295,
            ..Newc::default()
        },
        Newc {
            magic: "070702",
            name: "after",
            data: b"a",
            sum: 97,
            ..Newc::default()
        },
    ]);
    let snapshot = open_bytes(&folder, "a.cpio", &bytes).unwrap();
    let report = test(&snapshot).unwrap();
    assert_eq!((report.verified, report.damaged), (2, 1));
    assert!(
        matches!(&report.entries[1].verdict, EntryVerdict::Damaged { reason } if reason.contains("CPIO sum")),
        "{:?}",
        report.entries[1]
    );
    // Extraction leaves the damaged file out.
    let output = folder.0.join("out");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &output,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert!(report.error.is_none() && report.incomplete.is_none());
    assert_eq!((report.unread(), report.files_written), (1, 2));
    assert_eq!(report.skipped[0].path, "bad");
    assert!(output.join("good").exists() && output.join("after").exists());
    assert!(!output.join("bad").exists());
}

#[test]
fn names_that_leave_the_destination_are_listed_and_never_written() {
    let folder = Folder::new();
    for name in ["../escape", "/absolute", "a/../../escape"] {
        let member = Newc {
            name,
            data: b"x",
            ..Newc::default()
        };
        for bytes in [
            cpio(std::slice::from_ref(&member)),
            ar(&[(&format!("{name}/"), b"x")]),
            xar(&xar_file(name, 0, 1, 1, "application/octet-stream"), b"x"),
            rpm(
                &rpm_files(&[(name, 0o100_644, 1)], Vec::new()),
                &cpio(std::slice::from_ref(&member)),
            ),
        ] {
            let snapshot = open_bytes(&folder, "case.bin", &bytes).unwrap();
            // RPM stores its paths from the root, so there a slash more is
            // part of a path that stays inside.
            if name.starts_with('/') && snapshot.capabilities().format.id == "rpm" {
                continue;
            }
            let error = extract_refusal(&snapshot);
            assert!(
                matches!(error, ArchiveError::UnsafeEntryPath { .. }),
                "{name}: {error:?}"
            );
        }
    }
}

#[test]
fn a_good_rpm_sha256_cannot_hide_a_bad_sha3_header() {
    let folder = Folder::new();
    let mut rpm = fixture("v6-zstd.rpm");
    // This is the SHA3_256HEADER value reported by RPM itself.
    let recorded = b"5b80a43f6d5731d472ccebca8b8207514f1fb794b67a6910f693b4282e9daff1";
    let at = rpm
        .windows(recorded.len())
        .position(|v| v == recorded)
        .unwrap();
    rpm[at] = b'6';
    assert!(refused(&folder, &rpm).contains("SHA3-256"));
    rpm[at] = b'_';
    assert!(refused(&folder, &rpm).contains("malformed"));
}

#[test]
fn rpm_combined_digest_is_checked_alongside_the_payload_sha256() {
    let folder = Folder::new();
    for codec in ["stored", "gzip", "bzip2", "lzma", "xz", "zstd"] {
        let mut bytes = fixture(&format!("v4-{codec}.rpm"));
        // The six RPM 4 fixtures all store 16 bytes at offset 336 for
        // signature tag 1004. The SHA-256 values remain intact.
        bytes[336] ^= 1;
        let (reason, _) = damage(&folder, &bytes);
        assert!(reason.contains("MD5"), "{codec}: {reason}");
    }
}

#[test]
fn rpm_unsupported_payload_digest_is_never_reported_as_absent() {
    let folder = Folder::new();
    let raw = cpio(&[Newc {
        name: "./a",
        data: b"a",
        ..Newc::default()
    }]);
    for tag in [5092, 5097] {
        let header = rpm_files(
            &[("a", 0o100_644, 1)],
            vec![(tag, Value::Text("1234")), (5093, Value::Long(&[777]))],
        );
        let doc = open_bytes(&folder, "unknown.rpm", &rpm(&header, &raw)).unwrap();
        assert!(
            doc.warnings
                .iter()
                .any(|w| w.contains("777") && w.contains("payload"))
        );
        let checks = doc.session.checks().join(" ");
        assert!(
            checks.contains("777") && !checks.contains("no digest of its payload"),
            "{checks}"
        );
    }
}

fn rpm_with_a_large_digest_tail() -> Vec<u8> {
    use sha3::Digest as _;
    let raw = cpio(&[Newc {
        name: "./a",
        data: b"a",
        ..Newc::default()
    }]);
    let mut payload = gzip(&raw);
    payload.resize(512 * 1024, 0xab);
    let digest = format!("{:x}", sha3::Sha3_256::digest(&payload));
    rpm(
        &rpm_files(&[("a", 0o100_644, 1)], vec![(5123, Value::Text(&digest))]),
        &payload,
    )
}

#[test]
fn rpm_digest_tail_is_charged_to_the_opening_meter() {
    let folder = Folder::new();
    let bytes = rpm_with_a_large_digest_tail();
    let doc = open_bytes(&folder, "trailing.rpm", &bytes).unwrap();
    assert!(doc.session.unlisted_part().is_some());
    let charged = doc.session.bytes_read_opening().unwrap();
    assert!(
        charged >= bytes.len() as u64,
        "charged {charged} for {} bytes",
        bytes.len()
    );
}

#[test]
fn rpm_digest_tail_cannot_run_past_the_input_budget() {
    let folder = Folder::new();
    let path = folder.write("trailing.rpm", &rpm_with_a_large_digest_tail());
    let limits = ArchiveLimits {
        max_read_bytes: 192 * 1024,
        ..Default::default()
    };
    let result = super::super::super::open_archive(
        &path,
        &Default::default(),
        &limits,
        &CancellationToken::new(),
    );
    assert!(
        matches!(result, Err(ArchiveError::LimitExceeded(_))),
        "unexpected error: {:?}",
        result.err()
    );
}

#[test]
fn rpm_payload_checks_are_cumulative_including_bytes_skipped_by_the_list() {
    use sha2::Digest as _;
    let folder = Folder::new();
    let raw = cpio(&[Newc {
        name: "./a",
        data: &[b'x'; 131_073],
        ..Newc::default()
    }]);
    let compressed = gzip(&raw);
    for payload in [&raw, &compressed] {
        let good = format!("{:x}", sha2::Sha256::digest(payload));
        for (tag, len, label) in [
            (5123, 64, "SHA3-256"),
            (5124, 64, "SHA3-256"),
            (5121, 128, "SHA-512"),
            (5122, 128, "SHA-512"),
            (5097, 64, "SHA-256"),
        ] {
            let make = |wrong: &str| {
                let header = rpm_files(
                    &[("a", 0o100_644, 131_073)],
                    vec![(5092, Value::Text(&good)), (tag, Value::Text(wrong))],
                );
                rpm(&header, payload)
            };
            let (reason, _) = damage(&folder, &make(&"0".repeat(len)));
            assert!(reason.contains(label), "{tag}: {reason}");
            assert!(refused(&folder, &make("xx")).contains("malformed"));
        }
    }
}

#[test]
fn aix_member_offsets_cannot_loop_overlap_or_escape_the_file() {
    let folder = Folder::new();
    let original =
        include_bytes!("../../../../../../tests/fixtures/package-variants/aix-files.bin");
    for (offset, value) in [
        (128 + 20, 128),
        (252 + 20, 128),
        (252 + 40, 0),
        (128, 8),
        (128, u64::MAX),
        (68, 127),
        (88, 128),
        (8, 252),
        (538, 9999),
        (538 + 20, 128),
        (108, 128),
        (538 + 114 + 20, 252),
    ] {
        let mut bytes = original.to_vec();
        bytes[offset..offset + 20].copy_from_slice(format!("{value:<20}").as_bytes());
        assert!(
            matches!(
                open_bytes(&folder, "bad.a", &bytes),
                Err(ArchiveError::InvalidArchive(_))
            ),
            "offset {offset}, value {value}"
        );
    }
    let mut broken = original.to_vec();
    broken[244] = b'!';
    assert!(matches!(
        open_bytes(&folder, "broken.a", &broken),
        Err(ArchiveError::InvalidArchive(_))
    ));
    for end in [8, 127, 128, 240, 246, 251, 400, 538, 650, 651, 772] {
        assert!(
            matches!(
                open_bytes(&folder, "cut.a", &original[..end]),
                Err(ArchiveError::InvalidArchive(_))
            ),
            "cut after {end}"
        );
    }
}

#[test]
fn aix_member_index_cannot_request_storage_for_unlisted_names() {
    let folder = Folder::new();
    let mut bytes =
        include_bytes!("../../../../../../tests/fixtures/package-variants/aix-files.bin").to_vec();
    let size = 1024 * 1024;
    bytes[538..558].copy_from_slice(format!("{size:<20}").as_bytes());
    bytes.resize(538 + 114 + size, 0);
    let path = folder.write("bad-index.a", &bytes);
    let limits = ArchiveLimits {
        max_metadata_bytes: 65536,
        ..ArchiveLimits::default()
    };
    let result = super::super::super::open_archive(
        &path,
        &Default::default(),
        &limits,
        &CancellationToken::new(),
    );
    assert!(
        matches!(result, Err(ArchiveError::InvalidArchive(_))),
        "{result:?}"
    );
}

#[test]
fn rpm_headers_are_checked() {
    let folder = Folder::new();
    let files = [("a", 0o100_644, 1)];
    let payload = cpio(&[Newc {
        name: "./a",
        data: b"x",
        ..Newc::default()
    }]);
    assert!(
        open_bytes(
            &folder,
            "a.rpm",
            &rpm(&rpm_files(&files, Vec::new()), &payload)
        )
        .is_ok()
    );
    for (extra, reason) in [
        // More files in one list than in another.
        (
            vec![(1034, Value::Long(&[0, 0][..]))],
            "describes 2 files of 1",
        ),
        (vec![(1036, Value::Raw(8, 0, u32::MAX))], "more data"),
        (vec![(1036, Value::Raw(8, u32::MAX, 1))], "points outside"),
        (vec![(1037, Value::Raw(4, 0, 0x4000_0000))], "more data"),
        (vec![(1037, Value::Raw(6, 0, 1))], "type 6"),
    ] {
        let found = refused(&folder, &rpm(&rpm_files(&files, extra), &payload));
        assert!(found.contains(reason), "{found}");
    }
    // The index or the data is larger than the file, or than RPM allows.
    for (tags, store, reason) in [
        (1000_u32, 0_u32, "ends inside its package header"),
        (0x10000, 0, "more than RPM allows"),
        (0, 0x1000_0001, "more than RPM allows"),
        (0, 0x0fff_ffff, "ends inside its package header"),
    ] {
        let mut header = rpm_header(&[]);
        header[8..12].copy_from_slice(&tags.to_be_bytes());
        header[12..16].copy_from_slice(&store.to_be_bytes());
        let found = refused(&folder, &rpm(&header, b""));
        assert!(found.contains(reason), "{found}");
    }
    // A folder index outside the list of folders.
    let header = rpm_header(&[
        (1028, Value::Long(&[1])),
        (1030, Value::Short(&[0o100_644])),
        (1116, Value::Long(&[7])),
        (1117, Value::Texts(&["a"])),
        (1118, Value::Texts(&["/"])),
    ]);
    let found = refused(&folder, &rpm(&header, &payload));
    assert!(found.contains("names a folder it lacks"), "{found}");
    // One bit of the header.
    let mut bytes = fixture("v4-xz.rpm");
    let at = bytes
        .windows(14)
        .rposition(|window| window == b"/usr/bin/\0/usr")
        .unwrap();
    bytes[at + 1] ^= 1;
    let found = refused(&folder, &bytes);
    assert!(found.contains("does not match its SHA-256"), "{found}");
}

#[test]
fn rpm_payloads_and_headers_that_disagree_are_damage_or_named() {
    let folder = Folder::new();
    let member = |name, data| Newc {
        name,
        data,
        ..Newc::default()
    };
    // A file the payload lacks, and one the header does not list.
    let bytes = rpm(
        &rpm_files(&[("a", 0o100_644, 1), ("gone", 0o100_644, 5)], Vec::new()),
        &cpio(&[member("./a", b"x"), member("./extra", b"y")]),
    );
    let (reason, names) = damage(&folder, &bytes);
    assert!(reason.contains("lacks 1 entries"), "{reason}");
    assert_eq!(names[..3], ["a", "gone", "extra"]);
    let snapshot = open_bytes(&folder, "case.rpm", &bytes).unwrap();
    let verdict = &test(&snapshot).unwrap().entries[1].verdict;
    assert!(
        matches!(verdict, EntryVerdict::Damaged { reason } if reason.contains("does not have this file")),
        "{verdict:?}"
    );
    // A wrong digest of a file.
    let wrong = "0".repeat(32);
    let bytes = rpm(
        &rpm_files(
            &[("a", 0o100_644, 1)],
            vec![(1035, Value::Texts(&[wrong.as_str()]))],
        ),
        &cpio(&[member("./a", b"x")]),
    );
    let snapshot = open_bytes(&folder, "case.rpm", &bytes).unwrap();
    let verdict = &test(&snapshot).unwrap().entries[0].verdict;
    assert!(
        matches!(verdict, EntryVerdict::Damaged { reason } if reason.contains("MD5")),
        "{verdict:?}"
    );
}

#[test]
fn an_unknown_rpm_payload_still_lists_the_files_of_the_header() {
    let folder = Folder::new();
    for (tag, text, named) in [
        (1125, "br", "“br”"),
        (1124, "drpm", "a delta to an earlier version"),
    ] {
        let bytes = rpm(
            &rpm_files(&[("a", 0o100_644, 1)], vec![(tag, Value::Text(text))]),
            b"\x01\x02\x03\x04 something else",
        );
        let snapshot = open_bytes(&folder, "case.rpm", &bytes).unwrap();
        assert_eq!(snapshot.entries[0].name.display, "a");
        assert!(
            snapshot.warnings.iter().any(|text| text.contains(named)),
            "{:?}",
            snapshot.warnings
        );
        let verdict = &test(&snapshot).unwrap().entries[0].verdict;
        assert!(
            matches!(verdict, EntryVerdict::Unsupported { reason } if reason.contains(named)),
            "{verdict:?}"
        );
    }
}

#[test]
fn a_changed_payload_is_reported_by_its_digest_or_its_stream() {
    let folder = Folder::new();
    for name in [
        "v4-gzip.rpm",
        "v4-stored.rpm",
        "v3-rootfiles.rpm",
        "v6-zstd.rpm",
        "component.pkg",
        "component-pbzx.pkg",
        "gzip.deb",
        "xz.deb",
    ] {
        let mut bytes = fixture(name);
        let at = match name {
            // The payload is the first of the parts in the heap there.
            "component.pkg" | "component-pbzx.pkg" => 0x1c + 900 + 300,
            _ => bytes.len() - 60,
        };
        bytes[at] ^= 0x10;
        let snapshot =
            open_bytes(&folder, name, &bytes).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(
            snapshot.capabilities().format.id,
            name.rsplit('.').next().unwrap()
        );
        let report = test(&snapshot).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(report.outcome, TestOutcome::Damaged, "{name}");
    }
}

#[test]
fn xar_tables_are_checked() {
    let folder = Folder::new();
    let file =
        |offset, length, size| xar_file("a", offset, length, size, "application/octet-stream");
    // Data outside of the file.
    for offset in [1000, u64::MAX - 20] {
        let (reason, names) = damage(&folder, &xar(&file(offset, 4, 4), b"text"));
        assert!(reason.contains("is outside of it"), "{reason}");
        assert_eq!(names, ["a"]);
    }
    // Sizes that differ from the data.
    for (bytes, reason) in [
        (
            xar(&file(0, 4, 9), b"text"),
            "stored in 4 bytes and declares 9",
        ),
        (
            xar(
                &xar_file("a", 0, zlib(b"text").len() as u64, 2, "application/x-gzip"),
                &zlib(b"text"),
            ),
            "holds more than the 2 bytes",
        ),
        (
            xar(
                &xar_file("a", 0, zlib(b"text").len() as u64, 9, "application/x-gzip"),
                &zlib(b"text"),
            ),
            "5 bytes before the size",
        ),
        (
            xar(&xar_file("a", 0, 4, 4, "application/x-new"), b"text"),
            "“application/x-new”",
        ),
    ] {
        let snapshot = open_bytes(&folder, "case.xar", &bytes).unwrap();
        let report = test(&snapshot).unwrap();
        let found = report.entries[0].verdict.reason().unwrap();
        assert!(found.contains(reason), "{found}");
    }
    // A hard link to nothing, and to itself.
    for id in ["5", "1"] {
        let table =
            format!("<file id=\"1\"><name>a</name><type link=\"{id}\">hardlink</type></file>");
        let snapshot = open_bytes(&folder, "case.xar", &xar(&table, b"")).unwrap();
        let verdict = &test(&snapshot).unwrap().entries[0].verdict;
        assert!(
            matches!(verdict, EntryVerdict::Damaged { .. }),
            "{verdict:?}"
        );
    }
    let deep = "<file id=\"1\"><name>a</name><type>directory</type>".repeat(2000)
        + &"</file>".repeat(2000);
    assert!(refused(&folder, &xar(&deep, b"")).contains("nest deeper"));
    // The size of the table, and its checksum.
    let mut bytes = xar(&file(0, 4, 4), b"text");
    bytes[23] ^= 1;
    assert!(refused(&folder, &bytes).contains("does not have the size"));
    let mut bytes = xar(&file(0, 4, 4), b"text");
    let at = bytes.len() - 10;
    bytes[at] ^= 1;
    assert!(refused(&folder, &bytes).contains("does not match its SHA-1"));
    let mut bytes = xar(&file(0, 4, 4), b"text");
    bytes[27] = 2;
    assert!(refused(&folder, &bytes).contains("different checksums"));
    let mut bytes = xar(&file(0, 4, 4), b"text");
    bytes[8] = 0xff;
    assert!(refused(&folder, &bytes).contains("ends inside its table"));
}

/// A thread for each member took ten times as long as the data.
#[test]
fn short_xar_members_are_decoded_without_a_thread_for_each() {
    let folder = Folder::new();
    let long = vec![7; 300 * 1024];
    let texts: [&[u8]; 4] = [b"one", b"", b"three", &long];
    let (mut table, mut heap) = (String::new(), Vec::new());
    for (name, text) in ["one", "two", "three", "long"].into_iter().zip(texts) {
        let (at, data, size) = (heap.len() as u64, zlib(text), text.len() as u64);
        table += &xar_file(name, at, data.len() as u64, size, "application/x-gzip");
        heap.extend(data);
    }
    let snapshot = open_bytes(&folder, "short.xar", &xar(&table, &heap)).unwrap();
    let before = THREADS.get();
    let report = test(&snapshot).unwrap();
    assert_eq!(report.outcome, TestOutcome::Verified, "{report:?}");
    assert_eq!(report.bytes_verified, 8 + long.len() as u64);
    assert!(report.bytes_read >= heap.len() as u64);
    // Only for the long one, which is written while more of it is decoded.
    assert_eq!(THREADS.get() - before, 1);
}

#[test]
fn a_package_keeps_a_payload_it_cannot_read_as_it_is() {
    let folder = Folder::new();
    let info = b"<pkg-info identifier=\"a.b\" version=\"1\" install-location=\"/\"/>";
    for (payload, reason) in [
        (&b"AA01 an Apple Archive"[..], "Apple Archive"),
        (b"plain words", "a form ArcForge does not know"),
    ] {
        let style = "application/octet-stream";
        let (first, second) = (info.len() as u64, payload.len() as u64);
        let table = xar_file("PackageInfo", 0, first, first, style)
            + &xar_file("Payload", first, second, second, style);
        let snapshot = open_bytes(
            &folder,
            "case.pkg",
            &xar(&table, &[&info[..], payload].concat()),
        )
        .unwrap();
        assert_eq!(snapshot.capabilities().format.id, "pkg");
        let names: Vec<&str> = snapshot
            .entries
            .iter()
            .map(|entry| entry.name.display.as_str())
            .collect();
        assert_eq!(names, ["Package Data/PackageInfo", "Package Data/Payload"]);
        assert!(
            snapshot.warnings.iter().any(|text| text.contains(reason)),
            "{:?}",
            snapshot.warnings
        );
        assert!(
            snapshot
                .session
                .unlisted_part()
                .is_some_and(|part| part.contains("Payload"))
        );
    }
}

#[test]
fn work_in_the_background_keeps_to_its_limits() {
    let folder = Folder::new();
    let path = folder.write("a.cpio", &fixture("newc.cpio"));
    for limits in [
        ArchiveLimits {
            max_entries: 3,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 20,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_read_bytes: 600,
            ..ArchiveLimits::default()
        },
    ] {
        let result = super::super::super::open_archive(
            &path,
            &Default::default(),
            &limits,
            &CancellationToken::new(),
        );
        assert!(
            matches!(result, Err(ArchiveError::LimitExceeded(_))),
            "{result:?}"
        );
    }
    let canceled = CancellationToken::new();
    canceled.cancel();
    assert!(matches!(
        super::super::super::open_archive(
            &path,
            &Default::default(),
            &ArchiveLimits::default(),
            &canceled,
        ),
        Err(ArchiveError::Cancelled)
    ));
}

/// Damage in a compressed payload fails the files from there on; the test
/// reports them, and the files before it, instead of failing as a whole.
#[test]
fn damaged_compressed_payloads_fail_their_files_in_the_report() {
    let folder = Folder::new();
    for name in ["newc.cpio.gz", "gzip.deb", "v4-gzip.rpm", "gzip-sha256.xar"] {
        let mut bytes = fixture(name);
        for at in [bytes.len() - 6, bytes.len() - 60, bytes.len() - 200] {
            bytes[at] ^= 0x55;
        }
        let snapshot = open_bytes(&folder, name, &bytes).unwrap();
        let report = test(&snapshot).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(report.outcome, TestOutcome::Damaged, "{name}: {report:?}");
    }
}
