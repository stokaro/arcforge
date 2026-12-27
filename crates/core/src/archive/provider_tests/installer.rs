//! Independent msitools databases containing only synthetic text.
use super::*;

const EMBEDDED: &[u8] = include_bytes!("../../../../../tests/fixtures/compound/embedded.msi");
const EXTERNAL: &[u8] = include_bytes!("../../../../../tests/fixtures/compound/external.msi");
const LOOSE: &[u8] = include_bytes!("../../../../../tests/fixtures/compound/loose.msi");
const MODULE: &[u8] = include_bytes!("../../../../../tests/fixtures/compound/module.msm");
const CAB: &[u8] = include_bytes!("../../../../../tests/fixtures/compound/notes.cab");
const GUIDE: &str = "Files/Field Notes/Docs/Guide.txt";
const NOTES: &str = "Files/Field Notes/Read me.txt";

fn id(doc: &ArchiveSnapshot, path: &str) -> EntryId {
    doc.entries
        .iter()
        .find(|e| e.name.display == path)
        .unwrap_or_else(|| panic!("missing {path}: {:?}", doc.warnings))
        .id
}

fn read(doc: &ArchiveSnapshot, path: &str) -> Result<Vec<u8>, ArchiveError> {
    Ok(preview_entry(
        doc,
        id(doc, path),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )?
    .bytes)
}

fn with_policy(
    file: &TempArchive,
    sidecars: &SidecarPolicy,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let cancel = CancellationToken::new();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.sidecars = Some(sidecars);
    builtin_registry().open_request(&file.path, &request)
}

