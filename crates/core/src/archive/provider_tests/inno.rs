//! File-only Inno Setup 6.0.5 packages. See research/installer-fixtures.
use super::*;

macro_rules! example {
    ($file:literal) => {
        include_bytes!(concat!("../../../../../tests/fixtures/inno/", $file)).as_slice()
    };
}

fn read(file: &TempArchive, limits: &ArchiveLimits) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive(
        &file.path,
        &FilenamePolicy::default(),
        limits,
        &CancellationToken::new(),
    )
}

fn last(doc: &ArchiveSnapshot) -> EntryId {
    doc.entries
        .iter()
        .find(|e| e.name.display == "Notes.txt")
        .unwrap()
        .id
}

fn verify(file: &TempArchive, solid: bool) {
    let source = fs::read(&file.path).unwrap();
    let doc = read(file, &Default::default()).unwrap();
    assert_eq!(doc.capabilities().format.id, "inno");
    assert!(!doc.capabilities().format.write);
    assert_eq!(doc.entries.len(), 3);
    assert_eq!(doc.in_solid_stream(last(&doc)), solid);
    let cancel = CancellationToken::new();
    let expected = [
        ("Guides/First.txt", b"Light and shade\n".repeat(90)),
        ("Guides/Second.txt", b"Field notes on paper.\n".repeat(80)),
        ("Notes.txt", b"Original test material.\n".to_vec()),
    ];
    for (name, data) in expected.iter().rev() {
        let entry = doc
            .entries
            .iter()
            .find(|e| &e.name.display == name)
            .unwrap();
        assert_eq!(entry.size, data.len() as u64);
        assert_eq!(entry.modified_time.utc_seconds, Some(1768566600));
        let result = preview_entry(&doc, entry.id, &Default::default(), &cancel).unwrap();
        assert_eq!(&result.bytes, data);
    }
    let out = file.directory.join("extracted");
    let report = extract_archive(
        &doc,
        &ExtractionSelection::All,
        &out,
        &Default::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    for (path, data) in expected {
        assert_eq!(fs::read(out.join(path)).unwrap(), data);
    }
    let again = read(file, &Default::default()).unwrap();
    assert_eq!(doc.metadata_revision, again.metadata_revision);
    assert_eq!(fs::read(&file.path).unwrap(), source);
}

#[test]
fn stored_and_compressed_payloads_match_their_sources() {
    for source in [
        example!("stored.bin"),
        example!("plain-table.bin"),
        example!("zip.bin"),
        example!("lzma.bin"),
        example!("lzma2.bin"),
        example!("bzip.bin"),
        example!("signed-zip.bin"),
        example!("signed-lzma2.bin"),
    ] {
        verify(&TempArchive::new(source), false);
    }
}

#[test]
fn solid_chunks_preserve_boundaries_when_read_in_reverse() {
    for source in [
        example!("solid-zip.bin"),
        example!("solid-lzma.bin"),
        example!("solid-lzma2.bin"),
    ] {
        verify(&TempArchive::new(source), true);
    }
}

#[test]
fn an_external_slice_is_required_bound_and_checked() {
    let file = TempArchive::new(example!("external.bin"));
    let missing = read(&file, &Default::default());
    assert!(
        matches!(missing,Err(ArchiveError::MissingSidecar{reference,..}) if reference=="fixture-1.bin")
    );
    let slice = file.directory.join("fixture-1.bin");
    fs::write(&slice, b"wrong media").unwrap();
    assert!(matches!(
        read(&file, &Default::default()),
        Err(ArchiveError::InvalidArchive(_))
    ));
    fs::write(&slice, example!("external-1.bin")).unwrap();
    verify(&file, false);
    let doc = read(&file, &Default::default()).unwrap();
    fs::write(&slice, b"changed").unwrap();
    assert!(matches!(
        preview_entry(
            &doc,
            last(&doc),
            &Default::default(),
            &CancellationToken::new()
        ),
        Err(ArchiveError::SourceChanged)
    ));
}

#[cfg(unix)]
#[test]
fn a_link_cannot_substitute_for_a_volume() {
    let file = TempArchive::new(example!("external.bin"));
    let other = file.directory.join("other");
    fs::write(&other, example!("external-1.bin")).unwrap();
    std::os::unix::fs::symlink(&other, file.directory.join("fixture-1.bin")).unwrap();
    assert!(matches!(
        read(&file, &Default::default()),
        Err(ArchiveError::SidecarDenied { .. })
    ));
}

fn position(body: &[u8], word: &[u8]) -> usize {
    body.windows(word.len()).position(|v| v == word).unwrap()
}

fn require_bad(data: &[u8]) {
    let result = read(&TempArchive::new(data), &Default::default());
    assert!(
        matches!(result, Err(ArchiveError::InvalidArchive(_))),
        "{:?}",
        result.as_ref().err()
    );
}

#[test]
fn corrupt_loader_packet_header_and_truncated_data_are_not_program_views() {
    let source = example!("zip.bin");
    let loader = position(source, b"rDlPtS");
    let setup = position(source, b"Inno Setup Setup Data");
    for at in [loader + 36, setup + 64, setup + 81, 1024] {
        let mut bad = source.to_vec();
        bad[at] ^= 1;
        require_bad(&bad);
    }
    require_bad(&source[..source.len() - 1]);
    let mut newer = source.to_vec();
    newer[setup + 23] = b'7';
    let result = read(&TempArchive::new(&newer), &Default::default());
    assert!(matches!(result, Err(ArchiveError::Unsupported(_))));
}

#[test]
fn a_signed_installer_ends_where_its_certificate_table_starts() {
    super::nsis::check_signed(example!("signed-zip.bin"), example!("zip.bin"), false);
    super::nsis::check_signed(example!("signed-lzma2.bin"), example!("lzma2.bin"), false);
}

fn modify_table(edit: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let mut bytes = example!("plain-table.bin").to_vec();
    let start = position(&bytes, b"Inno Setup Setup Data") + 64;
    let size = u32::from_le_bytes(bytes[start + 4..start + 8].try_into().unwrap()) as usize;
    let data = &mut bytes[start + 13..start + 9 + size];
    edit(data);
    let crc = crc32fast::hash(data);
    bytes[start + 9..start + 13].copy_from_slice(&crc.to_le_bytes());
    bytes
}

fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

#[test]
fn reconstructed_names_must_stay_inside_the_destination() {
    let source = modify_table(|table| {
        let at = position(table, &wide(r"{app}\Guides\First.txt"));
        let path = wide(r"{app}\..\bad\First.txt");
        table[at..at + path.len()].copy_from_slice(&path);
    });
    require_bad(&source);
}

#[test]
fn data_and_metadata_have_independent_checks() {
    let mut data = example!("stored.bin").to_vec();
    let at = position(&data, b"Field notes");
    data[at] ^= 1;
    let file = TempArchive::new(&data);
    let doc = read(&file, &Default::default()).unwrap();
    let id = doc
        .entries
        .iter()
        .find(|e| e.name.display == "Guides/Second.txt")
        .unwrap()
        .id;
    let result = preview_entry(&doc, id, &Default::default(), &CancellationToken::new());
    assert!(matches!(result, Err(ArchiveError::InvalidArchive(_))));
    assert_eq!(
        preview_entry(
            &doc,
            last(&doc),
            &Default::default(),
            &CancellationToken::new()
        )
        .unwrap()
        .bytes,
        b"Original test material.\n"
    );
}

#[test]
fn limits_and_cancellation_stop_setup_reads() {
    let file = TempArchive::new(example!("solid-lzma2.bin"));
    for limits in [
        ArchiveLimits {
            max_entries: 2,
            ..Default::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 300,
            ..Default::default()
        },
    ] {
        assert!(matches!(
            read(&file, &limits),
            Err(ArchiveError::LimitExceeded(_))
        ));
    }
    assert!(matches!(
        read(
            &file,
            &ArchiveLimits {
                decoder_memory: DecoderMemory::Allowed(1024),
                ..Default::default()
            }
        ),
        Err(ArchiveError::MemoryNeeded { .. })
    ));
    let doc = read(&file, &Default::default()).unwrap();
    let id = last(&doc);
    assert!(!doc.preview_within(
        id,
        &ArchiveLimits {
            max_preview_bytes: 100,
            ..Default::default()
        }
    ));
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let sink = OpenProgressSink::every_report(move |p| {
        if p.phase == OpenPhase::Copying && p.decoded_bytes > 0 {
            stop.cancel();
        }
    });
    let result = preview_entry_payload_with_progress(&doc, id, &Default::default(), &cancel, &sink);
    assert!(matches!(result, Err(ArchiveError::Cancelled)));
}

#[test]
fn a_stray_loader_string_in_a_resource_is_not_an_index() {
    let mut source = example!("zip.bin").to_vec();
    let id = position(&source, &11111u32.to_le_bytes());
    source[id..id + 4].copy_from_slice(&10u32.to_le_bytes());
    let file = TempArchive::new(&source);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(doc.capabilities().format.id, "pe");
}

#[test]
fn the_last_file_requires_the_chunk_trailer_even_when_its_digest_matches() {
    let mut bad = example!("solid-zip.bin").to_vec();
    let at = position(&bad, b"Inno Setup Setup Data") - 9;
    bad[at] ^= 1; // Adler-32 preceding the compiler's empty stream
    let file = TempArchive::new(&bad);
    let doc = read(&file, &Default::default()).unwrap();
    let cancel = CancellationToken::new();
    let first = doc.entries[0].id;
    assert_eq!(
        preview_entry(&doc, first, &Default::default(), &cancel)
            .unwrap()
            .bytes,
        b"Light and shade\n".repeat(90)
    );
    let report = test_archive(
        &doc,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &Default::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.outcome, TestOutcome::Damaged);
    assert_eq!(report.verified, 2);
    assert!(matches!(
        preview_entry(&doc, last(&doc), &Default::default(), &cancel),
        Err(ArchiveError::InvalidArchive(_))
    ));
}

#[test]
fn an_independent_file_reports_the_complete_packed_extent() {
    for (bytes, expected) in [
        (example!("zip.bin"), Some(37)),
        (example!("lzma2.bin"), Some(41)),
        (example!("solid-zip.bin"), None),
        (example!("solid-lzma2.bin"), None),
    ] {
        let file = TempArchive::new(bytes);
        let doc = read(&file, &Default::default()).unwrap();
        assert_eq!(doc.entries[0].container.packed_size, expected);
    }
}

#[test]
fn a_new_setup_index_cannot_reuse_an_old_revision_at_the_same_time() {
    let file = TempArchive::new(example!("plain-table.bin"));
    let doc = read(&file, &Default::default()).unwrap();
    let before = fs::metadata(&file.path).unwrap().modified().unwrap();
    let changed = modify_table(|table| {
        let at = position(table, &wide("Archive Notes"));
        table[at] = b'B';
    });
    fs::write(&file.path, changed).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&file.path)
        .unwrap()
        .set_modified(before)
        .unwrap();
    assert_eq!(
        revalidate_archive(&doc, &Default::default(), &CancellationToken::new()).err(),
        Some(ArchiveError::SourceChanged)
    );
}

