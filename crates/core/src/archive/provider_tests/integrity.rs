//! Test goes on past damaged entries and reports each one (#45, #190).

use sha2::{Digest, Sha256};

use super::*;

fn run(snapshot: &ArchiveSnapshot, mode: IntegrityMode, limits: &StreamLimits) -> TestReport {
    test_archive(
        snapshot,
        &BTreeSet::new(),
        mode,
        limits,
        &CancellationToken::new(),
        &mut |_| {},
    )
    .expect("the test runs")
}

fn results(report: &TestReport) -> Vec<(&str, &str)> {
    report
        .entries
        .iter()
        .map(|entry| {
            let result = match entry.verdict {
                EntryVerdict::Verified { .. } => "verified",
                EntryVerdict::Damaged { .. } => "damaged",
                EntryVerdict::Encrypted => "encrypted",
                EntryVerdict::Unsupported { .. } => "unsupported",
                EntryVerdict::Skipped { .. } => "skipped",
                EntryVerdict::Unreadable { .. } => "unreadable",
                EntryVerdict::NotTested => "not tested",
            };
            (entry.name.as_str(), result)
        })
        .collect()
}

#[test]
fn a_damaged_entry_is_reported_and_the_test_goes_on() {
    let mut encrypted = EntryFixture::stored(b"secret.txt", b"cipher text");
    encrypted.flags |= 1;
    let mut bzip2 = EntryFixture::stored(b"other-method.bin", b"data");
    bzip2.method = 12;
    let mut fixture = zip_fixture(
        &[
            EntryFixture::stored(b"docs/", b""),
            EntryFixture::stored(b"docs/first.txt", b"first"),
            EntryFixture::deflated(b"docs/second.txt", &b"second ".repeat(50)),
            encrypted,
            bzip2,
            EntryFixture::stored(b"docs/last.txt", b"last"),
        ],
        b"",
    );
    // The second file's data no longer matches its CRC.
    fixture.bytes[fixture.data_offsets[1]] ^= 0x01;
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let before = fs::read(&file.path).unwrap();

    let report = run(
        &snapshot,
        IntegrityMode::Test,
        &test_limits(before.len() as u64),
    );
    assert_eq!(
        results(&report),
        [
            ("docs/", "verified"),
            ("docs/first.txt", "damaged"),
            ("docs/second.txt", "verified"),
            ("secret.txt", "encrypted"),
            ("other-method.bin", "unsupported"),
            ("docs/last.txt", "verified"),
        ]
    );
    assert_eq!(report.outcome, TestOutcome::Damaged);
    assert_eq!(
        (report.verified, report.damaged, report.unverified),
        (3, 1, 2)
    );
    assert!(!report.recovered);
    assert_eq!(report.problems().count(), 3);
    assert_eq!(fs::read(&file.path).unwrap(), before, "a test only reads");
}

#[test]
fn entries_that_cannot_be_checked_never_make_a_verified_archive() {
    let mut encrypted = EntryFixture::stored(b"secret.txt", b"cipher text");
    encrypted.flags |= 1;
    let fixture = zip_fixture(
        &[EntryFixture::stored(b"plain.txt", b"plain"), encrypted],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let report = run(&snapshot, IntegrityMode::Test, &test_limits(1 << 20));
    assert_eq!(report.outcome, TestOutcome::Unverified);

    let intact = zip_fixture(&[EntryFixture::stored(b"plain.txt", b"plain")], b"");
    let file = TempArchive::new(&intact.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    assert_eq!(
        run(&snapshot, IntegrityMode::Test, &test_limits(1 << 20)).outcome,
        TestOutcome::Verified
    );
}

#[test]
fn a_limit_stops_the_test_and_marks_the_rest_not_tested() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"a.txt", &[b'a'; 4096]),
            EntryFixture::stored(b"b.txt", &[b'b'; 4096]),
            EntryFixture::stored(b"c.txt", &[b'c'; 4096]),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let limits = StreamLimits {
        max_total_bytes: 6000,
        ..test_limits(1 << 20)
    };
    let report = run(&snapshot, IntegrityMode::Test, &limits);
    assert_eq!(report.outcome, TestOutcome::Incomplete);
    assert_eq!(report.verified, 1);
    assert!(report.stopped.is_some());
    assert_eq!(results(&report)[2], ("c.txt", "not tested"));
}

#[test]
fn a_changed_file_fails_the_test() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"a.txt", b"one")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let mut appended = OpenOptions::new().append(true).open(&file.path).unwrap();
    appended.write_all(b"more").unwrap();
    drop(appended);
    let error = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &test_limits(1 << 20),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .expect_err("the file changed");
    assert!(matches!(error, ArchiveError::SourceChanged), "{error}");
}

#[test]
fn hashing_the_whole_archive_reads_only_files() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"folder/", b""),
            EntryFixture::deflated(b"folder/a.txt", b"alpha"),
            EntryFixture::stored(b"b.txt", b"beta"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let report = run(&snapshot, IntegrityMode::Sha256, &test_limits(1 << 20));
    let digests: Vec<_> = report
        .entries
        .iter()
        .map(|entry| (entry.name.as_str(), entry.sha256.clone().unwrap()))
        .collect();
    let sha = |bytes: &[u8]| format!("{:x}", Sha256::digest(bytes));
    assert_eq!(
        digests,
        [("folder/a.txt", sha(b"alpha")), ("b.txt", sha(b"beta"))]
    );
}

