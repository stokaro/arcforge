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
                EntryVerdict::WrongPassword { .. } => "wrong password",
                EntryVerdict::Unsupported { .. } => "unsupported",
                EntryVerdict::Skipped { .. } => "skipped",
                EntryVerdict::Unreadable { .. } => "unreadable",
                EntryVerdict::MissingFile { .. } => "missing file",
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
    let mut jpeg = EntryFixture::stored(b"other-method.bin", b"data");
    jpeg.method = 96;
    let mut fixture = zip_fixture(
        &[
            EntryFixture::stored(b"docs/", b""),
            EntryFixture::stored(b"docs/first.txt", b"first"),
            EntryFixture::deflated(b"docs/second.txt", &b"second ".repeat(50)),
            encrypted,
            jpeg,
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
        &StreamLimits::user_started(),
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
    let report = run(
        &snapshot,
        IntegrityMode::Test,
        &StreamLimits::user_started(),
    );
    assert_eq!(report.outcome, TestOutcome::Unverified);

    let intact = zip_fixture(&[EntryFixture::stored(b"plain.txt", b"plain")], b"");
    let file = TempArchive::new(&intact.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    assert_eq!(
        run(
            &snapshot,
            IntegrityMode::Test,
            &StreamLimits::user_started()
        )
        .outcome,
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
        ..StreamLimits::user_started()
    };
    let report = run(&snapshot, IntegrityMode::Test, &limits);
    assert_eq!(report.outcome, TestOutcome::Incomplete);
    assert_eq!(report.verified, 1);
    assert!(report.stopped.is_some());
    assert_eq!(results(&report)[2], ("c.txt", "not tested"));
}

#[test]
fn a_read_or_time_limit_keeps_what_was_found() {
    let mut fixture = zip_fixture(
        &[
            EntryFixture::stored(b"a.txt", &[b'a'; 4096]),
            EntryFixture::stored(b"b.txt", &[b'b'; 4096]),
            EntryFixture::stored(b"c.txt", &[b'c'; 4096]),
        ],
        b"",
    );
    fixture.bytes[fixture.data_offsets[0] + 100] ^= 0x01;
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let length = fixture.bytes.len() as u64;
    for max_read_bytes in (0..4 * length).step_by(97) {
        let limits = StreamLimits {
            max_read_bytes,
            ..StreamLimits::user_started()
        };
        let report = test_archive(
            &snapshot,
            &BTreeSet::new(),
            IntegrityMode::Test,
            &limits,
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{max_read_bytes} bytes: {error}"));
        assert_ne!(report.outcome, TestOutcome::Verified);
        if report.stopped.is_some() {
            assert!(report.verified < 2, "{max_read_bytes} bytes");
        }
        if report.entries[0].verdict.damaged() {
            assert_eq!(report.outcome, TestOutcome::Damaged);
        }
    }
    let limits = StreamLimits {
        operation_timeout: Duration::from_nanos(1),
        ..StreamLimits::user_started()
    };
    let report = run(&snapshot, IntegrityMode::Test, &limits);
    assert_eq!(report.outcome, TestOutcome::Incomplete);
    assert_eq!(report.not_tested, 3);
}

#[test]
fn a_limit_never_makes_an_intact_archive_verified() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"a.txt", &[b'a'; 4096]),
            EntryFixture::deflated(b"b.txt", &b"some text ".repeat(400)),
            EntryFixture::stored(b"c.txt", &[b'c'; 4096]),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let length = fixture.bytes.len() as u64;
    let mut outcomes = BTreeSet::new();
    for max_read_bytes in (0..4 * length).step_by(61) {
        let limits = StreamLimits {
            max_read_bytes,
            ..StreamLimits::user_started()
        };
        let report = test_archive(
            &snapshot,
            &BTreeSet::new(),
            IntegrityMode::Test,
            &limits,
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{max_read_bytes} bytes: {error}"));
        match report.outcome {
            TestOutcome::Verified => {
                assert_eq!((report.verified, report.stopped.as_ref()), (3, None));
            }
            TestOutcome::Incomplete => assert!(report.stopped.is_some()),
            other => panic!("{max_read_bytes} bytes: {other:?}"),
        }
        outcomes.insert(format!("{:?}", report.outcome));
    }
    assert_eq!(outcomes.len(), 2, "the sweep reaches both outcomes");
}

/// Append to the file once `entries_done` is reached.
fn change_after(path: &Path, entries: usize) -> impl FnMut(TestProgress) + '_ {
    let mut changed = false;
    move |progress| {
        if !changed && progress.entries_done == entries {
            changed = true;
            let mut file = OpenOptions::new().append(true).open(path).unwrap();
            file.write_all(b"more").unwrap();
        }
    }
}

#[test]
fn a_file_changed_after_a_limit_still_fails_the_test() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"a.bin", &[b'a'; 200_000]),
            EntryFixture::stored(b"b.bin", &[b'b'; 200_000]),
            EntryFixture::stored(b"c.bin", &[b'c'; 200_000]),
        ],
        b"",
    );
    let length = fixture.bytes.len() as u64;

    // The read limit stops the test inside the second entry. The file
    // changes after that, when the last entry is marked not tested: only
    // the final check, on its own allowance, can see it.
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let limits = StreamLimits {
        max_read_bytes: length / 2,
        ..StreamLimits::user_started()
    };
    let stopped = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &limits,
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(
        (stopped.verified, stopped.not_tested, stopped.outcome),
        (1, 2, TestOutcome::Incomplete),
        "the limit stops this test in the middle"
    );
    let error = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &limits,
        &CancellationToken::new(),
        &mut change_after(&file.path, 3),
    )
    .unwrap_err();
    assert_eq!(error, ArchiveError::SourceChanged);

    // Every entry verifies, then the time runs out and the file changes
    // before the stream's own final check: the check on the allowance must
    // still run, and must see the change.
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let limits = StreamLimits {
        operation_timeout: Duration::from_millis(400),
        ..StreamLimits::user_started()
    };
    let mut change = change_after(&file.path, 3);
    let error = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &limits,
        &CancellationToken::new(),
        &mut |progress| {
            if progress.entries_done == 3 {
                std::thread::sleep(Duration::from_millis(450));
            }
            change(progress);
        },
    )
    .unwrap_err();
    assert_eq!(error, ArchiveError::SourceChanged);
}

