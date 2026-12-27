//! Listing, previewing, extracting and testing TAR archives.

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;

use super::super::super::extraction::one_file;
use super::super::super::{
    ArchiveError, ArchiveLimits, CancellationToken, EntryKind, EntryLink, ExtractionLimits,
    ExtractionSelection, ExtractionStatus, FilenamePolicy, IntegrityMode, NameProvenance,
    SkipReason, StreamLimits, TestOutcome, TestReport, extract_archive, open_archive,
    preview_entry, test_archive, test_opened_archive,
};
use super::super::pax::PaxRecord;
use super::fixtures::{Folder, Header, Magic, Raw, open};

fn names(snapshot: &super::super::super::ArchiveSnapshot) -> Vec<&str> {
    snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect()
}

fn entry_details(
    snapshot: &super::super::super::ArchiveSnapshot,
    id: u64,
) -> Vec<super::super::super::FormatDetail> {
    super::super::super::entry_properties(snapshot, &snapshot.entries[id as usize]).format_details
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

fn bzip2(bytes: &[u8]) -> Vec<u8> {
    let mut encoder = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

fn sample() -> Vec<u8> {
    let mut raw = Raw::default();
    raw.directory(Magic::Ustar, "./")
        .directory(Magic::Ustar, "./docs/")
        .file(Magic::Ustar, "./docs/readme.txt", b"hello tar\n")
        .link(b'2', "./docs/latest", "readme.txt")
        .link(b'1', "./docs/again.txt", "./docs/readme.txt")
        .file(Magic::Ustar, "./big.bin", &vec![7_u8; 70_000]);
    raw.end()
}

fn extract_all(
    snapshot: &super::super::super::ArchiveSnapshot,
    output: &std::path::Path,
) -> Result<super::super::super::ExtractionReport, ArchiveError> {
    extract_archive(
        snapshot,
        &ExtractionSelection::All,
        output,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

fn test(snapshot: &super::super::super::ArchiveSnapshot) -> super::super::super::TestReport {
    test_archive(
        snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
}

#[test]
fn a_ustar_archive_lists_files_folders_and_links() {
    let folder = Folder::new();
    let path = folder.write("sample.tar", &sample());
    let snapshot = open(&path).unwrap();
    assert_eq!(snapshot.capabilities().provider, super::super::TAR_PROVIDER);
    assert_eq!(snapshot.capabilities().format.id, "tar-ustar");
    // `./` is the archive's own folder and names no entry.
    assert_eq!(
        names(&snapshot),
        [
            "docs/",
            "docs/readme.txt",
            "docs/latest",
            "docs/again.txt",
            "big.bin"
        ]
    );
    let entries = &snapshot.entries;
    assert_eq!(entries[0].kind, EntryKind::Directory);
    assert_eq!(entries[1].size, 10);
    assert_eq!(entries[1].posix_permissions, Some(0o644));
    assert_eq!(entries[1].modified_time.utc_seconds, Some(1_700_000_000));
    assert_eq!(entries[1].name.provenance, NameProvenance::Ascii);
    assert_eq!(entries[2].kind, EntryKind::Symlink);
    assert_eq!(
        entries[2].link,
        Some(EntryLink::Symbolic {
            target: Some("readme.txt".into()),
            directory: None,
            junction: false
        })
    );
    assert_eq!(entries[3].link, Some(EntryLink::HardLink { source: 1 }));
    assert_eq!(entries[4].size, 70_000);
    assert!(
        snapshot.warnings.is_empty(),
        "the valid ustar fixture must open without warnings"
    );

    let preview = preview_entry(
        &snapshot,
        1,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(preview.bytes, b"hello tar\n");

    let output = folder.path("out");
    let report = extract_all(&snapshot, &output).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(
        fs::read(output.join("docs/readme.txt")).unwrap(),
        b"hello tar\n"
    );
    assert_eq!(
        fs::read(output.join("docs/again.txt")).unwrap(),
        b"hello tar\n"
    );
    assert_eq!(
        fs::read(output.join("big.bin")).unwrap(),
        vec![7_u8; 70_000]
    );
    #[cfg(unix)]
    assert_eq!(
        fs::read_link(output.join("docs/latest")).unwrap(),
        std::path::Path::new("readme.txt")
    );

    // Raw TAR records no data check: the test reads every member and says
    // that nothing vouches for the data.
    assert_eq!(test(&snapshot).outcome, TestOutcome::Unverified);
}

#[test]
fn pax_records_give_long_names_exact_times_and_owners() {
    let long = format!("{}/{}", "d".repeat(120), "файл.txt");
    let mut raw = Raw::default();
    raw.pax(b'g', &[PaxRecord::new("comment", "made for a test")])
        .pax(
            b'x',
            &[
                PaxRecord::new("path", long.as_bytes()),
                PaxRecord::new("mtime", "1700000000.25"),
                PaxRecord::new("uid", "4294967296"),
                PaxRecord::new("uname", "someone"),
                PaxRecord::new("SCHILY.xattr.user.tag", "blue"),
                PaxRecord::new("SCHILY.acl.access", "user::rw-"),
                PaxRecord::new("VENDOR.unknown", "kept"),
            ],
        )
        .file(Magic::Ustar, "short", b"pax data");
    let folder = Folder::new();
    let snapshot = open(&folder.write("pax.tar", &raw.end())).unwrap();
    assert_eq!(snapshot.capabilities().format.id, "tar-pax");
    assert_eq!(names(&snapshot), [long.as_str()]);
    let entry = &snapshot.entries[0];
    assert_eq!(entry.name.provenance, NameProvenance::DeclaredUtf8);
    assert_eq!(entry.modified_time.utc_seconds, Some(1_700_000_000));
    let details = entry_details(&snapshot, 0);
    let detail = |label: &str| {
        details
            .iter()
            .find(|detail| detail.label == label)
            .map(|detail| detail.value.clone())
    };
    assert_eq!(detail("Owner").as_deref(), Some("someone (4294967296)"));
    assert_eq!(
        detail("Extended attributes").as_deref(),
        Some("user.tag (4 bytes)")
    );
    assert_eq!(detail("ACLs").as_deref(), Some("SCHILY.acl.access"));
    // Global records are kept once, for the archive, not copied into each
    // member.
    assert_eq!(
        detail("Other PAX records").as_deref(),
        Some("VENDOR.unknown")
    );
    assert_eq!(
        detail("PAX global records").as_deref(),
        Some("From the global header at byte 0")
    );
    assert!(detail("Modified (exact)").unwrap().ends_with(".25 UTC"));
    let archive = super::super::super::archive_properties(
        &snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap()
    .format_details;
    assert!(
        archive
            .iter()
            .any(|detail| detail.label == "PAX global records" && detail.value == "comment"),
        "{archive:?}"
    );
}

#[test]
fn gnu_long_names_and_base256_sizes_read() {
    let long = "g".repeat(150);
    let mut raw = Raw::default();
    raw.gnu_long(b'L', long.as_bytes())
        .file(Magic::Gnu, &long[..99], b"gnu")
        .gnu_long(b'K', b"target-with-a-long-name")
        .header(&Header::new(Magic::Gnu, b"link", b'2', 0));
    // A base-256 size, as GNU tar writes past 8 GiB.
    let mut header = Header::new(Magic::Gnu, b"b256", b'0', 0);
    header.block[124..136].fill(0);
    assert!(super::super::header::put_base256(
        &mut header.block[124..136],
        3
    ));
    let header = header.set(0, b"b256");
    raw.header(&header).data(b"abc");
    let folder = Folder::new();
    let snapshot = open(&folder.write("gnu.tar", &raw.end())).unwrap();
    assert_eq!(snapshot.capabilities().format.id, "tar-gnu");
    assert_eq!(names(&snapshot), [long.as_str(), "link", "b256"]);
    assert!(matches!(
        &snapshot.entries[1].link,
        Some(EntryLink::Symbolic { target: Some(target), .. }) if target == "target-with-a-long-name"
    ));
    assert_eq!(snapshot.entries[2].size, 3);
}

fn old_gnu_sparse() -> Vec<u8> {
    // 8 KiB with data at 1024..1536 and 4096..4608.
    let mut header = Header::new(Magic::Gnu, b"sparse.bin", b'S', 1024);
    let entry = |at: usize, offset: u64, length: u64, header: Header| {
        header.octal(at, 12, offset).octal(at + 12, 12, length)
    };
    header = entry(386, 1024, 512, header);
    header = entry(410, 4096, 512, header);
    header = header.octal(483, 12, 8192);
    let mut raw = Raw::default();
    let mut data = vec![b'a'; 512];
    data.extend(vec![b'b'; 512]);
    raw.header(&header).data(&data);
    raw.end()
}

fn expected_sparse() -> Vec<u8> {
    let mut expected = vec![0_u8; 8192];
    expected[1024..1536].fill(b'a');
    expected[4096..4608].fill(b'b');
    expected
}

#[test]
fn sparse_files_expand_their_holes() {
    let folder = Folder::new();
    let snapshot = open(&folder.write("old.tar", &old_gnu_sparse())).unwrap();
    assert_eq!(snapshot.capabilities().format.id, "tar-gnu");
    assert_eq!(snapshot.entries[0].size, 8192, "the logical size");
    let output = folder.path("old");
    let extract_with_limits = |max_entry_bytes, max_total_bytes| {
        extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &output,
            &ExtractionLimits {
                stream: StreamLimits {
                    max_entry_bytes,
                    max_total_bytes,
                    ..StreamLimits::default()
                },
                ..ExtractionLimits::default()
            },
            &CancellationToken::new(),
            &mut |_| {},
        )
    };
    for (entry, total) in [(8191, 8192), (8192, 8191)] {
        assert!(matches!(
            extract_with_limits(entry, total),
            Err(ArchiveError::LimitExceeded(_))
        ));
        assert!(!output.join("sparse.bin").exists());
    }
    let report = extract_with_limits(8192, 8192).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(
        fs::read(output.join("sparse.bin")).unwrap(),
        expected_sparse()
    );

    // PAX 1.0: the map is text at the start of the data.
    let map = b"2\n1024\n512\n4096\n512\n";
    let mut data = map.to_vec();
    data.resize(512, 0);
    data.extend(vec![b'a'; 512]);
    data.extend(vec![b'b'; 512]);
    let mut raw = Raw::default();
    raw.pax(
        b'x',
        &[
            PaxRecord::new("GNU.sparse.major", "1"),
            PaxRecord::new("GNU.sparse.minor", "0"),
            PaxRecord::new("GNU.sparse.name", "pax-sparse.bin"),
            PaxRecord::new("GNU.sparse.realsize", "8192"),
        ],
    )
    .file(Magic::Ustar, "GNUSparseFile.1/pax-sparse.bin", &data);
    let snapshot = open(&folder.write("pax10.tar", &raw.end())).unwrap();
    assert_eq!(names(&snapshot), ["pax-sparse.bin"]);
    assert_eq!(snapshot.entries[0].size, 8192);
    let output = folder.path("pax10");
    extract_all(&snapshot, &output).unwrap();
    assert_eq!(
        fs::read(output.join("pax-sparse.bin")).unwrap(),
        expected_sparse()
    );

    // PAX 0.1: the map is one record.
    let mut raw = Raw::default();
    raw.pax(
        b'x',
        &[
            PaxRecord::new("GNU.sparse.size", "8192"),
            PaxRecord::new("GNU.sparse.map", "1024,512,4096,512"),
            PaxRecord::new("GNU.sparse.name", "pax01.bin"),
        ],
    )
    .file(
        Magic::Ustar,
        "GNUSparseFile.1/x",
        &[vec![b'a'; 512], vec![b'b'; 512]].concat(),
    );
    let snapshot = open(&folder.write("pax01.tar", &raw.end())).unwrap();
    let output = folder.path("pax01");
    extract_all(&snapshot, &output).unwrap();
    assert_eq!(
        fs::read(output.join("pax01.bin")).unwrap(),
        expected_sparse()
    );
}

#[test]
fn sparse_maps_that_do_not_fit_their_data_are_refused() {
    let folder = Folder::new();
    for (index, map) in [
        "4096,512,1024,512",  // out of order
        "1024,4000,4096,512", // overlapping
        "1024,512,8000,512",  // past the size
        "1024,512",           // shorter than the data
    ]
    .into_iter()
    .enumerate()
    {
        let mut raw = Raw::default();
        raw.pax(
            b'x',
            &[
                PaxRecord::new("GNU.sparse.size", "8192"),
                PaxRecord::new("GNU.sparse.map", map),
            ],
        )
        .file(Magic::Ustar, "x", &vec![b'a'; 1024]);
        let result = open(&folder.write(&format!("bad{index}.tar"), &raw.end()));
        assert!(
            matches!(result, Err(ArchiveError::InvalidArchive(_))),
            "{map}: an invalid sparse map must be refused"
        );
    }
    // A huge logical size is the extraction's output, within its limits.
    let mut raw = Raw::default();
    raw.pax(
        b'x',
        &[
            PaxRecord::new("GNU.sparse.size", (1_u64 << 50).to_string()),
            PaxRecord::new("GNU.sparse.map", "0,512"),
        ],
    )
    .file(Magic::Ustar, "huge", &[1; 512]);
    let snapshot = open(&folder.write("huge.tar", &raw.end())).unwrap();
    assert_eq!(snapshot.entries[0].size, 1 << 50);
    let output = folder.path("huge");
    match extract_all(&snapshot, &output) {
        // Where holes take no room, this one is made at once.
        Ok(report) if report.status == ExtractionStatus::Completed => {
            assert_eq!(fs::metadata(output.join("huge")).unwrap().len(), 1 << 50);
        }
        // A disk can have a limit for the length of a file.
        Ok(report) => assert!(matches!(report.error, Some(ArchiveError::Io(_)))),
        Err(error) => {
            assert!(
                matches!(error, ArchiveError::InsufficientSpace { .. }),
                "{error:?}"
            );
            assert!(!output.join("huge").exists());
        }
    }
}

#[test]
fn a_compressed_tar_opens_in_one_step_and_a_plain_stream_stays_a_stream() {
    let folder = Folder::new();
    let tar = sample();
    for (name, bytes) in [("sample.tar.gz", gzip(&tar)), ("sample.tbz2", bzip2(&tar))] {
        let path = folder.write(name, &bytes);
        let snapshot = open(&path).unwrap();
        assert_eq!(
            snapshot.capabilities().provider,
            super::super::TAR_PROVIDER,
            "{name}"
        );
        assert_eq!(snapshot.capabilities().format.id, "tar-ustar");
        assert_eq!(
            names(&snapshot),
            [
                "docs/",
                "docs/readme.txt",
                "docs/latest",
                "docs/again.txt",
                "big.bin"
            ]
        );
        let details = super::super::super::archive_properties(
            &snapshot,
            &BTreeSet::new(),
            &BTreeSet::new(),
            &CancellationToken::new(),
        )
        .unwrap()
        .format_details;
        assert!(
            details
                .iter()
                .any(|detail| detail.label == "Compression" && detail.value != "None")
        );
        assert_eq!(
            preview_entry(
                &snapshot,
                1,
                &ArchiveLimits::default(),
                &CancellationToken::new()
            )
            .unwrap()
            .bytes,
            b"hello tar\n"
        );
        let output = folder.path(&format!("{name}-out"));
        extract_archive(
            &snapshot,
            &ExtractionSelection::Entries(vec![1]),
            &output,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(
            fs::read(output.join("docs/readme.txt")).unwrap(),
            b"hello tar\n"
        );
        assert!(!output.join("big.bin").exists(), "only the selected member");
        // gzip and bzip2 check every byte.
        assert_eq!(test(&snapshot).outcome, TestOutcome::Verified, "{name}");
    }
    // A gzip of something else is a stream.
    let path = folder.write("notes.txt.gz", &gzip(&[b'n'; 4096]));
    let snapshot = open(&path).unwrap();
    assert_eq!(snapshot.capabilities().format.id, "gzip");
}

/// Bytes that do not compress.
pub(super) fn noise(length: usize, seed: u64) -> Vec<u8> {
    let mut state = seed | 1;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

/// Three members, the last two of 64 KiB that do not compress.
fn three_members() -> Vec<u8> {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "a.txt", b"first\n")
        .file(Magic::Ustar, "b.bin", &noise(64 * 1024, 1))
        .file(Magic::Ustar, "c.bin", &noise(64 * 1024, 2));
    raw.end()
}

/// What a damaged TAR must still do: list the members before the damage,
/// say it is damaged, turn editing off, fail its test, and extract.
fn check_damaged(snapshot: &super::super::super::ArchiveSnapshot, names_before: &[&str]) {
    assert_eq!(names(snapshot), names_before);
    assert!(
        snapshot
            .warnings
            .iter()
            .any(|warning| warning.starts_with("The archive is damaged")),
        "a partial archive must report damage"
    );
    assert!(
        !snapshot
            .capabilities()
            .format
            .supports(super::super::super::ArchiveCapability::SaveCopy)
    );
    let report = test(snapshot);
    assert_eq!(report.outcome, TestOutcome::Damaged);
    assert!(report.archive_damage.is_some());
    assert_eq!(report.damaged, 0, "the listed members read");
    let folder = Folder::new();
    let output = folder.path("out");
    extract_all(snapshot, &output).unwrap();
    assert_eq!(fs::read(output.join("a.txt")).unwrap(), b"first\n");
}

#[test]
fn damage_in_a_compressed_tar_is_found_by_the_test_and_the_listing() {
    let folder = Folder::new();
    let mut bytes = gzip(&sample());
    // The CRC-32 in the gzip trailer: every member is listed, and the
    // archive is damaged.
    let at = bytes.len() - 8;
    bytes[at] ^= 0xff;
    let snapshot = open(&folder.write("crc.tar.gz", &bytes)).unwrap();
    assert_eq!(snapshot.entries.len(), 5);
    let report = test(&snapshot);
    assert_eq!(report.outcome, TestOutcome::Damaged);
    assert!(report.archive_damage.unwrap().contains("CRC-32"));
    // A stream cut at 60%, as GNU tar and bsdtar read it: the members
    // before the cut are listed and extract.
    let bytes = gzip(&three_members());
    let cut = &bytes[..bytes.len() * 6 / 10];
    let snapshot = open(&folder.write("short.tar.gz", cut)).unwrap();
    check_damaged(&snapshot, &["a.txt", "b.bin"]);
    // The same for a raw TAR cut inside the last member's data.
    let bytes = three_members();
    let snapshot = open(&folder.write("short.tar", &bytes[..bytes.len() - 40_000])).unwrap();
    check_damaged(&snapshot, &["a.txt", "b.bin"]);
    // Damage before the first member: nothing says the file holds a TAR,
    // so the stream opens as one compressed file.
    let mut bytes = gzip(&three_members());
    bytes.truncate(40);
    let snapshot = open(&folder.write("head.tar.gz", &bytes)).unwrap();
    assert_eq!(snapshot.capabilities().format.id, "gzip");
}

#[test]
fn devices_and_fifos_are_listed_and_never_created() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "a.txt", b"a")
        .header(
            &Header::new(Magic::Ustar, b"null", b'3', 0)
                .octal(329, 8, 1)
                .octal(337, 8, 3),
        )
        .header(&Header::new(Magic::Ustar, b"disk", b'4', 0))
        .header(&Header::new(Magic::Ustar, b"pipe", b'6', 0));
    let folder = Folder::new();
    let snapshot = open(&folder.write("special.tar", &raw.end())).unwrap();
    assert!(
        snapshot.entries[1..]
            .iter()
            .all(|entry| entry.kind == EntryKind::Special)
    );
    let details = entry_details(&snapshot, 1);
    assert!(
        details
            .iter()
            .any(|detail| detail.label == "Device" && detail.value == "1, 3")
    );
    let output = folder.path("out");
    let report = extract_all(&snapshot, &output).unwrap();
    assert_eq!(fs::read(output.join("a.txt")).unwrap(), b"a");
    let skipped: Vec<_> = report
        .skipped
        .iter()
        .map(|skipped| (skipped.path.as_str(), skipped.reason))
        .collect();
    assert_eq!(
        skipped,
        [
            ("null", SkipReason::SpecialFile),
            ("disk", SkipReason::SpecialFile),
            ("pipe", SkipReason::SpecialFile)
        ]
    );
    for name in ["null", "disk", "pipe"] {
        assert!(fs::symlink_metadata(output.join(name)).is_err(), "{name}");
    }
}

#[test]
fn unsafe_paths_and_links_never_touch_outside_files() {
    let folder = Folder::new();
    let outside = folder.write("outside.txt", b"keep");
    for (index, name) in ["../outside.txt", "/tmp/arcforge-tar-absolute", "a/../../x"]
        .into_iter()
        .enumerate()
    {
        let mut raw = Raw::default();
        raw.file(Magic::Ustar, name, b"evil");
        let snapshot = open(&folder.write(&format!("bad{index}.tar"), &raw.end())).unwrap();
        let output = folder.path(&format!("out{index}"));
        let report = extract_all(&snapshot, &output).unwrap();
        if let Some(below) = name.strip_prefix('/') {
            assert_eq!(fs::read(output.join(below)).unwrap(), b"evil");
        } else {
            assert_eq!(report.skipped[0].reason, SkipReason::UnsafePath);
            assert_eq!(report.files_written, 0);
        }
    }
    assert!(!std::path::Path::new("/tmp/arcforge-tar-absolute").exists());
    assert_eq!(fs::read(&outside).unwrap(), b"keep");
    // A link that leads out is not created, and a file through it is not
    // written outside.
    let mut raw = Raw::default();
    raw.link(b'2', "escape", "../")
        .file(Magic::Ustar, "safe.txt", b"ok");
    let snapshot = open(&folder.write("links.tar", &raw.end())).unwrap();
    let output = folder.path("links");
    let report = extract_all(&snapshot, &output).unwrap();
    assert!(
        report
            .skipped
            .iter()
            .any(|skipped| skipped.path == "escape"
                && skipped.reason == SkipReason::LinkTargetOutside)
    );
    assert_eq!(fs::read(output.join("safe.txt")).unwrap(), b"ok");
    // Case and normalization collisions are warned at open. The second one
    // gets a number where the two names are one file.
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "Read.txt", b"1")
        .file(Magic::Ustar, "read.txt", b"2");
    let snapshot = open(&folder.write("case.tar", &raw.end())).unwrap();
    assert!(!snapshot.entries[1].warnings.is_empty());
    let output = folder.path("case");
    extract_all(&snapshot, &output).unwrap();
    let second = if one_file(output.parent().unwrap(), "Read.txt", "read.txt") {
        "read (1).txt"
    } else {
        "read.txt"
    };
    assert_eq!(fs::read(output.join("Read.txt")).unwrap(), b"1");
    assert_eq!(fs::read(output.join(second)).unwrap(), b"2");
}

#[test]
fn damaged_and_oversized_headers_are_refused() {
    let folder = Folder::new();
    let good = sample();
    // A changed byte breaks the header checksum: in the first header
    // nothing says the file is a TAR.
    let mut bad = good.clone();
    bad[10] ^= 1;
    let result = open(&folder.write("checksum.tar", &bad));
    assert!(
        result.is_err(),
        "a bad first header checksum must prevent opening"
    );
    // Later, the members before it are listed and the archive is damaged.
    let mut bad = good.clone();
    bad[1024 + 10] ^= 1;
    let snapshot = open(&folder.write("checksum-later.tar", &bad)).unwrap();
    assert_eq!(names(&snapshot), ["docs/"]);
    assert!(
        snapshot.warnings[0].contains("checksum"),
        "a later bad header must report its checksum error"
    );
    // Truncated inside a member's data: the complete members are listed.
    let cut = &good[..good.len() - 1024 - 30_000];
    let snapshot = open(&folder.write("cut.tar", cut)).unwrap();
    assert_eq!(
        names(&snapshot),
        ["docs/", "docs/readme.txt", "docs/latest", "docs/again.txt"]
    );
    // A PAX header beyond the metadata budget.
    let mut raw = Raw::default();
    raw.pax(b'x', &[PaxRecord::new("comment", vec![b'c'; 64 * 1024])])
        .file(Magic::Ustar, "x", b"x");
    let limits = ArchiveLimits {
        max_metadata_bytes: 16 * 1024,
        ..ArchiveLimits::default()
    };
    let result = open_archive(
        &folder.write("big-pax.tar", &raw.end()),
        &FilenamePolicy::default(),
        &limits,
        &CancellationToken::new(),
    );
    assert!(
        matches!(result, Err(ArchiveError::LimitExceeded(_))),
        "an oversized PAX header must exceed the metadata limit"
    );
    // More members than allowed.
    let limits = ArchiveLimits {
        max_entries: 3,
        ..ArchiveLimits::default()
    };
    let result = open_archive(
        &folder.write("many.tar", &good),
        &FilenamePolicy::default(),
        &limits,
        &CancellationToken::new(),
    );
    assert!(
        matches!(result, Err(ArchiveError::LimitExceeded(_))),
        "too many TAR members must exceed the entry limit"
    );
    // One zero block, or none, ends the archive with a warning.
    let short = &good[..good.len() - 512];
    let snapshot = open(&folder.write("one-zero.tar", short)).unwrap();
    assert_eq!(snapshot.entries.len(), 5);
    assert!(!snapshot.warnings.is_empty());
}

#[test]
fn a_replaced_source_fails_reads_without_writing() {
    let folder = Folder::new();
    let path = folder.write("sample.tar", &sample());
    let snapshot = open(&path).unwrap();
    let mut other = sample();
    other[512 * 3] = b'X';
    fs::remove_file(&path).unwrap();
    fs::write(&path, &other).unwrap();
    let output = folder.path("out");
    let result = extract_all(&snapshot, &output);
    assert!(
        matches!(result, Err(ArchiveError::SourceChanged)),
        "{result:?}"
    );
    assert!(!output.join("big.bin").exists());
}

#[test]
fn seventh_edition_archives_read_as_ustar() {
    let mut raw = Raw::default();
    raw.file(Magic::V7, "old/file.txt", b"v7")
        .header(&Header::new(Magic::V7, b"old/dir/", b'0', 0));
    let folder = Folder::new();
    let snapshot = open(&folder.write("v7.tar", &raw.end())).unwrap();
    assert_eq!(snapshot.capabilities().format.id, "tar-ustar");
    assert_eq!(names(&snapshot), ["old/file.txt", "old/dir/"]);
    assert_eq!(snapshot.entries[1].kind, EntryKind::Directory);
    let details = super::super::super::archive_properties(
        &snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap()
    .format_details;
    assert!(details.iter().any(|detail| detail.value.contains("V7")));
}

#[test]
fn undeclared_names_are_utf8_or_a_guess() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "naïve.txt", b"u")
        .header(&Header::new(Magic::Ustar, b"caf\xe9.txt", b'0', 0));
    let folder = Folder::new();
    let snapshot = open(&folder.write("names.tar", &raw.end())).unwrap();
    assert_eq!(snapshot.entries[0].name.display, "naïve.txt");
    assert_eq!(
        snapshot.entries[0].name.provenance,
        NameProvenance::UndeclaredUtf8
    );
    assert_eq!(
        snapshot.entries[1].name.provenance,
        NameProvenance::ProvisionalCp437
    );
    let report = extract_all(&snapshot, &folder.path("out")).unwrap();
    // Linux has the bytes, and the others the name of the list.
    let bytes = cfg!(all(unix, not(target_os = "macos")));
    assert_eq!(report.guessed_names.len(), usize::from(!bytes));
}

#[test]
fn raw_names_are_the_stored_bytes_in_lowercase_hex() {
    // Bytes below 0x10 keep their leading zero, and bytes above 0x7f are
    // not decoded: the raw name is what the header stores, `./` included.
    let stored = b"./d\x01r/caf\xe9\x0a\xff.TXT";
    let mut raw = Raw::default();
    raw.header(&Header::new(Magic::Ustar, stored, b'0', 0));
    let folder = Folder::new();
    let snapshot = open(&folder.write("raw.tar", &raw.end())).unwrap();
    let expected = "2e2f6401722f636166e90aff2e545854";
    assert_eq!(snapshot.entries[0].raw_name_hex, expected);
    assert_eq!(snapshot.entries[0].raw_local_name_hex, expected);
}

/// `bytes` in Unix compress (LZW, block mode) as `compress(1)` reads it:
/// literal 9-bit codes only, with a clear code before the code width would
/// grow. After a clear the reader skips to the end of the current group of
/// eight codes, so the writer pads to that boundary too.
pub(super) fn unix_compress(bytes: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x9d, 0x90];
    let mut bits = 0_u64;
    let mut held = 0_u32;
    let mut codes = 0_u64;
    let put = |code: u64, out: &mut Vec<u8>, bits: &mut u64, held: &mut u32| {
        *bits |= code << *held;
        *held += 9;
        while *held >= 8 {
            out.push(*bits as u8);
            *bits >>= 8;
            *held -= 8;
        }
    };
    let mut since_clear = 0;
    for &byte in bytes {
        if since_clear == 255 {
            put(256, &mut out, &mut bits, &mut held);
            codes += 1;
            while !codes.is_multiple_of(8) {
                put(0, &mut out, &mut bits, &mut held);
                codes += 1;
            }
            since_clear = 0;
        }
        put(u64::from(byte), &mut out, &mut bits, &mut held);
        codes += 1;
        since_clear += 1;
    }
    if held > 0 {
        out.push(bits as u8);
    }
    out
}

#[test]
fn hash_gives_the_sha256_of_a_tar_that_records_no_checksum() {
    use sha2::{Digest, Sha256};

    use super::super::super::EntryVerdict;
    use super::super::super::stream::{CompressWriter, StreamFormat, StreamWriteOptions};

    let tar = sample();
    let brotli = {
        let mut writer = CompressWriter::new(
            &StreamWriteOptions {
                format: StreamFormat::Brotli,
                level: StreamFormat::Brotli.default_level().unwrap(),
            },
            Vec::new(),
            None,
        )
        .unwrap();
        writer.write_all(&tar).unwrap();
        writer.finish().unwrap()
    };
    let expected = format!("{:x}", Sha256::digest(b"hello tar\n"));
    let folder = Folder::new();
    for (name, bytes, checked) in [
        ("plain.tar", tar.clone(), false),
        ("plain.tar.br", brotli, false),
        ("plain.tar.gz", gzip(&tar), true),
    ] {
        let snapshot = open(&folder.write(name, &bytes)).unwrap();
        let report = test_archive(
            &snapshot,
            &BTreeSet::new(),
            IntegrityMode::Sha256,
            &StreamLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        let entry = report
            .entries
            .iter()
            .find(|entry| entry.name == "docs/readme.txt")
            .unwrap();
        assert_eq!(entry.sha256.as_deref(), Some(expected.as_str()), "{name}");
        if checked {
            assert!(
                matches!(entry.verdict, EntryVerdict::Verified { .. }),
                "{name}"
            );
        } else {
            // The digest is given, and said to be unconfirmed.
            assert!(
                matches!(&entry.verdict, EntryVerdict::Unsupported { reason } if reason.contains("unconfirmed")),
                "{name}: {:?}",
                entry.verdict
            );
        }
    }
}

#[test]
fn every_compressed_tar_suffix_opens_in_one_step() {
    use super::super::super::stream::{
        CompressWriter, StreamFormat, StreamWriteOptions, lz4_tests, lzop_tests,
    };

    let tar = sample();
    let write = |format: StreamFormat| {
        let mut writer = CompressWriter::new(
            &StreamWriteOptions {
                format,
                level: format.default_level().unwrap(),
            },
            Vec::new(),
            None,
        )
        .unwrap();
        writer.write_all(&tar).unwrap();
        writer.finish().unwrap()
    };
    let lzma = {
        let mut bytes = Vec::new();
        let mut writer = lzma_rust2::LzmaWriter::new(
            &mut bytes,
            &lzma_rust2::LzmaOptions::with_preset(6),
            true,
            false,
            Some(tar.len() as u64),
        )
        .unwrap();
        writer.write_all(&tar).unwrap();
        writer.finish().unwrap();
        bytes
    };
    let compress = unix_compress(&tar);
    let lz4 = lz4_tests::Writer {
        linked: true,
        part: 1000,
        ..Default::default()
    };
    // One that is longer than what detection reads.
    let skippable = |rest: Vec<u8>| {
        let mut bytes = 0x184d_2a50_u32.to_le_bytes().to_vec();
        bytes.extend(700_u32.to_le_bytes());
        bytes.resize(708, 0);
        [bytes, rest].concat()
    };
    let folder = Folder::new();
    for (name, bytes, compression) in [
        ("a.tar.gz", write(StreamFormat::Gzip), "gzip stream"),
        ("a.tgz", write(StreamFormat::Gzip), "gzip stream"),
        ("a.tar.bz2", write(StreamFormat::Bzip2), "bzip2 stream"),
        ("a.tbz2", write(StreamFormat::Bzip2), "bzip2 stream"),
        ("a.tar.xz", write(StreamFormat::Xz), "XZ stream"),
        ("a.txz", write(StreamFormat::Xz), "XZ stream"),
        ("a.tar.zst", write(StreamFormat::Zstd), "Zstandard stream"),
        ("a.tzst", write(StreamFormat::Zstd), "Zstandard stream"),
        ("a.tar.lz", write(StreamFormat::Lzip), "LZIP stream"),
        ("a.tar.lz4", lz4.frame(&tar), "LZ4 stream"),
        ("a.tlz4", lz4.frame(&tar), "LZ4 stream"),
        ("b.tar.lz4", lz4_tests::legacy(&tar), "LZ4 stream"),
        (
            "a.tar.lzo",
            lzop_tests::Writer::default().file(&tar),
            "lzop file",
        ),
        (
            "a.tzo",
            lzop_tests::Writer::default().file(&tar),
            "lzop file",
        ),
        ("c.tar.zst", skippable(lz4.frame(&tar)), "LZ4 stream"),
        (
            "c.tar.lz4",
            skippable(write(StreamFormat::Zstd)),
            "Zstandard stream",
        ),
        ("a.tar.Z", compress.clone(), "Unix compress (.Z) stream"),
        ("a.tar.lzma", lzma.clone(), "LZMA (.lzma) stream"),
        ("a.tar.br", write(StreamFormat::Brotli), "Brotli stream"),
        ("a.tar.zz", write(StreamFormat::Zlib), "zlib stream"),
    ] {
        let path = folder.write(name, &bytes);
        let snapshot = open(&path).unwrap();
        assert_eq!(
            snapshot.capabilities().provider,
            super::super::TAR_PROVIDER,
            "{name}"
        );
        assert_eq!(snapshot.capabilities().format.id, "tar-ustar", "{name}");
        assert_eq!(
            names(&snapshot),
            [
                "docs/",
                "docs/readme.txt",
                "docs/latest",
                "docs/again.txt",
                "big.bin"
            ],
            "{name}"
        );
        let details = super::super::super::archive_properties(
            &snapshot,
            &BTreeSet::new(),
            &BTreeSet::new(),
            &CancellationToken::new(),
        )
        .unwrap()
        .format_details;
        assert!(
            details
                .iter()
                .any(|detail| detail.label == "Compression" && detail.value == compression),
            "{name}: {details:?}"
        );
        assert_eq!(
            preview_entry(
                &snapshot,
                1,
                &ArchiveLimits::default(),
                &CancellationToken::new()
            )
            .unwrap()
            .bytes,
            b"hello tar\n",
            "{name}"
        );
        let outcome = test(&snapshot).outcome;
        assert!(
            matches!(outcome, TestOutcome::Verified | TestOutcome::Unverified),
            "{name}: {outcome:?}"
        );
    }
}

#[test]
fn only_an_open_without_a_read_limit_reads_ahead_of_headers() {
    let mut raw = Raw::default();
    for index in 0..200 {
        raw.file(Magic::Ustar, &format!("f{index}.txt"), b"data\n");
        if index == 100 {
            raw.file(Magic::Ustar, "big.bin", &noise(1024 * 1024, 5));
        }
    }
    let tar = raw.end();
    let folder = Folder::new();
    let path = folder.write("small.tar", &tar);
    let length = tar.len() as u64;
    let opened = |limits: &ArchiveLimits| {
        let snapshot = open_archive(
            &path,
            &FilenamePolicy::default(),
            limits,
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(snapshot.entries.len(), 201);
        snapshot.bytes_read_opening().unwrap()
    };
    // Work the user starts reads the headers of small members in reads of
    // up to 64 KiB, which take their data too, and only the header after
    // the large member.
    let unlimited = opened(&ArchiveLimits::user_started());
    assert!(
        (200 * 1024..300 * 1024).contains(&unlimited),
        "{unlimited} of {length}"
    );
    // An open with a limit reads the headers alone, as before, even one
    // the whole file fits.
    let limited = opened(&ArchiveLimits {
        max_read_bytes: 2 * length,
        ..ArchiveLimits::default()
    });
    assert!(limited < 201 * 512 + 8 * 1024, "{limited} of {length}");
}

#[test]
fn the_open_counts_what_it_read_and_a_preview_says_what_it_costs() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "a.txt", b"first\n")
        .file(Magic::Ustar, "big.bin", &noise(2 * 1024 * 1024, 3))
        .file(Magic::Ustar, "z.txt", b"last\n");
    let tar = raw.end();
    let folder = Folder::new();
    // A raw TAR is listed from its headers: the open reads a few blocks,
    // not the 2 MiB member.
    let raw_path = folder.write("plain.tar", &tar);
    let plain = open(&raw_path).unwrap();
    let opened = plain.bytes_read_opening().unwrap();
    assert!((1024..64 * 1024).contains(&opened), "{opened}");
    // A compressed TAR is decoded once: every compressed byte, the first
    // part of the stream again for its facts (the gzip header), and the
    // first piece read by detection, which decodes the first block to see
    // the TAR header. Each extra read is at most 64 KiB.
    let compressed = gzip(&tar);
    let gz_path = folder.write("plain.tar.gz", &compressed);
    let gz = open(&gz_path).unwrap();
    let opened = gz.bytes_read_opening().unwrap();
    let length = compressed.len() as u64;
    assert!(
        (length..length + 3 * 64 * 1024).contains(&opened),
        "{opened} of {length}"
    );
    // An automatic preview of a member deep in a compressed TAR would
    // decode everything before it.
    let limits = ArchiveLimits {
        max_preview_bytes: 1024 * 1024,
        max_read_bytes: 3 * 1024 * 1024 / 2,
        ..ArchiveLimits::default()
    };
    for id in 0..3 {
        assert!(plain.preview_within(id, &limits), "raw {id}");
    }
    assert!(gz.preview_within(0, &limits));
    // big.bin starts early, but reaching its end reads 2 MiB.
    assert!(!gz.preview_within(1, &limits));
    // z.txt comes after 2 MiB of decoded data, and the preview would fail.
    assert!(!gz.preview_within(2, &limits));
    assert!(matches!(
        preview_entry(&gz, 2, &limits, &CancellationToken::new()),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let roomy = ArchiveLimits {
        max_preview_bytes: 4 * 1024 * 1024,
        ..ArchiveLimits::default()
    };
    assert!(gz.preview_within(2, &roomy));
    assert_eq!(
        preview_entry(&gz, 2, &roomy, &CancellationToken::new())
            .unwrap()
            .bytes,
        b"last\n"
    );
}

/// The list of a compressed TAR needs the whole stream, so a test right after the
/// open has nothing left to decode.
#[test]
fn a_test_right_after_the_open_decodes_a_compressed_tar_once() {
    let folder = Folder::new();
    let run = |bytes: &[u8], again: bool, mode| {
        let snapshot = open(&folder.write("case.tar.gz", bytes)).unwrap();
        let test = if again {
            test_archive
        } else {
            test_opened_archive
        };
        let (limits, cancel) = (StreamLimits::default(), CancellationToken::new());
        test(
            &snapshot,
            &BTreeSet::new(),
            mode,
            &limits,
            &cancel,
            &mut |_| {},
        )
        .unwrap()
    };
    let verdicts = |report: &TestReport| -> Vec<_> {
        (report.entries.iter())
            .map(|entry| (entry.entry_id, entry.verdict.clone()))
            .collect()
    };
    let whole = gzip(&sample());
    let (once, twice) = (
        run(&whole, false, IntegrityMode::Test),
        run(&whole, true, IntegrityMode::Test),
    );
    assert_eq!(once.outcome, TestOutcome::Verified);
    assert_eq!((once.bytes_read, twice.bytes_read), (0, whole.len() as u64));
    assert_eq!(verdicts(&once), verdicts(&twice));
    assert_eq!(once.bytes_verified, twice.bytes_verified);
    // A digest needs the data, and a TAR without compression has no check.
    assert!(run(&whole, false, IntegrityMode::Sha256).bytes_read > 0);
    let raw = run(&sample(), false, IntegrityMode::Test);
    assert_eq!(raw.outcome, TestOutcome::Unverified);
    assert!(raw.bytes_read > 0);
    // Damage is found as before: a wrong check, and an end that is missing.
    let mut wrong = whole.clone();
    let at = wrong.len() - 6;
    wrong[at] ^= 1;
    for bytes in [&wrong[..], &whole[..whole.len() - 20]] {
        let (once, twice) = (
            run(bytes, false, IntegrityMode::Test),
            run(bytes, true, IntegrityMode::Test),
        );
        assert_eq!(once.outcome, TestOutcome::Damaged);
        assert_eq!(verdicts(&once), verdicts(&twice));
        assert_eq!(once.archive_damage, twice.archive_damage);
    }
}
