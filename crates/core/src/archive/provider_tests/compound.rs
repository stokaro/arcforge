//! CFB reference files written by the independent generator in research/compound-fixtures.
use super::*;

const DOC: &[u8] = include_bytes!("../../../../../tests/fixtures/compound/storage-v3.cfb");
const DOC4: &[u8] = include_bytes!("../../../../../tests/fixtures/compound/storage-v4.cfb");

fn read(file: &TempArchive, limits: &ArchiveLimits) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive(
        &file.path,
        &FilenamePolicy::default(),
        limits,
        &CancellationToken::new(),
    )
}

fn listing(file: &TempArchive) -> ArchiveSnapshot {
    read(file, &ArchiveLimits::default()).unwrap()
}

#[test]
fn empty_cfb_versions_are_recognized_from_the_header_without_a_suffix() {
    for bytes in [
        include_bytes!("../../../../../tests/fixtures/compound/empty-v3.cfb").as_slice(),
        include_bytes!("../../../../../tests/fixtures/compound/empty-v4.cfb").as_slice(),
    ] {
        let file = TempArchive::new(bytes);
        let doc = listing(&file);
        assert!(doc.entries.is_empty());
        assert_eq!(doc.capabilities().format.id, "ole-cfb");
        assert!(!doc.capabilities().format.write);
    }
}