#[test]
fn decoder_estimates_cannot_read_past_the_aggregate_open_budget() {
    use super::super::registry::{ArchiveProvider, ProviderSource};
    let provider = super::super::package::PackageProvider::PACKAGES;
    for bytes in [
        example!("zip.bin"),
        example!("bzip.bin"),
        example!("lzma.bin"),
    ] {
        let file = TempArchive::new(bytes);
        let open = |max_read_bytes| {
            let input = ProviderSource::new(file.path.clone(), fs::File::open(&file.path).unwrap());
            let meter = input.meter.clone();
            let result = provider.open_after_program(
                input,
                &Default::default(),
                &ArchiveLimits {
                    max_read_bytes,
                    ..Default::default()
                },
                &CancellationToken::new(),
                None,
            );
            (result, meter.total())
        };
        let (doc, total) = open(u64::MAX);
        assert!(doc.unwrap().is_some());
        let (limited, read) = open(total - 1);
        assert!(read < total, "read {read} with {} available", total - 1);
        assert!(matches!(limited, Err(ArchiveError::LimitExceeded(_))));
    }
}

fn number(data: &[u8], at: usize) -> usize {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize
}

#[test]
fn unsupported_media_are_reported_before_requesting_a_volume() {
    for (field, flag, reason) in [(4, 1, "multiple volumes"), (72, 64, "encrypted")] {
        let mut bytes = example!("external.bin").to_vec();
        let first = position(&bytes, b"Inno Setup Setup Data") + 64;
        let second = first + 9 + number(&bytes, first + 4);
        assert_eq!(bytes[second + 8], 0);
        let start = second + 13;
        bytes[start + field] |= flag;
        let crc = crc32fast::hash(&bytes[start..start + 3 * 74]);
        bytes[second + 9..start].copy_from_slice(&crc.to_le_bytes());
        let file = TempArchive::new(&bytes);
        let result = read(&file, &Default::default());
        assert!(
            matches!(result,Err(ArchiveError::Unsupported(ref why)) if why.contains(reason)),
            "{:?}",
            result.err()
        );
    }
}