#[test]
fn installer_files_follow_the_directory_component_file_and_media_tables() {
    for data in [EMBEDDED, EXTERNAL, MODULE] {
        let file = TempArchive::new(data);
        if data == EXTERNAL {
            fs::write(file.directory.join("notes.cab"), CAB).unwrap();
        }
        let doc = file.open();
        assert_eq!(doc.capabilities().format.id, "msi");
        assert!(!doc.capabilities().format.write);
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        for (path, expected) in [
            (GUIDE, b"The second file.\n".as_slice()),
            (NOTES, b"Read me.\n".as_slice()),
        ] {
            assert_eq!(read(&doc, path).unwrap(), expected);
        }
        let folder = file.directory.join("extracted");
        let report = extract_archive(
            &doc,
            &ExtractionSelection::Entries(vec![id(&doc, "Files/")]),
            &folder,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
        assert_eq!(report.files_written, 2);
        assert_eq!(fs::read(folder.join(GUIDE)).unwrap(), b"The second file.\n");
        assert_eq!(fs::read(folder.join(NOTES)).unwrap(), b"Read me.\n");
        assert!(!folder.join("Raw storage").exists());
        assert_eq!(fs::read(&file.path).unwrap(), data);
    }
}

/// The first number of the string pool is the code page of the strings.
#[test]
fn the_strings_of_a_database_are_read_in_its_code_page() {
    let pool = [0, 0, 0, 0, 5, 0, 6, 0, 6, 0, 1, 0];
    let in_page = |page: u32, name: &[u8; 11]| {
        let mut data = EMBEDDED.to_vec();
        let find = |bytes: &[u8]| {
            let mut found = EMBEDDED.windows(bytes.len()).enumerate();
            found.find(|(_, at)| *at == bytes).unwrap().0
        };
        let (page_at, name_at) = (find(&pool), find(b"Read me.txt"));
        data[page_at..page_at + 4].copy_from_slice(&page.to_le_bytes());
        data[name_at..name_at + 11].copy_from_slice(name);
        let file = TempArchive::new(&data);
        let doc = file.open();
        (file, doc)
    };
    for (page, name, shown) in [
        (0, b"Lire \xe9t.txt", "Lire ét.txt"),
        (1250, b"\xc8ti mne.txt", "Čti mne.txt"),
        (1253, b"\xc4\xe9\xdc\xe2\xe1\xf3\xe5.txt", "Διάβασε.txt"),
        (874, b"\xcd\xe8\xd2\xb9\xa9\xd1\xb9.txt", "อ่านฉัน.txt"),
    ] {
        let (_file, doc) = in_page(page, name);
        assert!(doc.warnings.is_empty(), "{page}: {:?}", doc.warnings);
        let path = format!("Files/Field Notes/{shown}");
        assert_eq!(read(&doc, &path).unwrap(), b"Read me.\n");
    }
    let (_file, doc) = in_page(855, b"Read me.txt");
    assert!(
        doc.warnings
            .iter()
            .any(|warning| warning.contains("string code page 855")),
        "{:?}",
        doc.warnings
    );
}

#[test]
fn installer_source_names_the_exact_file_or_table_in_the_inspector() {
    let source = TempArchive::new(EMBEDDED);
    let doc = source.open();
    for (path, expected) in [
        (GUIDE, "File.Guide"),
        (NOTES, "File.ReadMe"),
        ("Tables/CustomAction.json", "Synthetic JSON · CustomAction"),
    ] {
        let facts = doc.session.metadata_properties(Some(id(&doc, path)));
        let source = facts
            .format_details
            .iter()
            .find(|f| f.label == "Installer source")
            .unwrap();
        assert_eq!(source.value, expected);
    }
}

#[test]
fn table_views_are_identified_and_raw_cabinet_streams_remain_byte_exact() {
    let source = TempArchive::new(EMBEDDED);
    let doc = source.open();
    for (name, value) in [
        ("Registry", "Fixture data"),
        ("ServiceInstall", "SampleName"),
        ("Environment", "=FIELD_NOTES"),
        ("Shortcut", "[#Guide]"),
        ("CustomAction", "ExampleOnly"),
    ] {
        let data = read(&doc, &format!("Tables/{name}.json")).unwrap();
        let table: serde_json::Value = serde_json::from_slice(&data).unwrap();
        assert_eq!(table["source_table"], name);
        assert_eq!(table["synthetic"], true);
        assert!(table["rows"].to_string().contains(value), "{table}");
    }
    let stream = doc.entries.iter().find(|e| {
        e.name.display.starts_with("Raw storage/")
            && e.size == CAB.len() as u64
            && read(&doc, &e.name.display).is_ok_and(|bytes| bytes == CAB)
    });
    assert!(stream.is_some());
    assert_eq!(fs::read_dir(&source.directory).unwrap().count(), 1);
}

#[test]
fn loose_payload_needs_consent_and_the_long_target_name_survives() {
    let source = TempArchive::new(LOOSE);
    let sibling = source.directory.join("Read me.txt");
    fs::write(&sibling, b"unrelated").unwrap();
    let doc = source.open();
    assert!(read(&doc, "Files/Read me.txt").is_err());
    let chosen = source.directory.join("chosen-data");
    fs::write(&chosen, b"Read me.\n").unwrap();
    let mut policy = SidecarPolicy::siblings_of(&source.path);
    policy.approve(
        &SidecarReference::Stored("Read me.txt".into()),
        chosen.clone(),
    );
    let doc = with_policy(&source, &policy).unwrap();
    assert_eq!(read(&doc, "Files/Read me.txt").unwrap(), b"Read me.\n");
    fs::rename(&chosen, source.directory.join("original")).unwrap();
    fs::write(&chosen, b"new data!").unwrap();
    assert!(matches!(
        read(&doc, "Files/Read me.txt"),
        Err(ArchiveError::SourceChanged)
    ));
}

#[test]
fn missing_or_replaced_cabinets_never_supply_silent_empty_files() {
    let file = TempArchive::new(EXTERNAL);
    let cab = file.directory.join("notes.cab");
    let missing = file.open();
    assert!(
        missing.warnings.join(" ").contains("notes.cab"),
        "{:?}",
        missing.warnings
    );
    assert!(read(&missing, NOTES).is_err());
    assert!(
        missing
            .entries
            .iter()
            .any(|e| e.name.display.starts_with("Raw storage/") && !e.is_directory)
    );
    fs::write(&cab, CAB).unwrap();
    let denied = with_policy(&file, &SidecarPolicy::none()).unwrap();
    assert!(read(&denied, GUIDE).is_err());
    let available = file.open();
    assert_ne!(available.metadata_revision, missing.metadata_revision);
    assert_eq!(read(&available, GUIDE).unwrap(), b"The second file.\n");
    fs::rename(&cab, file.directory.join("old.cab")).unwrap();
    fs::write(&cab, CAB).unwrap();
    assert!(matches!(
        read(&available, GUIDE),
        Err(ArchiveError::SourceChanged)
    ));
}

/// The disk is fine when a cabinet is missing, and nothing says that the installer is
/// damaged.
#[test]
fn a_test_names_the_file_that_is_missing_beside_an_installer() {
    for (bytes, name, data) in [
        (EXTERNAL, "notes.cab", CAB),
        (LOOSE, "Read me.txt", &b"Read me.\n"[..]),
    ] {
        let file = TempArchive::new(bytes);
        let test = |doc: &ArchiveSnapshot| {
            test_archive(
                doc,
                &Default::default(),
                IntegrityMode::Test,
                &StreamLimits::user_started(),
                &CancellationToken::new(),
                &mut |_| {},
            )
            .unwrap()
        };
        let report = test(&file.open());
        assert_eq!((report.damaged, report.unreadable()), (0, 0), "{report:?}");
        assert_eq!(report.outcome, TestOutcome::Unverified);
        let files = report.missing_files();
        assert_eq!(files, [(name, std::ffi::OsStr::new(name))]);
        let missing = report
            .problems()
            .find(|entry| matches!(entry.verdict, EntryVerdict::MissingFile { .. }))
            .unwrap();
        assert!(
            missing.verdict.reason().unwrap().contains(name),
            "{missing:?}"
        );

        let chosen = file.directory.join("chosen-data");
        fs::write(&chosen, data).unwrap();
        let mut policy = SidecarPolicy::siblings_of(&file.path);
        policy.approve(&SidecarReference::Stored(name.into()), chosen);
        policy.approve(
            &SidecarReference::Derived("other.cab".into()),
            file.path.clone(),
        );
        let chosen = with_policy(&file, &policy).unwrap();
        let report = test(&chosen);
        assert_eq!(report.damaged, 0, "{report:?}");
        assert!(report.missing_files().is_empty());
        // The chosen file supplies the bytes. Compound storage does not
        // authenticate them, so a successful read alone remains unverified.
        let path = if bytes == EXTERNAL {
            NOTES
        } else {
            "Files/Read me.txt"
        };
        assert_eq!(read(&chosen, path).unwrap(), b"Read me.\n");
        let found = report
            .entries
            .iter()
            .find(|entry| entry.name == path)
            .unwrap();
        assert!(
            matches!(&found.verdict, EntryVerdict::Unsupported { reason }
            if reason.contains("nothing in the archive checks")),
            "{found:?}"
        );
        assert_eq!(policy.unused(), ["other.cab"], "nobody asked for it");
    }
}

#[test]
fn installer_payloads_obey_stream_output_limits_and_check_their_source() {
    let file = TempArchive::new(EMBEDDED);
    let doc = file.open();
    let entry = id(&doc, GUIDE);
    let limits = ArchiveLimits {
        max_preview_bytes: 16,
        ..Default::default()
    };
    assert!(matches!(
        preview_entry(&doc, entry, &limits, &CancellationToken::new()),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let stopped = CancellationToken::new();
    stopped.cancel();
    assert!(matches!(
        preview_entry(&doc, entry, &ArchiveLimits::default(), &stopped),
        Err(ArchiveError::Cancelled)
    ));
    fs::rename(&file.path, file.directory.join("old")).unwrap();
    fs::write(&file.path, EMBEDDED).unwrap();
    assert!(matches!(
        read(&doc, GUIDE),
        Err(ArchiveError::SourceChanged)
    ));
}

#[test]
fn raw_table_names_are_legible_and_the_encoded_bytes_are_preserved() {
    let source = TempArchive::new(MODULE);
    let doc = source.open();
    let file_table = read(&doc, "Raw storage/!File").unwrap();
    // Independently located with 7-Zip's compound reader.
    assert_eq!(file_table, &MODULE[2048..2088]);
    assert_eq!(read(&doc, "Raw storage/MergeModule.CABinet").unwrap(), CAB);
    assert!(
        read(&doc, "Raw storage/[5]SummaryInformation")
            .unwrap()
            .len()
            > 28
    );
}

fn raw_only(bytes: &[u8], reason: &str) {
    let source = TempArchive::new(bytes);
    let doc = source.open();
    assert!(
        doc.warnings.join(" ").contains(reason),
        "{:?}",
        doc.warnings
    );
    assert!(
        doc.entries
            .iter()
            .all(|e| e.name.display.starts_with("Raw storage")),
        "{:?}",
        doc.warnings
    );
    assert!(!doc.entries.is_empty());
}

#[test]
fn malformed_database_references_and_unknown_code_pages_keep_only_raw_streams() {
    // The msitools module uses two-byte, column-major references.
    let mut broken = MODULE.to_vec();
    assert_eq!(broken[2052], 16);
    broken[2052] = 18;
    raw_only(&broken, "missing Component");
    let mut encoding = MODULE.to_vec();
    assert_eq!(&encoding[896..900], &[0; 4]);
    encoding[896..900].copy_from_slice(&12345u32.to_le_bytes());
    raw_only(&encoding, "code page 12345");
    let mut looped = MODULE.to_vec();
    assert_eq!(looped[1734], 5);
    looped[1734] = 4;
    raw_only(&looped, "cycle");
}

#[test]
fn duplicate_logical_file_names_do_not_hide_an_installer_payload() {
    let mut duplicate = MODULE.to_vec();
    assert_eq!(&duplicate[2052..2060], &[16, 0, 19, 0, 29, 0, 30, 0]);
    duplicate[2054] = 16;
    duplicate[2058] = 29;
    let source = TempArchive::new(&duplicate);
    let doc = source.open();
    let both: Vec<_> = doc
        .entries
        .iter()
        .filter(|e| e.name.display == NOTES)
        .collect();
    assert_eq!(both.len(), 2);
    assert_ne!(both[0].id, both[1].id);
    for (entry, expected) in both
        .iter()
        .zip([b"Read me.\n".as_slice(), b"The second file.\n"])
    {
        assert!(entry.warnings.iter().any(|w| w.contains("entry")));
        assert_eq!(
            preview_entry(
                &doc,
                entry.id,
                &ArchiveLimits::default(),
                &CancellationToken::new()
            )
            .unwrap()
            .bytes,
            expected
        );
    }
    let folder = source.directory.join("out");
    let report = extract_archive(
        &doc,
        &ExtractionSelection::Entries(vec![id(&doc, "Files/")]),
        &folder,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let [changed] = &report.changed_names[..] else {
        panic!("{report:?}");
    };
    assert_eq!(
        (changed.entry_id, &*changed.path),
        (Some(both[1].id), NOTES)
    );
    assert_eq!(fs::read(folder.join(NOTES)).unwrap(), b"Read me.\n");
    assert_eq!(
        fs::read(folder.join(&changed.written)).unwrap(),
        b"The second file.\n"
    );
}

#[test]
fn rejected_external_inputs_do_not_pin_the_raw_installer() {
    for (bytes, name) in [(EXTERNAL, "notes.cab"), (LOOSE, "Read me.txt")] {
        let file = TempArchive::new(bytes);
        let sibling = file.directory.join(name);
        fs::write(&sibling, b"wrong").unwrap();
        let mut policy = SidecarPolicy::siblings_of(&file.path);
        policy.approve(&SidecarReference::Stored(name.into()), sibling.clone());
        let doc = with_policy(&file, &policy).unwrap();
        assert!(!doc.warnings.is_empty());
        fs::remove_file(sibling).unwrap();
        assert!(!read(&doc, "Raw storage/!File").unwrap().is_empty());
        assert_eq!(doc.source_files().len(), 1);
    }
}

#[test]
fn cabinet_checksum_coverage_participates_in_the_revision() {
    let source = TempArchive::new(EXTERNAL);
    let sibling = source.directory.join("notes.cab");
    fs::write(&sibling, CAB).unwrap();
    let revision = source.open().metadata_revision;
    let mut changed = CAB.to_vec();
    assert_ne!(&changed[89..93], &[0; 4]);
    changed[89..93].fill(0);
    fs::write(sibling, changed).unwrap();
    let doc = source.open();
    assert_eq!(read(&doc, GUIDE).unwrap(), b"The second file.\n");
    assert_ne!(revision, doc.metadata_revision);
}

#[test]
fn cabinet_input_limits_count_the_entire_needed_block() {
    const STORED: &[u8] = include_bytes!("../../../../../tests/fixtures/compound/stored.cab");
    for (bytes, n) in [(CAB, 29), (STORED, 26)] {
        let source = TempArchive::new(EXTERNAL);
        fs::write(source.directory.join("notes.cab"), bytes).unwrap();
        let doc = source.open();
        let entry = id(&doc, GUIDE);
        for (read, packed) in [(n - 1, n), (n, n - 1), (n, n)] {
            let limits = ArchiveLimits {
                max_read_bytes: read,
                max_preview_compressed_bytes: packed,
                ..ArchiveLimits::default()
            };
            let allowed = read.min(packed) == n;
            assert_eq!(doc.session.preview_within(entry, &limits), allowed);
            let result = preview_entry(&doc, entry, &limits, &CancellationToken::new());
            if allowed {
                assert_eq!(result.unwrap().bytes, b"The second file.\n");
            } else {
                assert!(matches!(result, Err(ArchiveError::LimitExceeded(_))));
            }
        }
    }
}

#[test]
fn source_length_includes_accepted_media_once() {
    let file = TempArchive::new(EXTERNAL);
    fs::write(file.directory.join("notes.cab"), CAB).unwrap();
    let doc = file.open();
    assert_eq!(
        doc.session.source_length(),
        Some((EXTERNAL.len() + CAB.len()) as u64)
    );
}

#[test]
fn a_broken_installation_database_is_damaged_even_when_its_raw_streams_read() {
    for (offset, value, outcome) in [
        (2052, 18, TestOutcome::Damaged),
        (1734, 4, TestOutcome::Damaged),
        (896, 0x39, TestOutcome::Unverified),
    ] {
        let mut bytes = MODULE.to_vec();
        bytes[offset] = value;
        if offset == 896 {
            bytes[897] = 0x30;
        }
        let source = TempArchive::new(&bytes);
        let doc = source.open();
        assert!(!read(&doc, "Raw storage/!File").unwrap().is_empty());
        let report = test_archive(
            &doc,
            &BTreeSet::new(),
            IntegrityMode::Sha256,
            &StreamLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.outcome, outcome);
    }
}

#[test]
fn an_external_cabinet_name_must_not_select_a_parent_path() {
    let mut outside = EXTERNAL.to_vec();
    assert_eq!(&outside[569..578], b"notes.cab");
    outside[569..578].copy_from_slice(b"../xx.cab");
    raw_only(&outside, "raw compound");
}

#[test]
fn installer_preflight_counts_shared_blocks_once_and_recharges_rewinds() {
    const STORED: &[u8] = include_bytes!("../../../../../tests/fixtures/compound/stored.cab");
    for (bytes, packed) in [(CAB, 29), (STORED, 26)] {
        let source = TempArchive::new(EXTERNAL);
        fs::write(source.directory.join("notes.cab"), bytes).unwrap();
        let doc = source.open();
        let (first, second) = (id(&doc, NOTES), id(&doc, GUIDE));
        let token = CancellationToken::new();
        let limits = StreamLimits {
            max_read_bytes: packed,
            max_total_bytes: 26,
            ..Default::default()
        };
        let mut reader = begin_stream(&doc, &limits, &token).unwrap();
        reader
            .preflight_entries(&mut [first, second].into_iter())
            .unwrap();
        assert_eq!(reader.totals().bytes_read, 0);
        let mut output = Vec::new();
        reader.copy_entry(first, &mut output, &mut |_| {}).unwrap();
        reader.preflight_entries(&mut [second].into_iter()).unwrap();
        reader.copy_entry(second, &mut output, &mut |_| {}).unwrap();
        let totals = reader.finish().unwrap();
        assert_eq!(output, b"Read me.\nThe second file.\n");
        assert_eq!(
            (
                totals.bytes_written,
                totals.bytes_discarded,
                totals.bytes_read
            ),
            (26, 0, packed)
        );

        let limits = StreamLimits {
            max_read_bytes: packed * 2 - 1,
            ..Default::default()
        };
        let mut reader = begin_stream(&doc, &limits, &token).unwrap();
        assert!(matches!(
            reader.preflight_entries(&mut [second, first].into_iter()),
            Err(ArchiveError::LimitExceeded(_))
        ));
        assert_eq!(reader.totals().bytes_read, 0);
        assert!(matches!(
            reader.finish(),
            Err(ArchiveError::LimitExceeded(_))
        ));
    }
}

#[test]
fn a_stored_cabinet_range_does_not_spend_the_solid_decode_budget() {
    let source = TempArchive::new(EXTERNAL);
    fs::write(
        source.directory.join("notes.cab"),
        include_bytes!("../../../../../tests/fixtures/compound/stored.cab"),
    )
    .unwrap();
    let doc = source.open();
    let id = id(&doc, GUIDE);
    let limits = StreamLimits {
        max_total_bytes: 17,
        ..Default::default()
    };
    let token = CancellationToken::new();
    let mut reader = begin_stream(&doc, &limits, &token).unwrap();
    let mut output = Vec::new();
    reader.copy_entry(id, &mut output, &mut |_| {}).unwrap();
    let totals = reader.finish().unwrap();
    assert_eq!(output, b"The second file.\n");
    assert_eq!(
        (
            totals.bytes_written,
            totals.bytes_discarded,
            totals.bytes_read
        ),
        (17, 0, 26)
    );
}

#[test]
fn unselected_mszip_prefix_counts_before_placement() {
    let file = TempArchive::new(EMBEDDED);
    let doc = file.open();
    let token = CancellationToken::new();
    let id = id(&doc, GUIDE);
    let limits = StreamLimits {
        max_total_bytes: 25,
        ..Default::default()
    };
    let mut reader = begin_stream(&doc, &limits, &token).unwrap();
    assert!(matches!(
        reader.preflight_entries(&mut [id].into_iter()),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert_eq!(reader.totals().bytes_read, 0);
    let mut reader = begin_stream(&doc, &limits, &token).unwrap();
    assert!(matches!(
        reader.copy_entry(id, &mut std::io::sink(), &mut |_| {}),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert_eq!(reader.totals().bytes_written, 0);
}

/// A package reads its members from a Quantum folder in its external
/// cabinet, as cabextract, 7-Zip and expand.exe read them.
#[test]
fn installer_files_read_from_a_quantum_cabinet() {
    const CORPUS: &str = include_str!("../../../../../tests/fixtures/cab-quantum-corpus.txt");
    let hex = CORPUS
        .lines()
        .find_map(|line| line.strip_prefix("quantum-notes.cab "))
        .expect("the Quantum notes cabinet");
    let cabinet: Vec<u8> = (0..hex.len() / 2)
        .map(|at| u8::from_str_radix(&hex[at * 2..at * 2 + 2], 16).unwrap())
        .collect();
    let file = TempArchive::new(EXTERNAL);
    fs::write(file.directory.join("notes.cab"), &cabinet).unwrap();
    let doc = file.open();
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    assert_eq!(read(&doc, GUIDE).unwrap(), b"The second file.\n");
    assert_eq!(read(&doc, NOTES).unwrap(), b"Read me.\n");
    let folder = file.directory.join("extracted");
    let report = extract_archive(
        &doc,
        &ExtractionSelection::Entries(vec![id(&doc, "Files/")]),
        &folder,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed, "{report:?}");
    assert_eq!(fs::read(folder.join(GUIDE)).unwrap(), b"The second file.\n");
    assert_eq!(fs::read(folder.join(NOTES)).unwrap(), b"Read me.\n");
}