#[test]
fn mini_and_regular_streams_match_the_writer_and_7zip() {
    for bytes in [DOC, DOC4] {
        let file = TempArchive::new(bytes);
        let doc = listing(&file);
        assert_eq!(doc.capabilities().format.id, "ole-cfb");
        assert_eq!(doc.entries.len(), 11);
        assert_eq!(doc.uncompressed_size, 16768);
        let stable = listing(&file);
        assert_eq!(doc.metadata_revision, stable.metadata_revision);
        let cancel = CancellationToken::new();
        let out = file.directory.join("streams");
        let report = extract_archive(
            &doc,
            &ExtractionSelection::All,
            &out,
            &ExtractionLimits::default(),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed);
        assert!(out.join("First/Empty").is_dir());
        for (path, body) in [
            ("mini", vec![0x44; 4095]),
            ("normal", vec![0x77; 4096]),
            ("empty", vec![]),
            ("First/plain", b"first\n".to_vec()),
            ("Second/plain", b"second\n".to_vec()),
            ("First/雪.txt", vec![0x5a; 139]),
            (
                "First/sectors.bin",
                (0..8417).map(|i| (i % 251) as u8).collect(),
            ),
            ("[5]opaque", b"metadata".to_vec()),
        ] {
            let item = doc
                .entries
                .iter()
                .find(|e| e.name.display == path)
                .expect(path);
            let same = stable.entries.iter().find(|e| e.id == item.id).unwrap();
            assert_eq!(same.name.display, path);
            if path == "First/雪.txt" {
                assert_eq!(item.raw_name_hex, "ea962e00740078007400");
            }
            assert_eq!(item.size, body.len() as u64);
            let p = preview_entry(&doc, item.id, &ArchiveLimits::default(), &cancel).unwrap();
            assert_eq!(p.bytes, body, "{path}");
            assert_eq!(fs::read(out.join(path)).unwrap(), body, "{path}");
        }
        let tested = test_archive(
            &doc,
            &BTreeSet::new(),
            IntegrityMode::Sha256,
            &StreamLimits::default(),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(tested.outcome, TestOutcome::Unverified);
        assert_eq!(tested.damaged, 0);
        assert_eq!(tested.verified, 0);
        assert_eq!(fs::read(&file.path).unwrap(), bytes);
    }
}

#[test]
fn sector_reads_respect_budgets_cancellation_and_the_open_file_identity() {
    let file = TempArchive::new(DOC);
    for limit in [
        ArchiveLimits {
            max_entries: 3,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 1400,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_read_bytes: 511,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            operation_timeout: Duration::ZERO,
            ..ArchiveLimits::default()
        },
    ] {
        let err = read(&file, &limit).unwrap_err();
        assert!(matches!(err, ArchiveError::LimitExceeded(_)), "{err:?}");
    }
    let doc = listing(&file);
    assert!(doc.session.bytes_read_opening().unwrap() < DOC.len() as u64 - 8417);
    let stream = doc
        .entries
        .iter()
        .find(|e| e.name.display == "First/sectors.bin")
        .unwrap()
        .id;
    let cancel = CancellationToken::new();
    let preview = |limits: &ArchiveLimits, token: &CancellationToken| {
        preview_entry(&doc, stream, limits, token)
    };
    let too_small = ArchiveLimits {
        max_preview_bytes: 8192,
        ..ArchiveLimits::default()
    };
    assert!(matches!(
        preview(&too_small, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let stopped = CancellationToken::new();
    stopped.cancel();
    assert!(matches!(
        preview(&ArchiveLimits::default(), &stopped),
        Err(ArchiveError::Cancelled)
    ));
    fs::rename(&file.path, file.directory.join("old")).unwrap();
    fs::write(&file.path, DOC).unwrap();
    assert!(matches!(
        preview(&ArchiveLimits::default(), &cancel),
        Err(ArchiveError::SourceChanged)
    ));
}

fn number(b: &mut [u8], offset: usize, n: u32) {
    b[offset..offset + 4].copy_from_slice(&n.to_le_bytes());
}

fn name(b: &mut [u8], offset: usize, name: &str) {
    let utf16: Vec<_> = name
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    b[offset..offset + 64].fill(0);
    b[offset..offset + utf16.len()].copy_from_slice(&utf16);
    b[offset + 64..offset + 66].copy_from_slice(&(utf16.len() as u16).to_le_bytes());
}

fn rejects(bytes: &[u8]) {
    let file = TempArchive::new(bytes);
    assert!(matches!(
        read(&file, &ArchiveLimits::default()),
        Err(ArchiveError::InvalidArchive(_))
    ));
    assert_eq!(fs::read(&file.path).unwrap(), bytes);
}

#[test]
fn the_last_data_sector_may_end_after_the_last_declared_byte() {
    // Windows Installer can omit the unused end of a final data sector.
    // These independent files end with First/sectors.bin (8,417 bytes).
    for (bytes, sector) in [(DOC, 512), (DOC4, 4096)] {
        let end = bytes.len() - sector + 8417 % sector;
        for len in [end, end + 1, bytes.len() - 1] {
            let file = TempArchive::new(&bytes[..len]);
            let doc = listing(&file);
            let id = doc
                .entries
                .iter()
                .find(|e| e.name.display == "First/sectors.bin")
                .unwrap()
                .id;
            let body = preview_entry(
                &doc,
                id,
                &ArchiveLimits::default(),
                &CancellationToken::new(),
            )
            .unwrap();
            assert_eq!(
                body.bytes,
                (0..8417).map(|i| (i % 251) as u8).collect::<Vec<_>>()
            );
            assert_eq!(fs::read(&file.path).unwrap(), &bytes[..len]);
        }
        rejects(&bytes[..end - 1]);
        // A short sector must belong to a stream, even if its own FAT entry
        // looks like a plausible end marker.
        let mut extra = bytes.to_vec();
        extra.push(0x20);
        rejects(&extra);
        number(
            &mut extra,
            sector + (bytes.len() / sector - 1) * 4,
            u32::MAX - 1,
        );
        rejects(&extra);
    }
    // A real metadata sector is always read in full.
    let empty = include_bytes!("../../../../../tests/fixtures/compound/empty-v4.cfb");
    rejects(&empty[..empty.len() - 1]);
}

#[test]
fn rejects_broken_directory_graphs_and_sector_ownership() {
    // All offsets refer to the committed, independently written v3 file.
    let end = u32::MAX - 1;
    for (offset, value) in [
        (8, 1),
        (36, 1),
        (40, 3),
        (44, 0),
        (48, u32::MAX),
        (60, 1 << 30),
        (64, 2),
        (68, 5),
        (72, 1),
        (76, 80),
        (80, 0),
        (512, end),
        (512 + 4, 1),     // Directory cycle.
        (512 + 4 * 4, 4), // Root stream cycle.
        (512 + 4 * 14, 15_000),
        (512 + 4 * 14, 14),
        (512 + 4 * 14, end),
        (512 + 4 * 15, 22), // Shares space with sectors.bin.
        (512 + 4 * 21, 21), // Extra link after the declared length.
        (2048 + 4 * 5, 5),
        (2048 + 4 * 5, 127),
        (2048 + 4 * 5, end),
        (1024 + 76, 0),
        (1024 + 76, 93),
        (1024 + 76, u32::MAX),
        (1152 + 68, 1),
        (1152 + 76, 7),
        (1152 + 120, 1),
        (1536 + 76, 1),
        (1664 + 116, 0), // Reuses a mini-sector owned by the first storage.
        (3200 + 116, 0),
        (3328 + 120, u32::MAX),
        (3456 + 116, 70),
    ] {
        let mut b = DOC.to_vec();
        number(&mut b, offset, value);
        rejects(&b);
    }
    let mut b = DOC4.to_vec();
    number(&mut b, 40, 2);
    rejects(&b);
    for len in [8, 511, 512, DOC.len() - 512, DOC.len() - 512 + 224] {
        rejects(&DOC[..len]);
    }
}

#[test]
fn no_directory_component_can_introduce_a_parent_or_separator() {
    for unsafe_name in ["..", ".", "../out", r"..\out", "/root", "x\0y"] {
        let mut b = DOC.to_vec();
        name(&mut b, 1152, unsafe_name);
        rejects(&b);
    }
}

#[test]
fn ambiguous_names_have_separate_ids_and_keep_both_payloads() {
    let mut b = DOC.to_vec();
    name(&mut b, 3200, "mini");
    let file = TempArchive::new(&b);
    let doc = listing(&file);
    let items: Vec<_> = doc
        .entries
        .iter()
        .filter(|e| e.name.display == "mini")
        .collect();
    assert_eq!(items.len(), 2);
    assert_ne!(items[0].id, items[1].id);
    assert!(
        items
            .iter()
            .all(|e| e.warnings.iter().any(|w| w.contains("entry by ID")))
    );
    let mut payloads: Vec<_> = items
        .iter()
        .map(|e| {
            preview_entry(
                &doc,
                e.id,
                &ArchiveLimits::default(),
                &CancellationToken::new(),
            )
            .unwrap()
            .bytes
        })
        .collect();
    payloads.sort();
    assert_eq!(payloads, [vec![0x44; 4095], vec![0x77; 4096]]);
}

#[test]
fn reading_charges_a_whole_selection_and_stops_after_cancel() {
    let file = TempArchive::new(DOC);
    let doc = listing(&file);
    let ids: Vec<_> = doc
        .entries
        .iter()
        .filter(|e| e.name.display.ends_with("/plain"))
        .map(|e| e.id)
        .collect();
    assert_eq!(ids.len(), 2);
    let token = CancellationToken::new();
    let limits = StreamLimits {
        max_read_bytes: 12,
        ..StreamLimits::default()
    };
    let mut stream = begin_stream(&doc, &limits, &token).unwrap();
    assert!(matches!(
        stream.preflight_entries(&mut ids.iter().copied()),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert_eq!(stream.totals().bytes_read, 0);
    assert!(matches!(
        stream.finish(),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let mut stream = begin_stream(&doc, &limits, &token).unwrap();
    let mut output = Vec::new();
    assert!(matches!(
        stream.copy_entry(ids[0], &mut output, &mut |_| token.cancel()),
        Err(ArchiveError::Cancelled)
    ));
    let count = output.len();
    assert!(count > 0);
    assert!(matches!(
        stream.copy_entry(ids[1], &mut output, &mut |_| {}),
        Err(ArchiveError::Cancelled)
    ));
    assert_eq!(output.len(), count);
    assert!(matches!(stream.finish(), Err(ArchiveError::Cancelled)));
}

#[test]
fn stopping_while_loading_the_directory_produces_no_snapshot() {
    let file = TempArchive::new(DOC4);
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let sink = OpenProgressSink::every_report(move |p| {
        if p.phase == OpenPhase::Reading && p.bytes >= 4096 {
            stop.cancel();
        }
    });
    let outcome = open_archive_with_progress(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &cancel,
        None,
        &sink,
    );
    assert!(matches!(outcome, Err(ArchiveError::Cancelled)));
}

#[test]
fn the_allocation_tables_respect_the_memory_limit() {
    let file = TempArchive::new(DOC);
    let limit = ArchiveLimits {
        decoder_memory: DecoderMemory::Allowed(64),
        ..ArchiveLimits::default()
    };
    assert!(matches!(
        read(&file, &limit),
        Err(ArchiveError::MemoryNeeded { .. })
    ));
}

#[test]
fn follows_two_difat_sectors_without_reading_the_large_stream_until_selected() {
    use std::io::Read as _;
    let mut bytes = Vec::new();
    let fixture = include_bytes!("../../../../../tests/fixtures/compound/difat.cfb.gz");
    flate2::read::GzDecoder::new(&fixture[..])
        .take(17 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .unwrap();
    let file = TempArchive::new(&bytes);
    let doc = listing(&file);
    assert!(doc.session.bytes_read_opening().unwrap() < 128 * 1024);
    let item = doc
        .entries
        .iter()
        .find(|e| e.name.display == "large")
        .unwrap();
    assert_eq!(item.size, 15 * 1024 * 1024);
    let mut reader =
        begin_stream(&doc, &StreamLimits::default(), &CancellationToken::new()).unwrap();
    let mut result = Vec::new();
    reader
        .copy_entry(item.id, &mut result, &mut |_| {})
        .unwrap();
    assert_eq!(reader.finish().unwrap().bytes_read, item.size);
    assert_eq!(result.len() as u64, item.size);
    assert!(result.starts_with(b"first"));
    assert!(result[5..result.len() - 4].iter().all(|&b| b == 0));
    assert!(result.ends_with(b"last"));

    let first = u32::from_le_bytes(bytes[68..72].try_into().unwrap());
    let link = (first as usize + 1) * 512 + 508;
    for invalid in [first, 0, u32::MAX - 1, 70_000] {
        number(&mut bytes, link, invalid);
        rejects(&bytes);
    }
}

#[test]
fn the_fragment_index_cannot_exceed_the_allocation_memory_limit() {
    // Reorder only the links of the eight identical sectors of "normal".
    let mut fragmented = DOC.to_vec();
    for pair in [14u32, 16, 18, 20, 15, 17, 19, 21].windows(2) {
        number(&mut fragmented, 512 + 4 * pair[0] as usize, pair[1]);
    }
    let file = TempArchive::new(&fragmented);
    assert_eq!(listing(&file).uncompressed_size, 16768);
    let contiguous = TempArchive::new(DOC);
    let with_memory = |limit| ArchiveLimits {
        decoder_memory: DecoderMemory::Allowed(limit),
        ..ArchiveLimits::default()
    };
    // First find the exact budget with a single run for "normal".
    let (mut low, mut high) = (0, 64 * 1024);
    while low < high {
        let middle = (low + high) / 2;
        match read(&contiguous, &with_memory(middle)) {
            Ok(_) => high = middle,
            Err(ArchiveError::MemoryNeeded { .. }) => low = middle + 1,
            Err(e) => panic!("{e:?}"),
        }
    }
    assert!(read(&contiguous, &with_memory(low)).is_ok());
    assert!(matches!(
        read(&file, &with_memory(low)),
        Err(ArchiveError::MemoryNeeded { .. })
    ));
}

#[test]
fn storage_separators_count_toward_the_metadata_budget() {
    let file = TempArchive::new(DOC);
    let doc = listing(&file);
    let bytes = doc.session.bytes_read_opening().unwrap()
        + doc
            .entries
            .iter()
            .map(|e| e.name.display.len() as u64)
            .sum::<u64>();
    let at = ArchiveLimits {
        max_metadata_bytes: bytes,
        ..ArchiveLimits::default()
    };
    assert!(read(&file, &at).is_ok());
    assert!(matches!(
        read(
            &file,
            &ArchiveLimits {
                max_metadata_bytes: bytes - 1,
                ..at
            }
        ),
        Err(ArchiveError::LimitExceeded(_))
    ));
}

#[test]
fn changing_the_source_length_changes_the_revision_even_for_unused_sectors() {
    let file = TempArchive::new(include_bytes!(
        "../../../../../tests/fixtures/compound/empty-v3.cfb"
    ));
    let before = listing(&file).metadata_revision;
    OpenOptions::new()
        .append(true)
        .open(&file.path)
        .unwrap()
        .write_all(&[0; 512])
        .unwrap();
    assert_ne!(before, listing(&file).metadata_revision);
}

#[test]
fn replacing_the_file_after_begin_stream_stops_before_a_single_byte() {
    for preflight in [true, false] {
        let file = TempArchive::new(DOC);
        let doc = listing(&file);
        let id = doc
            .entries
            .iter()
            .find(|e| e.name.display == "normal")
            .unwrap()
            .id;
        let mut reader =
            begin_stream(&doc, &StreamLimits::default(), &CancellationToken::new()).unwrap();
        fs::rename(&file.path, file.directory.join("was.cfb")).unwrap();
        fs::write(&file.path, DOC).unwrap();
        if preflight {
            assert!(matches!(
                reader.preflight_entries(&mut [id].into_iter()),
                Err(ArchiveError::SourceChanged)
            ));
        }
        let mut out = Vec::new();
        assert!(matches!(
            reader.copy_entry(id, &mut out, &mut |_| {}),
            Err(ArchiveError::SourceChanged)
        ));
        assert!(out.is_empty());
        assert_eq!(reader.totals().bytes_read, 0);
        assert!(matches!(reader.finish(), Err(ArchiveError::SourceChanged)));
    }
}

#[test]
fn totals_include_the_prefix_accepted_before_an_output_failure() {
    struct Prefix(bool);
    impl Write for Prefix {
        fn write(&mut self, chunk: &[u8]) -> std::io::Result<usize> {
            if std::mem::take(&mut self.0) {
                Ok(13.min(chunk.len()))
            } else {
                Err(std::io::Error::other("test output full"))
            }
        }
        fn flush(&mut self) -> std::io::Result<()> {
            unreachable!()
        }
    }
    let file = TempArchive::new(DOC);
    let doc = listing(&file);
    let id = doc
        .entries
        .iter()
        .find(|e| e.name.display == "normal")
        .unwrap()
        .id;
    let mut reader =
        begin_stream(&doc, &StreamLimits::default(), &CancellationToken::new()).unwrap();
    assert!(
        reader
            .copy_entry(id, &mut Prefix(true), &mut |_| {})
            .is_err()
    );
    assert_eq!(reader.totals().bytes_written, 13);
    assert_eq!(reader.totals().entries, 0);
    assert!(reader.finish().is_err());
}
