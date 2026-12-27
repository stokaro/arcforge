//! Independent, byte-controlled local/central filename evidence regressions.
//!
//! Fixtures use the parent module's record builder, never a ZIP writer. These
//! tests exercise the public open/interpret/plan/preview/extract/save boundaries.

use super::*;

fn local_unicode_entry(raw: &[u8], display: &str, payload: &[u8]) -> EntryFixture {
    let mut entry = EntryFixture::stored(raw, payload);
    entry.local_extra = Some(unicode_path(raw, display));
    entry
}

fn conflicting_entry() -> EntryFixture {
    let mut entry = local_unicode_entry(b"legacy.txt", "Local name.txt", b"chosen payload");
    entry.extra = unicode_path(&entry.name, "Central name.txt");
    entry
}

fn select_candidate(
    snapshot: &ArchiveSnapshot,
    id: EntryId,
    candidate: NameCandidateId,
) -> ArchiveSnapshot {
    let mut policy = snapshot.policy.clone();
    policy.entries.insert(
        id,
        FilenameChoice {
            representation: Some(candidate),
            ..FilenameChoice::default()
        },
    );
    reinterpret(snapshot, &policy, &CancellationToken::new()).unwrap()
}

fn plan_all(snapshot: &ArchiveSnapshot) -> Result<ExtractionPlan, ArchiveError> {
    plan_extraction(
        snapshot,
        &ExtractionSelection::All,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
    )
}

