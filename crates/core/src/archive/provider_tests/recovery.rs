//! Diagnosing a file that does not open, and Scan for Entries (#150).

use super::*;

fn scan(path: &Path) -> Result<ArchiveSnapshot, ArchiveError> {
    scan_entries(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
}

fn diagnose(path: &Path) -> OpenFailure {
    let error = open_with_limits(path, &ArchiveLimits::default()).expect_err("does not open");
    diagnose_open(path, &error).failure
}

fn three_entries() -> ZipFixture {
    let mut described = EntryFixture::deflated(b"docs/described.txt", b"written with a descriptor");
    described.descriptor = Some(true);
    zip_fixture(
        &[
            EntryFixture::stored(b"docs/", b""),
            EntryFixture::deflated(b"docs/notes.txt", &b"notes ".repeat(200)),
            described,
        ],
        b"",
    )
}

#[test]
fn a_cut_off_zip_is_incomplete_and_its_whole_entries_are_recovered() {
    let fixture = three_entries();
    // Cut inside the central directory, as an interrupted download does.
    let file = TempArchive::new(&fixture.bytes[..fixture.central_offset + 10]);
    assert_eq!(diagnose(&file.path), OpenFailure::Incomplete);

    let before = fs::read(&file.path).unwrap();
    let snapshot = scan(&file.path).expect("entries are recovered");
    assert_eq!(fs::read(&file.path).unwrap(), before, "the scan only reads");
    let names: Vec<_> = snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect();
    assert_eq!(names, ["docs/", "docs/notes.txt", "docs/described.txt"]);
    assert!(
        snapshot
            .entries
            .iter()
            .all(|entry| entry.warnings[0] == RECOVERED)
    );
    assert_eq!(snapshot.entries[2].size, 25, "sizes from the descriptor");
    assert_eq!(snapshot.capabilities().format.id, "zip-recovered");
    assert!(snapshot.capabilities().supports(ArchiveCapability::Extract));
    assert!(
        !snapshot
            .capabilities()
            .supports(ArchiveCapability::SaveCopy)
    );
    assert!(!snapshot.capabilities().supports(ArchiveCapability::Delete));
    assert!(snapshot.warnings[0].contains("3 entries were recovered"));

    assert_eq!(preview(&snapshot, 1).bytes, b"notes ".repeat(200));
    let report_directory = file.directory.join("out");
    let report = extract_archive(
        &snapshot,
        &ExtractionSelection::All,
        &report_directory,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .expect("recovered entries extract");
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(
        fs::read(report_directory.join("docs/described.txt")).unwrap(),
        b"written with a descriptor"
    );
}

#[test]
fn a_zip_cut_inside_an_entry_lists_it_as_unreadable() {
    let fixture = three_entries();
    let cut = fixture.data_offsets[1] + 5;
    let file = TempArchive::new(&fixture.bytes[..cut]);
    assert_eq!(diagnose(&file.path), OpenFailure::Incomplete);
    let snapshot = scan(&file.path).unwrap();
    assert_eq!(snapshot.entries.len(), 2);
    assert!(
        snapshot.entries[1]
            .warnings
            .iter()
            .any(|warning| warning.contains("ends inside its data")),
        "{:?}",
        snapshot.entries[1].warnings
    );
    assert!(snapshot.check_entry(EntryAccess::Extract, 1).is_err());
    assert!(snapshot.warnings[1].contains("The scan stopped early"));
}

#[test]
fn a_damaged_directory_is_damaged_and_a_bad_crc_is_refused() {
    let mut fixture = zip_fixture(
        &[
            EntryFixture::stored(b"good.txt", b"intact"),
            EntryFixture::stored(b"bad.txt", b"changed"),
        ],
        b"",
    );
    // The end record points outside the file.
    let offset = fixture.eocd_offset + 16;
    fixture.bytes[offset..offset + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    // And one entry's data no longer matches its CRC.
    fixture.bytes[fixture.data_offsets[1]] ^= 0x20;
    let file = TempArchive::new(&fixture.bytes);
    assert!(matches!(diagnose(&file.path), OpenFailure::Damaged { .. }));

    let snapshot = scan(&file.path).unwrap();
    assert_eq!(preview(&snapshot, 0).bytes, b"intact");
    let error = preview_entry(
        &snapshot,
        1,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .expect_err("the CRC does not match");
    assert!(error.to_string().contains("CRC"), "{error}");
}

#[test]
fn a_file_changed_after_the_scan_is_not_read() {
    let fixture = three_entries();
    let file = TempArchive::new(&fixture.bytes[..fixture.central_offset]);
    let snapshot = scan(&file.path).unwrap();
    let mut appended = OpenOptions::new().append(true).open(&file.path).unwrap();
    appended.write_all(b"more").unwrap();
    drop(appended);
    let error = preview_entry(
        &snapshot,
        1,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .expect_err("the file changed");
    assert!(matches!(error, ArchiveError::SourceChanged), "{error}");
}

#[test]
fn the_scan_stops_at_its_entry_limit_and_says_so() {
    let fixture = three_entries();
    let file = TempArchive::new(&fixture.bytes[..fixture.central_offset]);
    let limits = ArchiveLimits {
        max_entries: 2,
        ..ArchiveLimits::default()
    };
    let snapshot = scan_entries(
        &file.path,
        &FilenamePolicy::default(),
        &limits,
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(snapshot.entries.len(), 2);
    assert!(snapshot.warnings[1].contains("limit of 2 entries"));
}

#[test]
fn the_scan_may_read_the_whole_file_whatever_the_open_read_limit() {
    // Many small entries that record their sizes after their data, as
    // Finder writes them, and one larger than the open read limit.
    let mut entries: Vec<_> = (0..20)
        .map(|index| {
            let mut entry = EntryFixture::stored(format!("small-{index}.txt").as_bytes(), b"tiny");
            entry.descriptor = Some(true);
            entry
        })
        .collect();
    let large = b"0123456789abcdef".repeat(4096);
    let mut described = EntryFixture::stored(b"large.bin", &large);
    described.descriptor = Some(true);
    entries.push(described);
    let fixture = zip_fixture(&entries, b"");
    let file = TempArchive::new(&fixture.bytes[..fixture.central_offset]);
    // Less than the file itself: opening's limit alone would stop early.
    let limits = ArchiveLimits {
        max_read_bytes: 32 * 1024,
        ..ArchiveLimits::default()
    };
    assert!(fixture.central_offset as u64 > limits.max_read_bytes);
    let snapshot = scan_entries(
        &file.path,
        &FilenamePolicy::default(),
        &limits,
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(snapshot.entries.len(), 21, "{:?}", snapshot.warnings);
    assert_eq!(snapshot.warnings.len(), 1, "{:?}", snapshot.warnings);
    assert_eq!(snapshot.entries[20].size, large.len() as u64);
}

#[test]
fn the_time_limit_ends_the_scan_and_says_where() {
    let fixture = three_entries();
    let file = TempArchive::new(&fixture.bytes[..fixture.central_offset]);
    let limits = ArchiveLimits {
        operation_timeout: Duration::ZERO,
        ..ArchiveLimits::default()
    };
    let error = scan_entries(
        &file.path,
        &FilenamePolicy::default(),
        &limits,
        &CancellationToken::new(),
    )
    .expect_err("nothing was read in time");
    assert!(
        error
            .to_string()
            .contains("the time limit was reached at byte 0"),
        "{error}"
    );
}

#[test]
fn an_entry_whose_descriptor_is_cut_off_is_still_read() {
    let mut described = EntryFixture::stored(b"last.txt", b"described");
    described.descriptor = Some(true);
    let mut fixture = zip_fixture(
        &[EntryFixture::stored(b"first.txt", b"one"), described],
        b"",
    );
    // This writer also put the sizes and CRC in the local header.
    let header = fixture.data_offsets[1] - 30 - b"last.txt".len();
    fixture.bytes[header + 14..header + 18]
        .copy_from_slice(&crc32fast::hash(b"described").to_le_bytes());
    fixture.bytes[header + 18..header + 22].copy_from_slice(&9_u32.to_le_bytes());
    fixture.bytes[header + 22..header + 26].copy_from_slice(&9_u32.to_le_bytes());
    // The file ends inside the descriptor after the data.
    let end = fixture.descriptor_offsets[1].unwrap() + 10;
    let file = TempArchive::new(&fixture.bytes[..end]);
    let snapshot = scan(&file.path).unwrap();
    assert_eq!(snapshot.entries.len(), 2);
    assert_eq!(preview(&snapshot, 1).bytes, b"described");
    assert!(
        snapshot.warnings[1].contains("ends inside the data descriptor"),
        "{:?}",
        snapshot.warnings
    );

    // Without sizes in the header, the cut descriptor leaves the entry
    // listed but unreadable.
    let mut described = EntryFixture::stored(b"last.txt", b"described");
    described.descriptor = Some(true);
    let fixture = zip_fixture(
        &[EntryFixture::stored(b"first.txt", b"one"), described],
        b"",
    );
    let end = fixture.descriptor_offsets[1].unwrap() + 10;
    let file = TempArchive::new(&fixture.bytes[..end]);
    let snapshot = scan(&file.path).unwrap();
    assert_eq!(snapshot.entries.len(), 2);
    assert!(snapshot.check_entry(EntryAccess::Extract, 1).is_err());
    assert_eq!(preview(&snapshot, 0).bytes, b"one");
}

#[test]
fn a_file_that_is_not_a_zip_has_no_entries_to_scan() {
    let file = TempArchive::new(b"%PDF-1.7\nnot an archive\n");
    assert_eq!(
        diagnose(&file.path),
        OpenFailure::NotArchive {
            content: Some("a PDF document")
        }
    );
    assert!(scan(&file.path).is_err());
    let empty = TempArchive::new(b"");
    assert_eq!(diagnose(&empty.path), OpenFailure::Empty);
    let rar = TempArchive::new(b"Rar!\x1a\x07\x01\x00rest");
    assert!(matches!(
        diagnose(&rar.path),
        OpenFailure::BrokenArchive { format: "RAR", .. }
    ));
    let arj = TempArchive::new(b"\x60\xea\x26\0rest");
    assert_eq!(
        diagnose(&arj.path),
        OpenFailure::BrokenArchive {
            format: "ARJ",
            problem: "its ARJ header is not valid".into()
        }
    );
    // ArcForge reads cabinets (#86), so a cabinet that fails is damaged.
    let cabinet = TempArchive::new(b"MSCF\0\0\0\0rest");
    assert!(matches!(
        diagnose(&cabinet.path),
        OpenFailure::BrokenArchive {
            format: "Microsoft Cabinet",
            ..
        }
    ));
}

/// A local header with both sizes deferred to a ZIP64 field holding
/// `zip64`, then `data`.
fn zip64_local(name: &[u8], method: u16, sizes: [u32; 2], zip64: &[u64], data: &[u8]) -> Vec<u8> {
    let crc = crc32fast::hash(data);
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"PK\x03\x04");
    bytes.extend_from_slice(&45_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&method.to_le_bytes());
    bytes.extend_from_slice(&[0; 4]);
    bytes.extend_from_slice(&crc.to_le_bytes());
    bytes.extend_from_slice(&sizes[0].to_le_bytes());
    bytes.extend_from_slice(&sizes[1].to_le_bytes());
    bytes.extend_from_slice(&(name.len() as u16).to_le_bytes());
    bytes.extend_from_slice(&((4 + 8 * zip64.len()) as u16).to_le_bytes());
    bytes.extend_from_slice(name);
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&((8 * zip64.len()) as u16).to_le_bytes());
    for value in zip64 {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.extend_from_slice(data);
    bytes
}

#[test]
fn sizes_that_cannot_add_up_end_the_scan_instead_of_overflowing() {
    // Two entries that each claim 2^63 bytes: their total passes u64::MAX.
    let huge = 1_u64 << 63;
    let mut bytes = zip64_local(b"a.txt", 0, [u32::MAX; 2], &[huge, 3], b"one");
    bytes.extend(zip64_local(b"b.txt", 0, [u32::MAX; 2], &[huge, 3], b"two"));
    let file = TempArchive::new(&bytes);
    let snapshot = scan(&file.path).expect("the first entry is listed");
    assert_eq!(snapshot.entries.len(), 1);
    assert!(
        snapshot.warnings[1].contains("an entry's sizes cannot be right at byte"),
        "{:?}",
        snapshot.warnings
    );
    // It claims more than it holds, so reading it is refused.
    assert_eq!(snapshot.entries[0].size, huge);
    assert!(
        preview_entry(
            &snapshot,
            0,
            &ArchiveLimits::default(),
            &CancellationToken::new()
        )
        .is_err()
    );
}

#[test]
fn a_local_zip64_field_gives_the_uncompressed_size_first() {
    let data = b"repeated text ".repeat(40);
    let mut encoder =
        flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(&data).unwrap();
    let packed = encoder.finish().unwrap();
    // Only the compressed size defers to the ZIP64 field, which still holds
    // both values, the uncompressed size first.
    let mut bytes = zip64_local(
        b"packed.txt",
        8,
        [u32::MAX, data.len() as u32],
        &[data.len() as u64, packed.len() as u64],
        &packed,
    );
    // The CRC is of the uncompressed data.
    bytes[14..18].copy_from_slice(&crc32fast::hash(&data).to_le_bytes());
    bytes.extend(zip64_local(b"next.txt", 0, [4, 4], &[4, 4], b"next"));
    let file = TempArchive::new(&bytes);
    let snapshot = scan(&file.path).unwrap();
    let names: Vec<_> = snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect();
    assert_eq!(names, ["packed.txt", "next.txt"]);
    assert_eq!(snapshot.entries[0].compressed_size, packed.len() as u64);
    assert_eq!(preview(&snapshot, 0).bytes, data);
    assert_eq!(preview(&snapshot, 1).bytes, b"next");
}

#[test]
fn the_metadata_limit_ends_the_scan_with_the_entries_found_so_far() {
    let fixture = three_entries();
    let file = TempArchive::new(&fixture.bytes[..fixture.central_offset]);
    // The first two headers and names take 35 and 44 bytes.
    let limits = ArchiveLimits {
        max_metadata_bytes: 80,
        ..ArchiveLimits::default()
    };
    let snapshot = scan_entries(
        &file.path,
        &FilenamePolicy::default(),
        &limits,
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(snapshot.entries.len(), 2);
    assert!(
        snapshot.warnings[1].contains("the metadata limit was reached at byte"),
        "{:?}",
        snapshot.warnings
    );
}

#[test]
fn unsigned_data_descriptors_are_found_and_checked() {
    let mut deflated = EntryFixture::deflated(b"deflated.txt", &b"unsigned ".repeat(300));
    deflated.descriptor = Some(false);
    let mut stored = EntryFixture::stored(b"stored.txt", b"stored without a signature");
    stored.descriptor = Some(false);
    let fixture = zip_fixture(
        &[deflated, stored, EntryFixture::stored(b"last.txt", b"last")],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes[..fixture.central_offset]);
    let snapshot = scan(&file.path).unwrap();
    let names: Vec<_> = snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect();
    assert_eq!(names, ["deflated.txt", "stored.txt", "last.txt"]);
    assert_eq!(snapshot.warnings.len(), 1, "{:?}", snapshot.warnings);
    assert_eq!(preview(&snapshot, 0).bytes, b"unsigned ".repeat(300));
    assert_eq!(preview(&snapshot, 1).bytes, b"stored without a signature");
    assert_eq!(preview(&snapshot, 2).bytes, b"last");
}

#[test]
fn a_record_lookalike_inside_the_data_does_not_end_the_entry() {
    // Inside the data: a record whose compressed size is its distance from
    // the data start, followed by a local header signature, with a CRC that
    // does not match the bytes before it.
    let mut data = b"prefix--".to_vec();
    let distance = data.len() as u32;
    data.extend_from_slice(&0_u32.to_le_bytes());
    data.extend_from_slice(&distance.to_le_bytes());
    data.extend_from_slice(&distance.to_le_bytes());
    data.extend_from_slice(b"PK\x03\x04 and the rest of the data");
    let mut entry = EntryFixture::stored(b"tricky.bin", &data);
    entry.descriptor = Some(false);
    let fixture = zip_fixture(&[entry, EntryFixture::stored(b"next.txt", b"next")], b"");
    let file = TempArchive::new(&fixture.bytes[..fixture.central_offset]);
    let snapshot = scan(&file.path).unwrap();
    assert_eq!(snapshot.entries.len(), 2, "{:?}", snapshot.warnings);
    assert_eq!(snapshot.entries[0].size, data.len() as u64);
    assert_eq!(preview(&snapshot, 0).bytes, data);
    assert_eq!(snapshot.entries[1].name.display, "next.txt");
}

/// A sink that takes longer than the time limit over its first write.
struct SlowSink {
    written: u64,
    delay: Option<Duration>,
}

impl Write for SlowSink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if let Some(delay) = self.delay.take() {
            std::thread::sleep(delay);
        }
        self.written += bytes.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn reading_a_recovered_entry_stops_at_the_time_limit() {
    let large = vec![b'r'; 200 * 1024];
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"small.txt", b"small"),
            EntryFixture::stored(b"large.bin", &large),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes[..fixture.central_offset]);
    let snapshot = scan(&file.path).unwrap();

    // A preview with no time left is a limit, not damage.
    let limits = ArchiveLimits {
        operation_timeout: Duration::ZERO,
        ..ArchiveLimits::default()
    };
    assert_eq!(
        preview_entry(&snapshot, 0, &limits, &CancellationToken::new()).unwrap_err(),
        ArchiveError::LimitExceeded("preview time".into())
    );

    // Extraction checks the time between chunks: the first write outlasts
    // the limit, so the rest of the entry is never read. The limit is long
    // enough that a busy machine still reaches the first write in time.
    let limits = StreamLimits {
        operation_timeout: Duration::from_millis(500),
        ..StreamLimits::default()
    };
    let mut stream = begin_stream(&snapshot, &limits, &CancellationToken::new()).unwrap();
    let mut sink = SlowSink {
        written: 0,
        delay: Some(Duration::from_millis(700)),
    };
    assert_eq!(
        stream.copy_entry(1, &mut sink, &mut |_| {}).unwrap_err(),
        ArchiveError::LimitExceeded("extraction time".into())
    );
    assert!(
        sink.written > 0 && sink.written < large.len() as u64,
        "{} bytes written",
        sink.written
    );
    // A limit is not an entry's own damage: the stream stays stopped.
    assert!(!stream.resume_after_entry_error());
    assert!(matches!(
        stream.copy_entry(
            0,
            &mut SlowSink {
                written: 0,
                delay: None
            },
            &mut |_| {}
        ),
        Err(ArchiveError::LimitExceeded(_))
    ));
}

#[test]
fn a_recovered_entry_over_the_output_limits_is_refused_before_any_write() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"first.bin", &[b'1'; 3000]),
            EntryFixture::stored(b"second.bin", &[b'2'; 3000]),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes[..fixture.central_offset]);
    let snapshot = scan(&file.path).unwrap();

    // The total limit holds the first entry but not both: the second is
    // refused by its declared size, with nothing written.
    let limits = StreamLimits {
        max_total_bytes: 5999,
        ..StreamLimits::default()
    };
    let mut stream = begin_stream(&snapshot, &limits, &CancellationToken::new()).unwrap();
    let mut first = SlowSink {
        written: 0,
        delay: None,
    };
    stream.copy_entry(0, &mut first, &mut |_| {}).unwrap();
    assert_eq!(first.written, 3000);
    let mut second = SlowSink {
        written: 0,
        delay: None,
    };
    assert_eq!(
        stream.copy_entry(1, &mut second, &mut |_| {}).unwrap_err(),
        ArchiveError::LimitExceeded("cumulative streamed output bytes".into())
    );
    assert_eq!(second.written, 0);
    assert_eq!(stream.totals().bytes_written, 3000);

    // The limit for one entry is checked the same way.
    let limits = StreamLimits {
        max_entry_bytes: 2999,
        ..StreamLimits::default()
    };
    let mut stream = begin_stream(&snapshot, &limits, &CancellationToken::new()).unwrap();
    let mut sink = SlowSink {
        written: 0,
        delay: None,
    };
    assert_eq!(
        stream.copy_entry(0, &mut sink, &mut |_| {}).unwrap_err(),
        ArchiveError::LimitExceeded("per-entry streamed output bytes".into())
    );
    assert_eq!(sink.written, 0);
}

/// A reader whose reads fail as the system's do.
struct FailingRead;

impl std::io::Read for FailingRead {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::from_raw_os_error(5))
    }
}

#[test]
fn a_failed_read_is_not_taken_for_damage() {
    // The decoder's own complaint has no system error code; a failed read
    // of the file has one. Only the first is damage in the entry.
    let mut chunk = [0_u8; 16];
    let decoder = std::io::Read::read(
        &mut flate2::read::DeflateDecoder::new(&[0x07_u8, 0, 0][..]),
        &mut chunk,
    )
    .unwrap_err();
    assert_eq!(decoder.raw_os_error(), None);
    let system = std::io::Read::read(
        &mut flate2::read::DeflateDecoder::new(FailingRead),
        &mut chunk,
    )
    .unwrap_err();
    assert_eq!(system.raw_os_error(), Some(5));
}
