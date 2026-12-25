//! File-only packages from research/installer-fixtures/nsis.py.
use super::*;

macro_rules! reference {
    ($file:literal) => {
        include_bytes!(concat!("../../../../../tests/fixtures/nsis/", $file)).as_slice()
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

fn bytes(doc: &ArchiveSnapshot, path: &str) -> Vec<u8> {
    let entry = doc
        .entries
        .iter()
        .find(|e| e.name.display == path)
        .unwrap_or_else(|| {
            panic!(
                "missing {path} in {:?}",
                doc.entries
                    .iter()
                    .map(|e| &e.name.display)
                    .collect::<Vec<_>>()
            )
        });
    preview_entry(
        doc,
        entry.id,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
    .bytes
}

const START: usize = include_bytes!("../../../../../tests/fixtures/object-views/program.bin").len();

#[test]
fn explicit_decoder_memory_and_cancel_from_open_progress_reach_the_worker() {
    let file = TempArchive::new(reference!("solid-lzma.bin"));
    let limits = ArchiveLimits {
        decoder_memory: DecoderMemory::Allowed(1024 * 1024),
        ..Default::default()
    };
    let result = read(&file, &limits);
    assert!(
        matches!(result, Err(ArchiveError::MemoryNeeded { .. })),
        "{:?}",
        result.as_ref().err()
    );
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let report = OpenProgressSink::new(move |progress| {
        if progress.phase == OpenPhase::Reading && progress.bytes > 0 {
            stop.cancel();
        }
    });
    let result = registry::builtin_registry().open_with_progress(
        &file.path,
        &Default::default(),
        &Default::default(),
        &cancel,
        None,
        &report,
    );
    assert!(matches!(result, Err(ArchiveError::Cancelled)));
}

#[test]
fn a_truncated_length_prefix_or_extra_compressed_byte_is_rejected_even_with_a_new_crc() {
    let original = reference!("zlib.bin");
    let mut bytes = original.to_vec();
    let n = bytes.len();
    let length = u32::from_le_bytes(bytes[START + 28..HEADER].try_into().unwrap());
    bytes.insert(HEADER + (length & 0x7fff_ffff) as usize, 0);
    bytes[START + 24..START + 28].copy_from_slice(&((n + 1 - START) as u32).to_le_bytes());
    bytes[START + 28..HEADER].copy_from_slice(&(length + 1).to_le_bytes());
    repair_crc(&mut bytes);
    assert!(matches!(
        read(&TempArchive::new(&bytes), &Default::default()),
        Err(ArchiveError::InvalidArchive(_))
    ));
}

#[test]
fn setup_memory_is_checked_again_before_preview_and_before_creating_an_output_folder() {
    let token = CancellationToken::new();
    let memory = DecoderMemory::Allowed(1024 * 1024);
    for source in [reference!("solid-lzma.bin"), reference!("lzma.bin")] {
        let file = TempArchive::new(source);
        let doc = read(&file, &Default::default()).unwrap();
        let id = doc
            .entries
            .iter()
            .find(|e| e.name.display == "Guides/Second.txt")
            .unwrap()
            .id;
        assert!(doc.preview_within(id, &Default::default()));
        assert!(!doc.preview_within(
            id,
            &ArchiveLimits {
                decoder_memory: memory,
                ..Default::default()
            }
        ));
        let limits = StreamLimits {
            decoder_memory: memory,
            ..Default::default()
        };
        let mut reader = begin_stream(&doc, &limits, &token).unwrap();
        assert!(matches!(
            reader.preflight_entries(&mut [id].into_iter()),
            Err(ArchiveError::MemoryNeeded { .. })
        ));
        let dest = file.directory.join("extracted");
        let result = extract_archive(
            &doc,
            &ExtractionSelection::All,
            &dest,
            &ExtractionLimits {
                stream: limits,
                ..Default::default()
            },
            &token,
            &mut |_| {},
        );
        assert!(
            matches!(result, Err(ArchiveError::MemoryNeeded { .. })),
            "{:?}",
            result.as_ref().err()
        );
        assert!(!dest.exists());
    }
}

const HEADER: usize = START + 32;
const FIRST_FILE: usize = HEADER + 2500 + 28;

fn repair_crc(data: &mut [u8]) {
    let end = data.len() - 4;
    let crc = crc32fast::hash(&data[512..end]);
    data[end..].copy_from_slice(&crc.to_le_bytes());
}

#[test]
fn files_match_the_originals_and_the_static_header_stays_separate() {
    for data in [
        reference!("stored.bin"),
        reference!("stored-32.bin"),
        reference!("zlib.bin"),
        reference!("solid-zlib.bin"),
        reference!("lzma.bin"),
        reference!("solid-lzma.bin"),
        reference!("signed-lzma.bin"),
        reference!("signed-stored-32.bin"),
    ] {
        let file = TempArchive::new(data);
        let doc = read(&file, &Default::default()).unwrap();
        assert_eq!(doc.capabilities().format.id, "nsis");
        assert!(!doc.capabilities().format.write);
        assert_eq!(doc.entries.len(), 4);
        let header = bytes(&doc, "Installer data/Header.bin");
        assert_eq!(header.len(), 4048);
        assert_eq!(&header[2500..2504], &11u32.to_le_bytes());
        assert_eq!(&header[2528..2532], &20u32.to_le_bytes());
        assert_eq!(
            bytes(&doc, "Guides/First.txt"),
            b"Paper and ink\n".repeat(90)
        );
        assert_eq!(
            bytes(&doc, "Guides/Second.txt"),
            b"Data from the second file.\n".repeat(80)
        );
        assert_eq!(
            bytes(&doc, "Read me.txt"),
            b"These are original test files.\n"
        );
        let out = file.directory.join("extracted");
        let done = extract_archive(
            &doc,
            &ExtractionSelection::All,
            &out,
            &Default::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(done.status, ExtractionStatus::Completed);
        for item in &doc.entries {
            assert_eq!(
                fs::read(out.join(&item.name.display)).unwrap(),
                bytes(&doc, &item.name.display)
            );
        }
        let again = read(&file, &Default::default()).unwrap();
        assert_eq!(doc.metadata_revision, again.metadata_revision);
        assert_eq!(fs::read(&file.path).unwrap(), data);
    }
}

#[test]
fn the_pe_view_is_still_available_and_a_stray_marker_is_not_an_installer() {
    let data = reference!("stored.bin");
    let file = TempArchive::new(data);
    let cancel = CancellationToken::new();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let limits = ArchiveLimits::default();
    let registry = registry::builtin_registry();
    let choices = registry.detect(&file.path, &budget, &limits).unwrap();
    assert_eq!(
        choices.interpretations[choices.default.unwrap()].id,
        format!("nsis@{START}")
    );
    let names = FilenamePolicy::default();
    let mut open = OpenRequest::new(&names, &limits, &budget);
    open.open_as = Some("pe@0");
    let outer = registry.open_request(&file.path, &open).unwrap();
    assert_eq!(bytes(&outer, "Resources/RCDATA/106/1033.bin"), b"Notes\n");
    let mut inert = data[..START].to_vec();
    inert.extend_from_slice(b"padding");
    inert.extend_from_slice(&data[START..]);
    assert_eq!(
        read(&TempArchive::new(&inert), &limits)
            .unwrap()
            .capabilities()
            .format
            .id,
        "pe"
    );
}

/// A single installer, two simultaneous readers, then Open As back to
/// the first view. Their entry IDs are local to the selected view.
#[test]
fn switching_between_installer_and_resources_keeps_both_exports_bound_to_their_view() {
    let source = reference!("solid-lzma.bin");
    let file = TempArchive::new(source);
    let cancel = CancellationToken::new();
    let budget = TraversalBudget::new(TraversalLimits::default(), &cancel);
    let names = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let registry = registry::builtin_registry();
    let mut request = OpenRequest::new(&names, &limits, &budget);
    let install = registry.open_request(&file.path, &request).unwrap();
    let installer = &install.location.as_ref().unwrap().layers[0];
    assert_eq!(installer.interpretation.id, format!("nsis@{START}"));
    let pe = installer
        .alternatives
        .iter()
        .find(|view| view.id == "pe@0")
        .unwrap();
    request.open_as = Some(&pe.id);
    let resources = registry.open_request(&file.path, &request).unwrap();
    let program = &resources.location.as_ref().unwrap().layers[0];
    assert_eq!(&program.interpretation, pe);
    assert!(program.alternatives.contains(&installer.interpretation));
    assert_ne!(resources.id, install.id);
    assert_ne!(resources.metadata_revision, install.metadata_revision);

    request.open_as = Some(&installer.interpretation.id);
    let again = registry.open_request(&file.path, &request).unwrap();
    assert_ne!(again.id, install.id);
    assert_eq!(again.metadata_revision, install.metadata_revision);
    assert_eq!(again.location, install.location);
    let payload = "Guides/Second.txt";
    let expected = b"Data from the second file.\n".repeat(80);
    for (view, folder, name, content) in [
        (
            &resources,
            "resource",
            "Resources/RCDATA/106/1036.bin",
            b"Carnet\n".as_slice(),
        ),
        (&install, "original", payload, expected.as_slice()),
        (&again, "reopened", payload, expected.as_slice()),
    ] {
        let id = view
            .entries
            .iter()
            .find(|e| e.name.display == name)
            .unwrap()
            .id;
        let target = file.directory.join(folder);
        let done = extract_archive(
            view,
            &ExtractionSelection::ExactEntries(vec![id]),
            &target,
            &Default::default(),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(done.status, ExtractionStatus::Completed);
        assert_eq!(fs::read(target.join(name)).unwrap(), content);
    }
    assert_eq!(fs::read(&file.path).unwrap(), source);
}

fn changed(offset: usize, value: u32) -> Vec<u8> {
    let mut bytes = reference!("stored.bin").to_vec();
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    repair_crc(&mut bytes);
    bytes
}

#[test]
fn incomplete_layouts_and_damaged_streams_do_not_fall_back_to_the_program() {
    let mut crc = reference!("lzma.bin").to_vec();
    crc[520] ^= 1;
    let mut cut = reference!("solid-zlib.bin").to_vec();
    cut.truncate(cut.len() - 6);
    let size = (cut.len() - START) as u32;
    cut[START + 24..START + 28].copy_from_slice(&size.to_le_bytes());
    repair_crc(&mut cut);
    for bytes in [
        crc,
        cut,
        reference!("stored.bin")[..HEADER + 200].to_vec(),
        changed(HEADER + 20, u32::MAX),
        changed(FIRST_FILE + 12, 1),
        changed(FIRST_FILE + 8, 9999),
        changed(HEADER + 4048, 999_999),
        changed(HEADER + 4048, 1250),
        changed(START + 20, 3),
    ] {
        let result = read(&TempArchive::new(&bytes), &Default::default());
        assert!(
            matches!(result, Err(ArchiveError::InvalidArchive(_))),
            "{:?}",
            result.as_ref().err()
        );
    }
}

/// Where the PE header gives the offset and the size of the certificate
/// table.
fn certificate_field(program: &[u8]) -> usize {
    let number = |at: usize| u32::from_le_bytes(program[at..at + 4].try_into().unwrap());
    let optional = number(60) as usize + 24;
    let wide = program[optional..optional + 2] == [0x0b, 2];
    optional + if wide { 112 } else { 96 } + 4 * 8
}

/// A signed installer says so in Info. A certificate table that does not
/// lie between the data of the installer and the end of the file, or that
/// has other bytes around it, is an error (#1081).
pub(super) fn check_signed(signed: &[u8], unsigned: &[u8]) {
    let open = |bytes: &[u8]| read(&TempArchive::new(bytes), &Default::default());
    let fact = |bytes: &[u8]| {
        let doc = open(bytes).unwrap();
        let facts = doc.session.metadata_properties(None).format_details;
        let signature = |fact: &&FormatDetail| fact.label == "Authenticode signature";
        facts.iter().find(signature).unwrap().value.clone()
    };
    let field = certificate_field(signed);
    let number = |at: usize| u32::from_le_bytes(signed[at..at + 4].try_into().unwrap());
    let (at, size) = (number(field), number(field + 4));
    assert_eq!((at + size) as usize, signed.len());
    assert!((unsigned.len()..unsigned.len() + 8).contains(&(at as usize)));
    assert_eq!(fact(unsigned), "None");
    assert_eq!(
        fact(signed),
        format!("Present, not checked ({size} bytes after the installer data)")
    );

    let table = |source: &[u8], at: u32, size: u32| {
        let mut bytes = source.to_vec();
        bytes[field..field + 4].copy_from_slice(&at.to_le_bytes());
        bytes[field + 4..field + 8].copy_from_slice(&size.to_le_bytes());
        bytes
    };
    let mut wrong = vec![
        ("overlaps the data", table(signed, at - 8, size + 8)),
        ("starts in the program", table(signed, 512, size)),
        ("ends outside the file", table(signed, at, size + 8)),
        ("ends far outside the file", table(signed, at, u32::MAX)),
        ("starts too late", table(signed, at + 8, size - 8)),
        ("ends too early", table(signed, at, size - 8)),
        ("is not named", table(signed, 0, 0)),
        ("has bytes behind it", [signed, &[0; 8]].concat()),
        ("is cut", signed[..signed.len() - 8].to_vec()),
        ("is missing", table(unsigned, at, size)),
    ];
    if at as usize > unsigned.len() {
        let mut bytes = signed.to_vec();
        bytes[at as usize - 1] = 1;
        wrong.push(("has other bytes before it", bytes));
    }
    for (case, bytes) in wrong {
        let result = open(&bytes);
        assert!(
            matches!(result, Err(ArchiveError::InvalidArchive(_))),
            "{case}: {:?}",
            result.as_ref().err()
        );
    }
}

#[test]
fn a_signed_installer_ends_where_its_certificate_table_starts() {
    check_signed(reference!("signed-lzma.bin"), reference!("lzma.bin"));
    check_signed(
        reference!("signed-stored-32.bin"),
        reference!("stored-32.bin"),
    );
}

#[test]
fn unsupported_compressors_and_script_operations_are_explicit() {
    for bytes in [
        reference!("solid-bzip2.bin").to_vec(),
        reference!("bzip2.bin").to_vec(),
        changed(FIRST_FILE, 777),
        changed(START, 128),
    ] {
        assert!(matches!(
            read(&TempArchive::new(&bytes), &Default::default()),
            Err(ArchiveError::Unsupported(_))
        ));
    }
}

#[test]
fn script_paths_are_literal_and_duplicate_destinations_keep_distinct_rows() {
    let mut bytes = changed(FIRST_FILE + 28 + 8, 87);
    let doc = read(&TempArchive::new(&bytes), &Default::default()).unwrap();
    let files = doc
        .entries
        .iter()
        .filter(|e| e.name.display == "Guides/First.txt")
        .collect::<Vec<_>>();
    assert_eq!(files.len(), 2);
    assert_ne!(files[0].id, files[1].id);
    assert_ne!(files[0].size, files[1].size);
    let at = HEADER + 2668 + 87 * 2;
    let outside: Vec<_> = "..\\ab.txt"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    bytes[at..at + outside.len()].copy_from_slice(&outside);
    repair_crc(&mut bytes);
    assert!(matches!(
        read(&TempArchive::new(&bytes), &Default::default()),
        Err(ArchiveError::InvalidArchive(_))
    ));
}

#[test]
fn solid_reads_observe_the_limits_cancellation_and_the_source_stamp() {
    let file = TempArchive::new(reference!("solid-lzma.bin"));
    for limits in [
        ArchiveLimits {
            max_entries: 3,
            ..Default::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 1024,
            ..Default::default()
        },
        ArchiveLimits {
            max_read_bytes: 3000,
            ..Default::default()
        },
    ] {
        assert!(matches!(
            read(&file, &limits),
            Err(ArchiveError::LimitExceeded(_))
        ));
    }
    let doc = read(&file, &Default::default()).unwrap();
    let id = doc
        .entries
        .iter()
        .find(|e| e.name.display == "Read me.txt")
        .unwrap()
        .id;
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert!(matches!(
        preview_entry(&doc, id, &Default::default(), &cancel),
        Err(ArchiveError::Cancelled)
    ));
    fs::write(&file.path, b"replaced").unwrap();
    assert!(matches!(
        preview_entry(&doc, id, &Default::default(), &CancellationToken::new()),
        Err(ArchiveError::SourceChanged)
    ));
}

fn last_file(doc: &ArchiveSnapshot) -> EntryId {
    doc.entries
        .iter()
        .find(|e| e.name.display == "Read me.txt")
        .unwrap()
        .id
}

#[test]
fn shared_data_can_be_read_out_of_order_and_extracted_twice() {
    // Second.txt refers to the first block too. Drop the now unused second block.
    let mut source = changed(FIRST_FILE + 28 + 12, 0);
    let at = HEADER + 4048;
    source.drain(at + 1264..at + 3428);
    let third = FIRST_FILE + 3 * 28 + 12;
    source[third..third + 4].copy_from_slice(&1264u32.to_le_bytes());
    let length = (source.len() - START) as u32;
    source[START + 24..START + 28].copy_from_slice(&length.to_le_bytes());
    repair_crc(&mut source);
    let file = TempArchive::new(&source);
    let doc = read(&file, &Default::default()).unwrap();
    let data = b"Paper and ink\n".repeat(90);
    assert_eq!(
        bytes(&doc, "Read me.txt"),
        b"These are original test files.\n"
    );
    let names = ["Guides/Second.txt", "Guides/First.txt"];
    for name in names {
        assert_eq!(bytes(&doc, name), data);
    }
    let out = file.directory.join("extracted");
    let report = extract_archive(
        &doc,
        &ExtractionSelection::All,
        &out,
        &Default::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    for name in names {
        assert_eq!(fs::read(out.join(name)).unwrap(), data);
    }
}

#[test]
fn only_files_in_the_solid_block_report_a_shared_stream() {
    for (source, solid) in [
        (reference!("zlib.bin"), false),
        (reference!("lzma.bin"), false),
        (reference!("solid-zlib.bin"), true),
        (reference!("solid-lzma.bin"), true),
    ] {
        let file = TempArchive::new(source);
        let doc = read(&file, &Default::default()).unwrap();
        assert_eq!(doc.in_solid_stream(last_file(&doc)), solid);
    }
}

fn one_byte() -> ArchiveLimits {
    ArchiveLimits {
        max_preview_compressed_bytes: 1,
        ..Default::default()
    }
}
const LAYOUTS: [&[u8]; 3] = [
    reference!("stored.bin"),
    reference!("zlib.bin"),
    reference!("solid-lzma.bin"),
];

#[test]
fn a_small_packed_preview_budget_disables_automatic_reads() {
    for source in LAYOUTS {
        let file = TempArchive::new(source);
        let doc = read(&file, &Default::default()).unwrap();
        assert!(!doc.preview_within(last_file(&doc), &one_byte()));
    }
}

#[test]
fn a_small_packed_preview_budget_also_stops_explicit_reads() {
    for source in LAYOUTS {
        let file = TempArchive::new(source);
        let doc = read(&file, &Default::default()).unwrap();
        let result = preview_entry(
            &doc,
            last_file(&doc),
            &one_byte(),
            &CancellationToken::new(),
        );
        assert!(
            matches!(result, Err(ArchiveError::LimitExceeded(_))),
            "{:?}",
            result.as_ref().err()
        );
    }
}

#[test]
fn a_checked_listing_cannot_outlive_a_change_after_the_crc_pass() {
    let file = TempArchive::new(reference!("solid-lzma.bin"));
    let path = file.path.clone();
    let sink = OpenProgressSink::every_report(move |p| {
        if p.phase == OpenPhase::Reading && p.entries == 4 {
            use std::io::Write;
            fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap()
                .write_all(b"!")
                .unwrap();
        }
    });
    let result = registry::builtin_registry().open_with_progress(
        &file.path,
        &Default::default(),
        &Default::default(),
        &CancellationToken::new(),
        None,
        &sink,
    );
    assert!(
        matches!(result, Err(ArchiveError::SourceChanged)),
        "{:?}",
        result.as_ref().err()
    );
}

#[test]
fn preview_discards_bytes_if_the_source_is_replaced_during_copy() {
    let file = TempArchive::new(reference!("stored.bin"));
    let doc = read(&file, &Default::default()).unwrap();
    let path = file.path.clone();
    let sink = OpenProgressSink::every_report(move |p| {
        if p.phase == OpenPhase::Copying && p.bytes > 0 {
            fs::rename(&path, path.with_extension("before")).unwrap();
            fs::write(&path, reference!("stored.bin")).unwrap();
        }
    });
    let result = preview_entry_payload_with_progress(
        &doc,
        last_file(&doc),
        &Default::default(),
        &CancellationToken::new(),
        &sink,
    );
    assert!(
        matches!(result, Err(ArchiveError::SourceChanged)),
        "{:?}",
        result.as_ref().err()
    );
}

#[test]
fn cancellation_after_the_decoder_made_progress_stops_the_listing() {
    for source in [reference!("solid-lzma.bin"), reference!("zlib.bin")] {
        let file = TempArchive::new(source);
        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        let sink = OpenProgressSink::every_report(move |p| {
            if p.phase == OpenPhase::Reading && p.decoded_bytes != 0 {
                stop.cancel();
            }
        });
        let result = registry::builtin_registry().open_with_progress(
            &file.path,
            &Default::default(),
            &Default::default(),
            &cancel,
            None,
            &sink,
        );
        assert!(matches!(result, Err(ArchiveError::Cancelled)));
    }
}

#[test]
fn direct_open_and_detected_open_use_the_same_installer_location() {
    use super::super::registry::{ArchivePlacement, ArchiveProvider, ProviderSource};
    let file = TempArchive::new(reference!("stored.bin"));
    let source = || ProviderSource::new(file.path.clone(), fs::File::open(&file.path).unwrap());
    let provider = super::super::package::PackageProvider::PACKAGES;
    let cancel = CancellationToken::new();
    let policy = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let opened = provider
        .open_after_program(source(), &policy, &limits, &cancel, None)
        .unwrap()
        .expect("installer after PE");
    assert_eq!(opened.format, "nsis");
    let moved = provider.open_with_sidecars(
        source(),
        ArchivePlacement::AfterProgram {
            start: Some(START as u64 + 512),
        },
        None,
        &policy,
        &limits,
        &cancel,
        None,
        &Default::default(),
    );
    assert!(matches!(moved, Err(ArchiveError::SourceChanged)));
}