fn extract_all(
    snapshot: &ArchiveSnapshot,
    destination: &Path,
) -> Result<ExtractionReport, ArchiveError> {
    extract_archive(
        snapshot,
        &ExtractionSelection::All,
        destination,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

fn assert_rejected_before_output(snapshot: &ArchiveSnapshot, file: &TempArchive) {
    let destination = file.directory.join("output");
    assert!(
        plan_all(snapshot).is_err(),
        "invalid selection must not produce a plan"
    );
    let result = extract_all(snapshot, &destination);
    assert!(
        result.is_err(),
        "failure must occur before destination creation: {result:?}"
    );
    assert!(!destination.exists(), "preflight failure created output");
}

/// An entry with two names is written under the one of the central directory,
/// and the report says so. When names must stay as they are, it is refused
/// before any output (#1156).
fn assert_named_by_the_central_directory(snapshot: &ArchiveSnapshot, file: &TempArchive, id: u64) {
    let strict = file.directory.join("strict");
    let options = ExtractionOptions {
        names: NameChoice::Stop,
        ..ExtractionOptions::default()
    };
    let refused = extract_archive_with(
        snapshot,
        &ExtractionSelection::All,
        &strict,
        &options,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    );
    assert_eq!(
        refused.unwrap_err(),
        ArchiveError::FilenameEncodingRequired(vec![id])
    );
    assert!(!strict.exists(), "preflight failure created output");

    let output = file.directory.join("named");
    let report = extract_all(snapshot, &output).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    let guessed = &report.guessed_names;
    assert_eq!(guessed.len(), 1);
    assert_eq!((guessed[0].entry_id, guessed[0].two_names), (id, true));
    let shown = &snapshot.entry(id).unwrap().name.display;
    assert_eq!(&guessed[0].path, shown);
    assert!(output.join(shown).is_file());
    let files = fs::read_dir(&output).unwrap().count();
    assert_eq!(files, snapshot.entries.len());
    fs::remove_dir_all(&output).unwrap();
}

#[test]
fn local_only_unicode_is_resolved_before_planning_and_placement() {
    let entry = local_unicode_entry(b"legacy.txt", "folder/имя.txt", b"payload");
    let fixture = zip_fixture(std::slice::from_ref(&entry), b"unchanged comment");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.entries[0].name.state, NameState::Resolved);
    assert_eq!(snapshot.entries[0].name.display, "folder/имя.txt");
    assert_eq!(snapshot.entries[0].raw_name_hex, hex(&entry.name));
    assert_eq!(snapshot.entries[0].raw_local_name_hex, hex(&entry.name));
    assert_eq!(
        snapshot.entries[0].raw_local_extra_hex,
        hex(entry.local_extra.as_ref().unwrap())
    );
    let plan = plan_all(&snapshot).unwrap();
    assert_eq!(plan.entries[0].path, "folder/имя.txt");
    assert_eq!(plan.entries[0].entry_id, 0);
    assert_eq!(preview(&snapshot, 0).bytes, b"payload");
    let output = file.directory.join("output");
    let report = extract_all(&snapshot, &output).unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(fs::read(output.join("folder/имя.txt")).unwrap(), b"payload");
    assert!(!output.join("legacy.txt").exists());
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn central_local_unicode_conflict_takes_the_central_name_and_says_so() {
    let fixture = zip_fixture(&[conflicting_entry()], b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.entries[0].name.state, NameState::Conflict);
    assert!(snapshot.entries[0].name.selected_candidate.is_none());
    for (id, display) in [
        (NameCandidateId::CentralUnicode(0), "Central name.txt"),
        (NameCandidateId::LocalUnicode(0), "Local name.txt"),
    ] {
        assert!(
            snapshot.entries[0]
                .name
                .candidates
                .iter()
                .any(|candidate| { candidate.id == id && candidate.display == display })
        );
    }
    assert_eq!(snapshot.entries[0].name.display, "Central name.txt");
    assert_named_by_the_central_directory(&snapshot, &file, 0);
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn local_unicode_collisions_are_checked_before_placement() {
    let fixture = zip_fixture(
        &[
            local_unicode_entry(b"first.txt", "same/имя.txt", b"first"),
            local_unicode_entry(b"second.txt", "same/имя.txt", b"second"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.entries.len(), 2);
    assert_eq!(
        snapshot.entries[0].name.display,
        snapshot.entries[1].name.display
    );
    let destination = file.directory.join("output");
    let refused = extract_archive_with(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionOptions {
            names: NameChoice::Stop,
            ..ExtractionOptions::default()
        },
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    );
    assert!(
        matches!(refused, Err(ArchiveError::PathCollision { .. })),
        "{refused:?}"
    );
    assert!(!destination.exists());
    let report = extract_all(&snapshot, &destination).unwrap();
    assert_eq!(report.changed_names[0].written, "same/имя (1).txt");
    let read = |name| fs::read(destination.join("same").join(name)).unwrap();
    assert_eq!(read("имя.txt"), b"first");
    assert_eq!(read("имя (1).txt"), b"second");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn local_unicode_traversal_is_rejected_before_placement() {
    let fixture = zip_fixture(
        &[local_unicode_entry(b"safe.txt", "../outside.txt", b"data")],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    assert_eq!(snapshot.entries[0].name.display, "../outside.txt");
    let plan = plan_all(&snapshot).unwrap();
    assert!(plan.entries.is_empty());
    assert_eq!(
        plan.skipped[0].reason,
        crate::archive::SkipReason::UnsafePath
    );
    let report = extract_all(&snapshot, &file.directory.join("output")).unwrap();
    assert_eq!((report.left_out(), report.files_written), (1, 0));
    assert!(!file.directory.join("outside.txt").exists());
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn invalid_local_unicode_metadata_is_diagnosed_without_overriding_valid_central_evidence() {
    let raw = b"legacy.txt";
    let valid = unicode_path(raw, "Local name.txt");
    let mut version = valid.clone();
    version[4] = 2;
    let mut crc = valid.clone();
    crc[5] ^= 1;
    let mut utf8 = valid.clone();
    utf8[9] = 0xff;
    // Complete TLV framing with a truncated Unicode Path payload.
    let truncated = vec![0x75, 0x70, 0x01, 0x00, 1];
    for extra in [version, crc, utf8, truncated] {
        let mut entry = EntryFixture::stored(raw, b"payload");
        entry.extra = unicode_path(raw, "Central name.txt");
        entry.local_extra = Some(extra.clone());
        let fixture = zip_fixture(&[entry], b"");
        let file = TempArchive::new(&fixture.bytes);
        let snapshot = file.open();
        let name = &snapshot.entries[0].name;
        assert_eq!(name.state, NameState::Resolved, "{name:?}");
        assert_eq!(name.display, "Central name.txt");
        assert!(
            !name.diagnostics.is_empty(),
            "invalid local metadata must be explained"
        );
        assert!(
            !name
                .candidates
                .iter()
                .any(|candidate| matches!(candidate.id, NameCandidateId::LocalUnicode(_)))
        );
        assert_eq!(snapshot.entries[0].raw_local_extra_hex, hex(&extra));
        assert_eq!(preview(&snapshot, 0).bytes, b"payload");
        assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    }
}

#[test]
fn retained_local_evidence_obeys_metadata_read_time_and_cancellation_limits() {
    let entry = local_unicode_entry(b"legacy.txt", "folder/имя.txt", b"payload");
    let fixture = zip_fixture(std::slice::from_ref(&entry), b"comment");
    let file = TempArchive::new(&fixture.bytes);
    let central_bytes = (fixture.eocd_offset - fixture.central_offset + b"comment".len()) as u64;
    let local_bytes = (30 + entry.name.len() + entry.local_extra.as_ref().unwrap().len()) as u64;
    let exact = ArchiveLimits {
        max_metadata_bytes: central_bytes + local_bytes,
        ..ArchiveLimits::default()
    };
    assert_eq!(
        open_with_limits(&file.path, &exact).unwrap().entries[0]
            .name
            .display,
        "folder/имя.txt"
    );
    for limits in [
        ArchiveLimits {
            max_metadata_bytes: central_bytes + local_bytes - 1,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            max_read_bytes: 1,
            ..ArchiveLimits::default()
        },
        ArchiveLimits {
            operation_timeout: Duration::ZERO,
            ..ArchiveLimits::default()
        },
    ] {
        assert!(matches!(
            open_with_limits(&file.path, &limits),
            Err(ArchiveError::LimitExceeded(_))
        ));
    }
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(
        open_archive(&file.path, &FilenamePolicy::default(), &exact, &cancel).unwrap_err(),
        ArchiveError::Cancelled
    );
    let snapshot = file.open();
    let output = file.directory.join("cancelled-output");
    assert_eq!(
        extract_archive(
            &snapshot,
            &ExtractionSelection::All,
            &output,
            &ExtractionLimits::default(),
            &cancel,
            &mut |_| {}
        )
        .unwrap_err(),
        ArchiveError::Cancelled
    );
    assert!(!output.exists());
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn local_name_and_extra_lengths_are_bounded_before_a_snapshot_is_returned() {
    for offset in [26, 28] {
        let mut fixture = zip_fixture(&[EntryFixture::stored(b"safe.txt", b"payload")], b"");
        fixture.bytes[offset..offset + 2].copy_from_slice(&u16::MAX.to_le_bytes());
        let file = TempArchive::new(&fixture.bytes);
        assert!(matches!(
            open_with_limits(&file.path, &ArchiveLimits::default()),
            Err(ArchiveError::InvalidArchive(_))
        ));
        assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);
        assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    }
}

#[test]
fn local_metadata_changes_with_same_central_size_and_timestamp_invalidate_operations() {
    let entry = local_unicode_entry(b"legacy.txt", "Local name.txt", b"payload");
    let fixture = zip_fixture(std::slice::from_ref(&entry), b"");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let original_modified = fs::metadata(&file.path).unwrap().modified().unwrap();
    let mut changed = fixture.bytes.clone();
    changed[30 + entry.name.len() + 9] = b'l';
    fs::write(&file.path, &changed).unwrap();
    File::options()
        .write(true)
        .open(&file.path)
        .unwrap()
        .set_times(FileTimes::new().set_modified(original_modified))
        .unwrap();
    assert_eq!(changed.len(), fixture.bytes.len());
    assert_eq!(
        &changed[fixture.central_offset..],
        &fixture.bytes[fixture.central_offset..]
    );
    assert_eq!(
        plan_all(&snapshot).unwrap_err(),
        ArchiveError::SourceChanged
    );
    let output = file.directory.join("output");
    assert_eq!(
        extract_all(&snapshot, &output).unwrap_err(),
        ArchiveError::SourceChanged
    );
    assert!(!output.exists());
    assert_eq!(
        preview_entry(
            &snapshot,
            0,
            &ArchiveLimits::default(),
            &CancellationToken::new()
        )
        .unwrap_err(),
        ArchiveError::SourceChanged
    );
    let reopened = file.open();
    assert_ne!(reopened.metadata_revision, snapshot.metadata_revision);
    assert_eq!(reopened.entries[0].name.display, "local name.txt");
    // Reinterpretation deliberately consumes retained immutable evidence. The
    // public operations above are responsible for checking the live source.
    let retained = reinterpret(
        &snapshot,
        &FilenamePolicy::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(retained.metadata_revision, snapshot.metadata_revision);
    assert_eq!(retained.entries[0].name.display, "Local name.txt");
    assert_eq!(fs::read(&file.path).unwrap(), changed);
}

#[test]
fn public_extraction_plan_rejects_replaced_source_identity_before_output() {
    let fixture = zip_fixture(
        &[local_unicode_entry(
            b"legacy.txt",
            "Local name.txt",
            b"payload",
        )],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let modified = fs::metadata(&file.path).unwrap().modified().unwrap();
    fs::rename(&file.path, file.directory.join("original.zip")).unwrap();
    fs::write(&file.path, &fixture.bytes).unwrap();
    File::options()
        .write(true)
        .open(&file.path)
        .unwrap()
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    assert_eq!(
        plan_all(&snapshot).unwrap_err(),
        ArchiveError::SourceChanged
    );
    let output = file.directory.join("output");
    assert_eq!(
        extract_all(&snapshot, &output).unwrap_err(),
        ArchiveError::SourceChanged
    );
    assert!(!output.exists());
    assert_eq!(
        fs::read(file.directory.join("original.zip")).unwrap(),
        fixture.bytes
    );
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn every_selected_local_name_is_preflighted_before_output_creation() {
    // The first entry is entirely valid. When names must stay as they are, a
    // late second-entry inconsistency of the name must still fail before even
    // the first output is created. One of the method, the time or the CRC-32
    // is damage of that file alone.
    for (field_offset, name) in [(8, false), (10, false), (14, false), (30, true)] {
        let mut fixture = zip_fixture(
            &[
                EntryFixture::stored(b"first.txt", b"first"),
                EntryFixture::stored(b"second.txt", b"second"),
            ],
            b"",
        );
        let second_local = fixture.data_offsets[0] + b"first".len();
        fixture.bytes[second_local + field_offset] ^= 1;
        let file = TempArchive::new(&fixture.bytes);
        let snapshot = file.open();
        assert_eq!(snapshot.entries.len(), 2);
        assert_eq!(preview(&snapshot, 0).bytes, b"first");
        if name {
            assert_eq!(snapshot.entries[1].name.display, "second.txt");
            assert_named_by_the_central_directory(&snapshot, &file, 1);
        } else {
            super::super::members::test_support::leaves_out(&snapshot, &[1]);
        }
        assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    }
}

#[test]
fn explicit_local_candidate_resolves_conflict_without_mutating_source_or_identity() {
    let fixture = zip_fixture(&[conflicting_entry()], b"source comment");
    let file = TempArchive::new(&fixture.bytes);
    let source = file.open();
    let selected = select_candidate(&source, 0, NameCandidateId::LocalUnicode(0));
    assert_eq!(selected.id, source.id);
    assert_eq!(selected.metadata_revision, source.metadata_revision);
    assert_eq!(selected.entries[0].id, source.entries[0].id);
    assert_eq!(selected.entries[0].name.state, NameState::Resolved);
    assert_eq!(selected.entries[0].name.display, "Local name.txt");
    assert_eq!(
        selected.entries[0].name.selected_candidate,
        Some(NameCandidateId::LocalUnicode(0))
    );
    assert_eq!(
        selected.entries[0].raw_name_hex,
        source.entries[0].raw_name_hex
    );
    assert_eq!(
        selected.entries[0].raw_local_name_hex,
        source.entries[0].raw_local_name_hex
    );
    assert_eq!(
        selected.entries[0].raw_extra_hex,
        source.entries[0].raw_extra_hex
    );
    assert_eq!(
        selected.entries[0].raw_local_extra_hex,
        source.entries[0].raw_local_extra_hex
    );
    assert_eq!(
        plan_all(&selected).unwrap().entries[0].path,
        "Local name.txt"
    );
    assert_eq!(preview(&selected, 0).bytes, b"chosen payload");
    let output = file.directory.join("output");
    assert_eq!(
        extract_all(&selected, &output).unwrap().status,
        ExtractionStatus::Completed
    );
    assert_eq!(
        fs::read(output.join("Local name.txt")).unwrap(),
        b"chosen payload"
    );
    assert!(!output.join("Central name.txt").exists());
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn raw_header_mismatch_takes_the_central_name_until_another_is_selected() {
    let mut entry = EntryFixture::stored(b"central.txt", b"payload");
    entry.local_name = Some(b"another.txt".to_vec());
    let fixture = zip_fixture(&[entry], b"");
    let file = TempArchive::new(&fixture.bytes);
    let source = file.open();
    assert_eq!(source.entries[0].name.state, NameState::Conflict);
    assert!(!source.entries[0].name.diagnostics.is_empty());
    for recovery in [false, true] {
        let policy = FilenamePolicy {
            archive: FilenameChoice {
                encoding: Some(FilenameEncoding::Cp437),
                recovery,
                representation: None,
            },
            ..FilenamePolicy::default()
        };
        let ordinary = reinterpret(&source, &policy, &CancellationToken::new()).unwrap();
        assert_eq!(ordinary.entries[0].name.state, NameState::Conflict);
        assert_eq!(ordinary.entries[0].name.display, "central.txt");
        assert_named_by_the_central_directory(&ordinary, &file, 0);
    }
    let selected = select_candidate(
        &source,
        0,
        NameCandidateId::LocalRaw(FilenameEncoding::Cp437),
    );
    assert_eq!(selected.entries[0].name.state, NameState::Resolved);
    assert_eq!(selected.entries[0].name.display, "another.txt");
    assert_eq!(plan_all(&selected).unwrap().entries[0].path, "another.txt");
    assert_eq!(preview(&selected, 0).bytes, b"payload");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn nonexistent_candidate_does_not_silently_fall_back_to_a_different_name() {
    let fixture = zip_fixture(&[conflicting_entry()], b"");
    let file = TempArchive::new(&fixture.bytes);
    let source = file.open();
    let invalid = select_candidate(&source, 0, NameCandidateId::LocalUnicode(u16::MAX));
    assert_ne!(invalid.entries[0].name.state, NameState::Resolved);
    assert!(invalid.entries[0].name.selected_candidate.is_none());
    assert!(!invalid.entries[0].name.diagnostics.is_empty());
    assert_rejected_before_output(&invalid, &file);
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn shift_jis_trailing_5c_is_decoded_before_portable_path_validation() {
    let raw = b"folder/\x95\x5c.txt"; // CP932/Shift JIS: 0x95 0x5c is 表, not a separator.
    let fixture = zip_fixture(&[EntryFixture::stored(raw, b"payload")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::ShiftJis),
            ..FilenameChoice::default()
        },
        ..FilenamePolicy::default()
    };
    let snapshot = open_archive(
        &file.path,
        &policy,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(snapshot.entries[0].name.display, "folder/表.txt");
    assert_eq!(
        plan_all(&snapshot).unwrap().entries[0].path,
        "folder/表.txt"
    );
    let output = file.directory.join("output");
    assert_eq!(
        extract_all(&snapshot, &output).unwrap().status,
        ExtractionStatus::Completed
    );
    assert_eq!(fs::read(output.join("folder/表.txt")).unwrap(), b"payload");
    assert_eq!(snapshot.entries[0].raw_name_hex, hex(raw));
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn valid_local_only_efs_declaration_is_available_before_preview_and_placement() {
    let name = "folder/имя.txt";
    let mut fixture = zip_fixture(&[EntryFixture::stored(name.as_bytes(), b"payload")], b"");
    fixture.bytes[6..8].copy_from_slice(&(1_u16 << 11).to_le_bytes());
    let file = TempArchive::new(&fixture.bytes);
    let source = file.open();
    assert_eq!(source.entries[0].flags, 0);
    assert_eq!(source.entries[0].local_flags, 1 << 11);
    assert_eq!(source.entries[0].name.state, NameState::Resolved);
    assert_eq!(source.entries[0].name.display, name);
    assert!(source.entries[0].name.candidates.iter().any(|candidate| candidate.id == NameCandidateId::LocalEfs && candidate.display == name));
    assert_eq!(plan_all(&source).unwrap().entries[0].path, name);
    assert_eq!(preview(&source, 0).bytes, b"payload");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn masked_local_or_central_filename_metadata_is_explicitly_unsupported() {
    for local in [true, false] {
        let mut fixture = zip_fixture(&[EntryFixture::stored(b"legacy.txt", b"payload")], b"");
        let offset = if local {
            6
        } else {
            fixture.central_headers[0] + 8
        };
        fixture.bytes[offset..offset + 2].copy_from_slice(&(1_u16 << 13).to_le_bytes());
        let file = TempArchive::new(&fixture.bytes);
        for recovery in [false, true] {
            let policy = FilenamePolicy {
                archive: FilenameChoice {
                    encoding: Some(FilenameEncoding::Cp437),
                    recovery,
                    representation: None,
                },
                ..FilenamePolicy::default()
            };
            assert!(matches!(
                open_archive(
                    &file.path,
                    &policy,
                    &ArchiveLimits::default(),
                    &CancellationToken::new()
                ),
                Err(ArchiveError::Unsupported(_))
            ));
        }
        assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);
        assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    }
}

#[cfg(unix)]
#[test]
fn sparse_zip64_local_unicode_evidence_requires_bounded_reads_not_a_whole_file_scan() {
    let mut fixture = zip64_fixture();
    let extra = unicode_path(b"zip64.txt", "folder/ZIP64-имя.txt");
    let extra_offset = 30 + b"zip64.txt".len();
    fixture
        .bytes
        .splice(extra_offset..extra_offset, extra.clone());
    fixture.bytes[28..30].copy_from_slice(&u16_len(&extra).to_le_bytes());
    fixture.central_offset += extra.len();
    fixture.eocd_offset += extra.len();
    let central_offset = (1_u64 << 32) + 128;
    let file = TempArchive::new(&fixture.bytes[..fixture.central_offset]);
    let mut tail = fixture.bytes[fixture.central_offset..].to_vec();
    let zip64_offset = fixture.eocd_offset - 20 - 56 - fixture.central_offset;
    tail[zip64_offset + 48..zip64_offset + 56].copy_from_slice(&central_offset.to_le_bytes());
    let locator_offset = zip64_offset + 56;
    tail[locator_offset + 8..locator_offset + 16]
        .copy_from_slice(&(central_offset + zip64_offset as u64).to_le_bytes());
    let length = central_offset + tail.len() as u64;
    let mut writer = OpenOptions::new().write(true).open(&file.path).unwrap();
    writer.set_len(length).unwrap();
    writer.seek(SeekFrom::Start(central_offset)).unwrap();
    writer.write_all(&tail).unwrap();
    drop(writer);
    let limits = ArchiveLimits {
        max_read_bytes: 1024 * 1024,
        ..ArchiveLimits::default()
    };
    let snapshot = open_with_limits(&file.path, &limits).unwrap();
    assert_eq!(snapshot.entries[0].name.display, "folder/ZIP64-имя.txt");
    assert_eq!(snapshot.entries[0].raw_local_extra_hex, hex(&extra));
    assert_eq!(
        preview_entry(&snapshot, 0, &limits, &CancellationToken::new())
            .unwrap()
            .bytes,
        b"small ZIP64 payload"
    );
    assert_eq!(fs::metadata(&file.path).unwrap().len(), length);
}

#[test]
fn save_remaps_explicit_name_choices_and_rename_replaces_them_with_utf8_headers() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"remove.txt", b"remove"),
            conflicting_entry(),
        ],
        b"archive comment",
    );
    let file = TempArchive::new(&fixture.bytes);
    let source = select_candidate(&file.open(), 1, NameCandidateId::LocalUnicode(0));
    let cancel = CancellationToken::new();
    let output = file.directory.join("removed.zip");
    let saved = save_zip_without_entries(
        &source,
        &BTreeSet::from([0]),
        &output,
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap();
    assert_eq!(saved.snapshot.entries.len(), 1);
    assert_eq!(saved.snapshot.entries[0].id, 0);
    assert_eq!(saved.snapshot.entries[0].name.display, "Local name.txt");
    assert_eq!(
        saved.snapshot.entries[0].name.selected_candidate,
        Some(NameCandidateId::LocalUnicode(0))
    );
    assert_eq!(
        saved.snapshot.policy.entries.get(&0),
        source.policy.entries.get(&1)
    );
    assert!(!saved.snapshot.policy.entries.contains_key(&1));
    assert_eq!(
        saved.snapshot.entries[0].raw_local_extra_hex,
        source.entries[1].raw_local_extra_hex
    );
    assert_eq!(
        saved.snapshot.entries[0].raw_extra_hex,
        source.entries[1].raw_extra_hex
    );
    assert_eq!(preview(&saved.snapshot, 0).bytes, b"chosen payload");
    let removed = BTreeSet::new();
    let renames = plan_zip_rename(
        &saved.snapshot,
        &removed,
        ZipRenameTarget::Entry(0),
        "новое.txt",
        &cancel,
    )
    .unwrap();
    let renamed = save_zip_edits(
        &saved.snapshot,
        ZipEdits {
            removed: &removed,
            renamed: &renames,
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
        },
        &file.directory.join("renamed.zip"),
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap();
    let entry = &renamed.snapshot.entries[0];
    assert_eq!(entry.name.display, "новое.txt");
    assert_eq!(entry.name.state, NameState::Resolved);
    assert!(entry.name.selected_candidate.is_none());
    assert!(!renamed.snapshot.policy.entries.contains_key(&0));
    assert_eq!(entry.raw_name_hex, hex("новое.txt".as_bytes()));
    assert_eq!(entry.raw_local_name_hex, entry.raw_name_hex);
    assert_ne!(entry.flags & (1 << 11), 0);
    assert_ne!(entry.local_flags & (1 << 11), 0);
    assert!(entry.raw_extra_hex.is_empty());
    assert!(entry.raw_local_extra_hex.is_empty());
    assert_eq!(preview(&renamed.snapshot, 0).bytes, b"chosen payload");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}