#[test]
fn a_recovered_listing_can_be_tested_and_a_cut_entry_does_not_pass() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"whole.txt", b"complete entry"),
            EntryFixture::stored(b"cut.txt", &[b'x'; 200]),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes[..fixture.data_offsets[1] + 50]);
    let snapshot = scan_entries(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(snapshot.capabilities().supports(ArchiveCapability::Test));
    assert!(snapshot.capabilities().supports(ArchiveCapability::Hash));
    assert!(
        !snapshot
            .capabilities()
            .supports(ArchiveCapability::SaveCopy)
    );
    let report = run(&snapshot, IntegrityMode::Test, &test_limits(1 << 20));
    assert!(report.recovered);
    assert_eq!(
        results(&report),
        [("whole.txt", "verified"), ("cut.txt", "damaged")]
    );
    assert_eq!(report.outcome, TestOutcome::Damaged);

    // Even when every entry tested reads well, a recovered archive is not
    // verified.
    let whole = test_archive(
        &snapshot,
        &BTreeSet::from([0]),
        IntegrityMode::Test,
        &test_limits(1 << 20),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(
        (whole.verified, whole.outcome),
        (1, TestOutcome::Unverified)
    );
}

#[test]
fn checksum_lists_escape_like_sha256sum_and_refuse_unsafe_paths() {
    let digest = "a".repeat(64);
    assert_eq!(
        list_line("plain/name.txt", &digest),
        format!("{digest}  plain/name.txt\n")
    );
    let odd = "line\nfeed\\back\rslash";
    let line = list_line(odd, &digest);
    assert_eq!(line, format!("\\{digest}  line\\nfeed\\\\back\\rslash\n"));
    let parsed =
        parse_checksum_list(&format!("{line}{}  sp ace ü.txt\r\n\n", "B".repeat(64))).unwrap();
    assert_eq!(parsed[0].path, odd);
    assert_eq!(parsed[1].path, "sp ace ü.txt");
    assert_eq!(
        parsed[1].sha256,
        "b".repeat(64),
        "digests are compared in lowercase"
    );

    for (text, reason) in [
        (format!("{digest}  ../escape.txt"), ". or .."),
        (format!("{digest}  /absolute.txt"), "not a relative path"),
        (format!("{digest}  C:/drive.txt"), "not a relative path"),
        (format!("{digest}  a//b.txt"), "empty"),
        (format!("{digest}  a\\..\\b.txt"), ". or .."),
        (
            format!("{digest}  same.txt\n{digest}  same.txt"),
            "listed twice",
        ),
        (format!("{digest}  "), "empty"),
        ("not a digest  name.txt".to_owned(), "64-digit"),
        (format!("\\{digest}  bad\\tescape"), "escaped path"),
    ] {
        let error = parse_checksum_list(&text).expect_err(&text);
        assert!(error.to_string().contains(reason), "{text:?}: {error}");
    }
}

#[test]
fn checksums_are_checked_against_the_archive_without_extracting() {
    let sha = |bytes: &[u8]| format!("{:x}", Sha256::digest(bytes));
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"same.txt", b"unchanged"),
            EntryFixture::stored(b"changed.txt", b"new content"),
            EntryFixture::stored(b"dup.txt", b"one"),
            EntryFixture::stored(b"dup.txt", b"two"),
            EntryFixture::stored(b"unlisted.txt", b"extra"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let list = format!(
        "{}  same.txt\n{}  changed.txt\n{}  gone.txt\n{}  dup.txt\n",
        sha(b"unchanged"),
        sha(b"old content"),
        sha(b"gone"),
        sha(b"one"),
    );
    let listed = parse_checksum_list(&list).unwrap();
    let report = verify_checksums(
        &snapshot,
        &listed,
        &test_limits(1 << 20),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let results: Vec<_> = report
        .checks
        .iter()
        .map(|check| (check.path.as_str(), check.result.clone()))
        .collect();
    assert_eq!(
        results,
        [
            ("same.txt", ChecksumResult::Matches),
            (
                "changed.txt",
                ChecksumResult::Differs {
                    actual_sha256: sha(b"new content")
                }
            ),
            ("gone.txt", ChecksumResult::Missing),
            ("dup.txt", ChecksumResult::Ambiguous),
        ]
    );
    assert_eq!(report.outcome, TestOutcome::Damaged);
    assert_eq!(report.not_listed, 1);

    // A list made from the archive leaves out the path two files share and
    // checks clean against it.
    let hashed = run(&snapshot, IntegrityMode::Sha256, &test_limits(1 << 20));
    let (text, ambiguous) = checksum_list(&hashed);
    assert_eq!(ambiguous, ["dup.txt"]);
    let own = parse_checksum_list(&text).unwrap();
    assert_eq!(own.len(), 3);
    let report = verify_checksums(
        &snapshot,
        &own,
        &test_limits(1 << 20),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.outcome, TestOutcome::Verified);
    assert_eq!(report.not_listed, 2, "the two dup.txt files");
}