#[test]
fn a_small_dictionary_does_not_exempt_the_decoded_table_from_the_memory_limit() {
    use std::io::Write;
    let mut bytes = example!("plain-table.bin").to_vec();
    let first = position(&bytes, b"Inno Setup Setup Data") + 64;
    let second = first + 9 + number(&bytes, first + 4);
    let mut table = bytes[first + 13..second - 8].to_vec();
    table.extend(1u32.to_le_bytes());
    table.extend(524288u32.to_le_bytes());
    table.resize(table.len() + 524288, 0);
    table.extend(0u32.to_le_bytes());
    let mut options = lzma_rust2::LzmaOptions::with_preset(1);
    options.dict_size = 4096;
    let mut stream = Vec::new();
    let mut encoder = lzma_rust2::LzmaWriter::new(&mut stream, &options, true, true, None).unwrap();
    encoder.write_all(&table).unwrap();
    encoder.finish().unwrap();
    stream.drain(5..13);
    assert!(stream.len() < 4096);
    let mut fields = ((stream.len() + 4) as u32).to_le_bytes().to_vec();
    fields.push(1);
    let mut frame = crc32fast::hash(&fields).to_le_bytes().to_vec();
    frame.extend(fields);
    frame.extend(crc32fast::hash(&stream).to_le_bytes());
    frame.extend(stream);
    bytes.splice(first..second, frame);
    let loader = position(&bytes, b"rDlPtS");
    let size = (bytes.len() as u32).to_le_bytes();
    bytes[loader + 16..loader + 20].copy_from_slice(&size);
    bytes[loader + 20..loader + 24].copy_from_slice(&size);
    let check = crc32fast::hash(&bytes[loader..loader + 40]);
    bytes[loader + 40..loader + 44].copy_from_slice(&check.to_le_bytes());
    let file = TempArchive::new(&bytes);
    assert_eq!(read(&file, &Default::default()).unwrap().entries.len(), 3);
    let result = read(
        &file,
        &ArchiveLimits {
            decoder_memory: DecoderMemory::Allowed(256 * 1024),
            ..Default::default()
        },
    );
    assert!(
        matches!(result,Err(ArchiveError::MemoryNeeded{needed,..}) if needed>256*1024),
        "{:?}",
        result.err()
    );
}