#[test]
fn a_stream_resumes_only_after_an_entrys_own_damage() {
    let text: Vec<u8> = (0..20_000_u32)
        .flat_map(|index| format!("row {index}\n").into_bytes())
        .collect();
    let mut fixture = zip_fixture(
        &[
            EntryFixture::deflated(b"bad.txt", &text),
            EntryFixture::deflated(b"good.txt", &text),
            EntryFixture::stored(b"large.bin", &[b'l'; 9000]),
        ],
        b"",
    );
    // A reserved Deflate block type: the decoder refuses the stream.
    fixture.bytes[fixture.data_offsets[0]] = 0x07;
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let limits = StreamLimits {
        max_entry_bytes: text.len() as u64,
        ..StreamLimits::default()
    };
    let mut stream = begin_stream(&snapshot, &limits, &CancellationToken::new()).unwrap();
    let mut sink = Vec::new();
    assert!(matches!(
        stream.copy_entry(0, &mut std::io::sink(), &mut |_| {}),
        Err(ArchiveError::InvalidArchive(_))
    ));
    // Until it is resumed, the stream reports no later success.
    assert!(matches!(
        stream.copy_entry(1, &mut sink, &mut |_| {}),
        Err(ArchiveError::InvalidArchive(_))
    ));
    assert!(stream.resume_after_entry_error());
    stream.copy_entry(1, &mut sink, &mut |_| {}).unwrap();
    assert_eq!(sink, text, "the next entry reads from its own offset");

    // A limit is not an entry's damage: the stream stays stopped.
    let limits = StreamLimits {
        max_entry_bytes: 100,
        ..StreamLimits::default()
    };
    let mut stream = begin_stream(&snapshot, &limits, &CancellationToken::new()).unwrap();
    assert!(matches!(
        stream.copy_entry(2, &mut std::io::sink(), &mut |_| {}),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert!(!stream.resume_after_entry_error());
    assert!(matches!(
        stream.copy_entry(1, &mut std::io::sink(), &mut |_| {}),
        Err(ArchiveError::LimitExceeded(_))
    ));
}

#[test]
fn damaged_entries_do_not_restart_the_stream() {
    let entries: Vec<_> = (0..300)
        .map(|index| EntryFixture::stored(format!("{index:03}.bin").as_bytes(), &[b'z'; 64]))
        .collect();
    let mut fixture = zip_fixture(&entries, b"");
    for &offset in &fixture.data_offsets.clone() {
        fixture.bytes[offset] ^= 0x01;
    }
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let length = fixture.bytes.len() as u64;
    let report = run(
        &snapshot,
        IntegrityMode::Test,
        &StreamLimits::user_started(),
    );
    assert_eq!(
        (report.damaged, report.outcome),
        (300, TestOutcome::Damaged)
    );
    // A new stream per damaged entry would check the whole directory each
    // time: hundreds of times the archive's length.
    assert!(
        report.bytes_read < 4 * length,
        "{} bytes read for a {length}-byte archive",
        report.bytes_read
    );
    assert_eq!(report.bytes_verified, 0);
}

#[test]
fn a_link_is_read_by_the_stream_and_cannot_hide_later_damage() {
    let target = vec![b't'; 300_000];
    let mut fixture = zip_fixture(
        &[
            EntryFixture::stored(b"link", &target),
            EntryFixture::stored(b"good.txt", &[b'g'; 4096]),
            EntryFixture::stored(b"bad.txt", &[b'b'; 4096]),
        ],
        b"",
    );
    let central = fixture.central_headers[0];
    fixture.bytes[central + 5] = 3;
    fixture.bytes[central + 38..central + 42].copy_from_slice(&(0o120_777_u32 << 16).to_le_bytes());
    fixture.bytes[fixture.data_offsets[2] + 7] ^= 0x01;
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    assert_eq!(snapshot.entries[0].kind, EntryKind::Symlink);
    let report = run(
        &snapshot,
        IntegrityMode::Test,
        &StreamLimits::user_started(),
    );
    assert_eq!(
        results(&report),
        [
            ("link", "verified"),
            ("good.txt", "verified"),
            ("bad.txt", "damaged")
        ]
    );
    assert_eq!(report.bytes_verified, 300_000 + 4096);

    // A link's damage is found the same way.
    fixture.bytes[fixture.data_offsets[0] + 9] ^= 0x01;
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let report = run(
        &snapshot,
        IntegrityMode::Test,
        &StreamLimits::user_started(),
    );
    assert_eq!(results(&report)[0], ("link", "damaged"));
    // Extraction still refuses to stream a link.
    let mut stream = begin_stream(
        &snapshot,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(matches!(
        stream.copy_entry(0, &mut std::io::sink(), &mut |_| {}),
        Err(ArchiveError::Unsupported(_))
    ));
}

#[test]
fn a_cancelled_test_reports_nothing() {
    let mut fixture = zip_fixture(
        &[
            EntryFixture::stored(b"a.txt", &[b'a'; 4096]),
            EntryFixture::stored(b"b.txt", &[b'b'; 4096]),
        ],
        b"",
    );
    // Damage found before the cancellation is not reported either.
    fixture.bytes[fixture.data_offsets[0]] ^= 0x01;
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let cancel = CancellationToken::new();
    let error = test_archive(
        &snapshot,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &cancel,
        &mut |progress| {
            if progress.entries_done == 1 {
                cancel.cancel();
            }
        },
    )
    .unwrap_err();
    assert_eq!(error, ArchiveError::Cancelled);
}

#[test]
fn a_stream_checks_the_path_once_per_pass_and_the_file_at_each_entry() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"a.txt", b"one"),
            EntryFixture::stored(b"b.txt", b"two"),
            EntryFixture::stored(b"c.txt", b"three"),
        ],
        b"",
    );
    let limits = StreamLimits::user_started();
    let cancel = CancellationToken::new();

    // The archive's folder moved away and another with the same bytes put
    // in its place, which leaves the opened file itself untouched: the
    // stream reads on from the file it opened, the one listed, and its end
    // finds that the path names another file.
    let file = TempArchive::new(&fixture.bytes);
    let folder = file.directory.join("folder");
    fs::create_dir(&folder).unwrap();
    let path = folder.join("archive.zip");
    fs::write(&path, &fixture.bytes).unwrap();
    let snapshot = open_with_limits(&path, &ArchiveLimits::default()).unwrap();
    let mut stream = begin_stream(&snapshot, &limits, &cancel).unwrap();
    let mut sink = Vec::new();
    stream.copy_entry(0, &mut sink, &mut |_| {}).unwrap();
    let moved = fs::rename(&folder, file.directory.join("moved"));
    if cfg!(windows) && moved.is_err() {
        // Windows does not move a folder that holds an open file.
        stream.copy_entry(1, &mut sink, &mut |_| {}).unwrap();
        stream.finish().unwrap();
    } else {
        moved.unwrap();
        fs::create_dir(&folder).unwrap();
        fs::write(&path, &fixture.bytes).unwrap();
        stream.copy_entry(1, &mut sink, &mut |_| {}).unwrap();
        assert_eq!(stream.finish().unwrap_err(), ArchiveError::SourceChanged);
    }
    assert_eq!(sink, b"onetwo");
    drop(snapshot);

    // A write to the file itself stops the next entry: each entry checks
    // the file it reads.
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let mut stream = begin_stream(&snapshot, &limits, &cancel).unwrap();
    stream
        .copy_entry(0, &mut std::io::sink(), &mut |_| {})
        .unwrap();
    let mut appended = OpenOptions::new().append(true).open(&file.path).unwrap();
    appended.write_all(b"more").unwrap();
    drop(appended);
    assert_eq!(
        stream
            .copy_entry(1, &mut std::io::sink(), &mut |_| {})
            .unwrap_err(),
        ArchiveError::SourceChanged
    );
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
        &StreamLimits::user_started(),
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
    let report = run(
        &snapshot,
        IntegrityMode::Sha256,
        &StreamLimits::user_started(),
    );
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
    let report = run(
        &snapshot,
        IntegrityMode::Test,
        &StreamLimits::user_started(),
    );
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
        &StreamLimits::user_started(),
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
fn a_damaged_recovered_entry_counts_its_reads_and_the_rest_is_tested() {
    let mut fixture = zip_fixture(
        &[
            EntryFixture::stored(b"first.txt", &[b'f'; 3000]),
            EntryFixture::stored(b"second.txt", &[b's'; 3000]),
        ],
        b"",
    );
    fixture.bytes[fixture.data_offsets[0] + 10] ^= 0x01;
    let directory = fixture.central_headers[0];
    let file = TempArchive::new(&fixture.bytes[..directory]);
    let snapshot = scan_entries(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let report = run(
        &snapshot,
        IntegrityMode::Test,
        &StreamLimits::user_started(),
    );
    assert_eq!(
        results(&report),
        [("first.txt", "damaged"), ("second.txt", "verified")]
    );
    assert!(report.bytes_read >= 6000, "{}", report.bytes_read);
    assert_eq!(report.bytes_verified, 3000);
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
        &StreamLimits::user_started(),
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
    let hashed = run(
        &snapshot,
        IntegrityMode::Sha256,
        &StreamLimits::user_started(),
    );
    let (text, left_out) = checksum_list(&snapshot, &hashed);
    assert_eq!(
        left_out,
        [(
            "dup.txt".to_owned(),
            "more than one file has this path".to_owned()
        )]
    );
    let own = parse_checksum_list(&text).unwrap();
    assert_eq!(own.len(), 3);
    let report = verify_checksums(
        &snapshot,
        &own,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.outcome, TestOutcome::Verified);
    assert_eq!(report.not_listed, 2, "the two dup.txt files");

    // A selection with one of the two: the other is outside the test, and
    // the path is still one a line cannot name.
    let one = test_archive(
        &snapshot,
        &BTreeSet::from([0, 2]),
        IntegrityMode::Sha256,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let (text, left_out) = checksum_list(&snapshot, &one);
    assert_eq!(left_out.len(), 1);
    assert_eq!(parse_checksum_list(&text).unwrap().len(), 1);
}

#[test]
fn a_list_from_the_archive_always_checks_against_it() {
    // Names a checksum list cannot carry safely are left out of the list
    // the archive writes, so its own list is never refused.
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"a//b.txt", b"empty part"),
            EntryFixture::stored(b"1:2.txt", b"colon, not a drive"),
            EntryFixture::stored(b"dir/../up.txt", b"dot dot"),
            EntryFixture::stored(b"dir/x\\y.txt", b"backslash"),
            EntryFixture::stored(b"plain.txt", b"plain"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let hashed = run(
        &snapshot,
        IntegrityMode::Sha256,
        &StreamLimits::user_started(),
    );
    let (text, left_out) = checksum_list(&snapshot, &hashed);
    let left: Vec<_> = left_out.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(left, ["a//b.txt", "dir/../up.txt"]);
    let listed = parse_checksum_list(&text).expect("the archive's own list is accepted");
    let paths: Vec<_> = listed.iter().map(|line| line.path.as_str()).collect();
    assert_eq!(paths, ["1:2.txt", "dir/x\\y.txt", "plain.txt"]);

    // The same list with Windows line ends, the escaped line included.
    let crlf = text.replace('\n', "\r\n");
    assert_eq!(parse_checksum_list(&crlf).unwrap(), listed);
    let report = verify_checksums(
        &snapshot,
        &parse_checksum_list(&crlf).unwrap(),
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!((report.matches, report.outcome), (3, TestOutcome::Verified));

    // A leading ./, as find writes it, names the same place.
    let found = text.replace("  ", "  ./");
    assert_eq!(parse_checksum_list(&found).unwrap(), listed);
    let both = format!(
        "{digest}  ./plain.txt\n{digest}  plain.txt\n",
        digest = "a".repeat(64)
    );
    assert!(
        parse_checksum_list(&both)
            .unwrap_err()
            .reason
            .contains("listed twice")
    );
    for refused in ["./", "./../x", "a/./b", ".//x", "./."] {
        let list = format!("{}  {refused}\n", "a".repeat(64));
        assert!(parse_checksum_list(&list).is_err(), "{refused}");
    }

    // A drive letter is still refused; a list without lines never passes.
    let digest = "a".repeat(64);
    assert!(parse_checksum_list(&format!("{digest}  C:evil.txt\n")).is_err());
    for empty in ["", "\n\r\n  \n"] {
        assert_eq!(
            parse_checksum_list(empty).unwrap_err().reason,
            "the list has no checksum lines"
        );
    }
}

#[test]
fn a_recovered_listing_never_checks_as_verified() {
    let fixture = zip_fixture(
        &[EntryFixture::stored(b"whole.txt", b"complete entry")],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes[..fixture.central_offset]);
    let snapshot = scan_entries(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let list = format!("{:x}  whole.txt\n", Sha256::digest(b"complete entry"));
    let report = verify_checksums(
        &snapshot,
        &parse_checksum_list(&list).unwrap(),
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.matches, 1);
    assert!(report.recovered);
    assert_eq!(report.outcome, TestOutcome::Unverified);
}

/// A list larger than the 64 MiB and longer than the 100,000 lines that
/// `hash --check` used to refuse (#543), written to a file a line at a
/// time. It is read a line at a time too, three times over: to check it,
/// to find the files it names, and to report each line.
#[test]
fn a_list_past_the_former_size_and_line_limits_is_checked() {
    let sha = |bytes: &[u8]| format!("{:x}", Sha256::digest(bytes));
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"first.txt", b"one"),
            EntryFixture::stored(b"second.txt", b"two"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let path = file.directory.join("SHA256SUMS");
    let missing = 100_001u64;
    let padding = "p".repeat(600);
    {
        let mut list = std::io::BufWriter::new(fs::File::create(&path).unwrap());
        writeln!(list, "{}  first.txt", sha(b"one")).unwrap();
        for index in 0..missing {
            writeln!(list, "{}  gone/{index}-{padding}.txt", "0".repeat(64)).unwrap();
        }
        writeln!(list, "{}  second.txt", sha(b"changed")).unwrap();
    }
    let length = fs::metadata(&path).unwrap().len();
    assert!(length > 64 << 20, "{length} bytes");

    let cancel = CancellationToken::new();
    let mut list = ChecksumList::read(fs::File::open(&path).unwrap(), &cancel).unwrap();
    assert_eq!(list.lines(), missing + 2);
    let run = check_checksums(
        &snapshot,
        &mut list,
        &StreamLimits::user_started(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let summary = run.summary().clone();
    assert_eq!(
        (summary.matches, summary.differs, summary.missing),
        (1, 1, missing)
    );
    assert_eq!(summary.outcome, TestOutcome::Damaged);
    let mut checks = run.checks(&mut list, &cancel).unwrap();
    let first = checks.next().unwrap().unwrap();
    assert_eq!(
        (first.path.as_str(), first.result),
        ("first.txt", ChecksumResult::Matches)
    );
    let mut count = 1u64;
    let mut last = None;
    for check in checks {
        last = Some(check.unwrap());
        count += 1;
    }
    assert_eq!(count, missing + 2);
    let last = last.unwrap();
    assert_eq!(last.path, "second.txt");
    assert_eq!(
        last.result,
        ChecksumResult::Differs {
            actual_sha256: sha(b"two")
        }
    );
}

/// The list is read again to report each line; one that changed in between
/// is refused rather than reported against what was checked.
#[test]
fn a_list_that_changes_while_it_is_checked_is_refused() {
    let sha = |bytes: &[u8]| format!("{:x}", Sha256::digest(bytes));
    let fixture = zip_fixture(&[EntryFixture::stored(b"kept.txt", b"kept")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_limits(&file.path, &ArchiveLimits::default()).unwrap();
    let path = file.directory.join("SHA256SUMS");
    let original = format!("{}  kept.txt\n{}  gone.txt\n", sha(b"kept"), sha(b"gone"));
    let cancel = CancellationToken::new();
    let limits = StreamLimits::user_started();

    // Changed after it was read and before the files were found.
    fs::write(&path, &original).unwrap();
    let mut list = ChecksumList::read(fs::File::open(&path).unwrap(), &cancel).unwrap();
    fs::write(&path, original.replace("gone", "lost")).unwrap();
    let error = check_checksums(&snapshot, &mut list, &limits, &cancel, &mut |_| {})
        .err()
        .expect("a changed list is refused");
    assert!(
        matches!(&error, ChecksumCheckError::List(error) if error.reason.contains("changed")),
        "{error}"
    );

    // Changed after the files were read, before the lines are reported: a
    // line that names its file with another digest stops the report there.
    fs::write(&path, &original).unwrap();
    let mut list = ChecksumList::read(fs::File::open(&path).unwrap(), &cancel).unwrap();
    let run = check_checksums(&snapshot, &mut list, &limits, &cancel, &mut |_| {}).unwrap();
    fs::write(&path, original.replace(&sha(b"kept"), &sha(b"else"))).unwrap();
    let results: Vec<_> = run.checks(&mut list, &cancel).unwrap().collect();
    assert_eq!(results.len(), 1);
    assert!(
        matches!(&results[0], Err(ChecksumCheckError::List(error)) if error.line == 1),
        "{results:?}"
    );

    // A change to a line that names no file shows when the list ends.
    fs::write(&path, &original).unwrap();
    let mut list = ChecksumList::read(fs::File::open(&path).unwrap(), &cancel).unwrap();
    let run = check_checksums(&snapshot, &mut list, &limits, &cancel, &mut |_| {}).unwrap();
    fs::write(&path, original.replace("gone", "lost")).unwrap();
    let results: Vec<_> = run.checks(&mut list, &cancel).unwrap().collect();
    assert_eq!(results.len(), 3, "{results:?}");
    assert!(results[0].is_ok() && results[1].is_ok());
    assert!(matches!(&results[2], Err(ChecksumCheckError::List(_))));
}

#[test]
fn reading_a_long_list_stops_when_canceled() {
    let mut text = String::new();
    for index in 0..10_000 {
        text.push_str(&format!("{}  file-{index}.txt\n", "a".repeat(64)));
    }
    let cancel = CancellationToken::new();
    cancel.cancel();
    let error = ChecksumList::read(std::io::Cursor::new(text.into_bytes()), &cancel)
        .err()
        .expect("a canceled read stops");
    assert_eq!(error, ChecksumCheckError::Archive(ArchiveError::Cancelled));
}

/// Blank lines count toward the checks for Cancel too: a list of nothing
/// but line feeds is read to its end otherwise.
#[test]
fn reading_a_list_of_blank_lines_stops_when_canceled() {
    let cancel = CancellationToken::new();
    cancel.cancel();
    let error = ChecksumList::read(std::io::Cursor::new(vec![b'\n'; 10_000]), &cancel)
        .err()
        .expect("a canceled read stops");
    assert_eq!(error, ChecksumCheckError::Archive(ArchiveError::Cancelled));
}

/// A line longer than any path an archive holds is refused once it passes
/// that length, so a file without line feeds, here a sparse run of zeros,
/// is not read into memory whole.
#[test]
fn a_line_longer_than_any_archive_path_is_refused() {
    let file = TempArchive::new(b"");
    let path = file.directory.join("SHA256SUMS");
    let prefix = format!("{}  ", "a".repeat(64));
    let list = fs::File::create(&path).unwrap();
    (&list).write_all(prefix.as_bytes()).unwrap();
    list.set_len(prefix.len() as u64 + (256 << 20) + 1).unwrap();
    drop(list);
    let error = ChecksumList::read(fs::File::open(&path).unwrap(), &CancellationToken::new())
        .err()
        .expect("the line is refused");
    let ChecksumCheckError::List(error) = error else {
        panic!("the list is refused: {error:?}");
    };
    assert_eq!(error.line, 1);
    assert!(
        error.reason.contains("longer than 256 MiB"),
        "{}",
        error.reason
    );
}