#[test]
fn duplicate_names_still_point_to_two_independent_files() {
    let data = modify_table(|table| {
        let first = wide(r"{app}\Guides\First.txt");
        let other = wide(r"{app}\Guides\Second.txt");
        let at = position(table, &other);
        assert_eq!(other.len(), first.len() + 2);
        // Keep the frame length by extending the application string.
        let len = number(table, 0);
        table.copy_within(4 + len..at, 6 + len);
        table[..4].copy_from_slice(&((len + 2) as u32).to_le_bytes());
        table[4 + len..6 + len].copy_from_slice(&wide("2"));
        table[at - 2..at + 2].copy_from_slice(&(first.len() as u32).to_le_bytes());
        table[at + 2..at + other.len()].copy_from_slice(&first);
    });
    let file = TempArchive::new(&data);
    let doc = read(&file, &Default::default()).unwrap();
    let same = doc
        .entries
        .iter()
        .filter(|e| e.name.display == "Guides/First.txt")
        .collect::<Vec<_>>();
    assert_eq!(same.len(), 2);
    assert_ne!(same[0].id, same[1].id);
    let preview = |entry: &ArchiveEntry| {
        preview_entry(
            &doc,
            entry.id,
            &Default::default(),
            &CancellationToken::new(),
        )
        .unwrap()
        .bytes
    };
    assert_eq!(preview(same[1]), b"Field notes on paper.\n".repeat(80));
    assert_eq!(preview(same[0]), b"Light and shade\n".repeat(90));
}

#[test]
fn unsupported_compression_protection_and_actions_remain_distinct() {
    for (field, flag, reason) in [
        (148, 127, "compression"),
        (162, 4, "password"),
        (165, 16, "encrypted"),
        (40, 1, "sections"),
    ] {
        let data = modify_table(|table| {
            let mut base = 0;
            for _ in 0..34 {
                base += 4 + number(table, base);
            }
            table[base + field] |= flag;
        });
        let file = TempArchive::new(&data);
        let result = read(&file, &Default::default());
        assert!(
            matches!(result,Err(ArchiveError::Unsupported(ref why)) if why.contains(reason)),
            "{:?}",
            result.err()
        );
    }
}
