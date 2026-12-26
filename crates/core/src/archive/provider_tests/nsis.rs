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
        reference!("bzip2.bin"),
        reference!("solid-bzip2.bin"),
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
/// lie between the data of the installer and the end of the file is an error
/// (#1081). Other bytes around it are one too, unless `other` says that the
/// format counts them.
pub(super) fn check_signed(signed: &[u8], unsigned: &[u8], other: bool) {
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
    let mut around = vec![
        ("starts too late", table(signed, at + 8, size - 8)),
        ("ends too early", table(signed, at, size - 8)),
        ("is not named", table(signed, 0, 0)),
        ("has bytes behind it", [signed, &[0; 8]].concat()),
    ];
    if at as usize > unsigned.len() {
        let mut bytes = signed.to_vec();
        bytes[at as usize - 1] = 1;
        around.push(("has other bytes before it", bytes));
    }
    let mut wrong = vec![
        ("overlaps the data", table(signed, at - 8, size + 8)),
        ("starts in the program", table(signed, 512, size)),
        ("ends outside the file", table(signed, at, size + 8)),
        ("ends far outside the file", table(signed, at, u32::MAX)),
        ("is cut", signed[..signed.len() - 8].to_vec()),
        ("is missing", table(unsigned, at, size)),
    ];
    // A table right at the end of the data, without the zeros in front.
    if !unsigned.len().is_multiple_of(8) {
        let near = [unsigned, &signed[at as usize..]].concat();
        let near = table(&near, unsigned.len() as u32, size);
        if other {
            assert!(fact(&near).starts_with("Present"));
        } else {
            wrong.push(("starts without the zeros", near));
        }
    }
    if other {
        for (case, bytes) in around {
            let doc = open(&bytes).unwrap();
            let facts = doc.session.metadata_properties(None).format_details;
            assert!(
                facts
                    .iter()
                    .any(|fact| fact.label == "Data after the installer"),
                "{case}: {facts:?}"
            );
        }
    } else {
        wrong.append(&mut around);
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
    check_signed(reference!("signed-lzma.bin"), reference!("lzma.bin"), true);
    check_signed(
        reference!("signed-stored-32.bin"),
        reference!("stored-32.bin"),
        true,
    );
}

#[test]
fn a_layout_of_an_unknown_build_is_unsupported() {
    for (offset, value) in [
        // An unknown flag, tables in another order, another size of
        // instructions and of sections.
        (START, 128),
        (HEADER + 20, u32::MAX),
        (HEADER + 24, 5),
        (HEADER + 16, 3),
    ] {
        let result = read(
            &TempArchive::new(&changed(offset, value)),
            &Default::default(),
        );
        assert!(
            matches!(result, Err(ArchiveError::Unsupported(_))),
            "{offset}: {:?}",
            result.as_ref().err()
        );
    }
}

#[test]
fn the_data_of_an_unknown_instruction_is_listed_with_a_warning() {
    let file = TempArchive::new(&changed(FIRST_FILE, 777));
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(
        bytes(&doc, "Installer data/Block at 0.bin"),
        b"Paper and ink\n".repeat(90)
    );
    assert!(
        doc.warnings
            .iter()
            .any(|text| text.contains("1 instructions")),
        "{:?}",
        doc.warnings
    );
}

#[test]
fn script_paths_are_literal_and_duplicate_destinations_keep_distinct_rows() {
    let mut bytes = changed(FIRST_FILE + 28 + 8, 87);
    let file = TempArchive::new(&bytes);
    let doc = read(&file, &Default::default()).unwrap();
    let files = doc
        .entries
        .iter()
        .filter(|e| e.name.display == "Guides/First.txt")
        .collect::<Vec<_>>();
    assert_eq!(files.len(), 2);
    assert_ne!(files[0].id, files[1].id);
    assert_ne!(files[0].size, files[1].size);
    assert!(files[1].warnings[0].contains("gives one of them a new name"));
    let out = file.directory.join("extracted");
    assert_eq!(extract(&doc, &out), ExtractionStatus::Completed);
    assert_eq!(
        fs::read(out.join("Guides/First.txt")).unwrap(),
        FIRST.repeat(90)
    );
    assert_eq!(
        fs::read(out.join("Guides/First (1).txt")).unwrap(),
        b"Data from the second file.\n".repeat(80)
    );
    let at = HEADER + 2668 + 87 * 2;
    let outside: Vec<_> = "..\\ab.txt"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    bytes[at..at + outside.len()].copy_from_slice(&outside);
    repair_crc(&mut bytes);
    // A step out of the folder stays in the list, below its root.
    let doc = read(&TempArchive::new(&bytes), &Default::default()).unwrap();
    let mut names = doc.entries.iter().map(|entry| &*entry.name.display);
    assert!(names.any(|name| name == "ab.txt"));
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

const FIRST: &[u8] = b"Paper and ink\n";
const THIRD: &[u8] = b"The third file has several places.\n";

/// The list of the example script, in the order of the data. `readme` is
/// the name of `Read me.txt`, and `texts` has the text of `$(Folder)`.
fn script_files(readme: &str) -> Vec<(String, Vec<u8>)> {
    let first = FIRST.repeat(90);
    let third = THIRD.repeat(4);
    [
        (
            "Installer data/Block at 0.bin",
            b"No instruction writes this data.\n".to_vec(),
        ),
        ("$PLUGINSDIR/Start.txt", first.clone()),
        ("Guides/First.txt", first.clone()),
        ("$SMPROGRAMS/Reading notes/First.txt", first),
        ("$0", third.clone()),
        ("$_0_/Third.txt", third.clone()),
        ("$(LSTR_37)/Third.txt", third.clone()),
        ("$INSTDIR../Shared/Third.txt", third.clone()),
        ("C_/Fixed/Third.txt", third),
        (
            "$OUTDIR/Extra.txt",
            b"A function writes this file.\n".to_vec(),
        ),
        (
            "Guides/Second.txt",
            b"Data from the second file.\n".repeat(80),
        ),
        (readme, b"These are original test files.\n".to_vec()),
        ("Tree/One.txt", b"The first file of a folder.\n".to_vec()),
        (
            "Tree/Deep/Two.txt",
            b"The second file of a folder.\n".to_vec(),
        ),
    ]
    .map(|(name, body)| (name.to_owned(), body))
    .into()
}

fn fact(doc: &ArchiveSnapshot, label: &str) -> Option<String> {
    let facts = doc.session.metadata_properties(None).format_details;
    facts
        .into_iter()
        .find(|fact| fact.label == label)
        .map(|fact| fact.value.to_string())
}

fn extract(doc: &ArchiveSnapshot, target: &std::path::Path) -> ExtractionStatus {
    extract_archive(
        doc,
        &ExtractionSelection::All,
        target,
        &Default::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap()
    .status
}

#[test]
fn an_ordinary_script_shows_every_file_with_its_variables_and_the_uninstaller() {
    for (data, addresses, layout) in [
        (reference!("script.bin"), "32-bit", "Solid stream"),
        (
            reference!("script-blocks.bin"),
            "32-bit",
            "Independent blocks",
        ),
        (reference!("script-64.bin"), "64-bit", "Solid stream"),
    ] {
        let file = TempArchive::new(data);
        let doc = read(&file, &Default::default()).unwrap();
        assert_eq!(fact(&doc, "Format").unwrap(), "NSIS 3 Unicode");
        assert_eq!(fact(&doc, "Addresses").unwrap(), addresses);
        assert_eq!(fact(&doc, "Layout").unwrap(), layout);
        assert_eq!(fact(&doc, "Languages").unwrap(), "1033, 1036");
        assert_eq!(
            fact(&doc, "Data without a file record").unwrap(),
            "1 blocks, listed in Installer data"
        );
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);

        let mut expected = script_files("Read me.txt");
        let names: Vec<_> = expected.iter().map(|(name, _)| &**name).collect();
        let found: Vec<_> = doc.entries.iter().map(|e| &*e.name.display).collect();
        assert_eq!(found[0], "Installer data/Header.bin");
        assert_eq!(found[1..found.len() - 1], names);
        assert_eq!(found.last(), Some(&"Uninstall.exe"));
        for entry in &doc.entries {
            assert!(entry.warnings.is_empty(), "{:?}", entry.warnings);
        }
        let dated = doc
            .entries
            .iter()
            .find(|entry| entry.name.display == "Tree/One.txt")
            .unwrap();
        assert_eq!(dated.modified.as_deref(), Some("2023-11-14 22:13:20"));

        let out = file.directory.join("extracted");
        assert_eq!(extract(&doc, &out), ExtractionStatus::Completed);
        let uninstaller = bytes(&doc, "Uninstall.exe");
        expected.push(("Uninstall.exe".into(), uninstaller.clone()));
        for (name, body) in expected {
            assert_eq!(bytes(&doc, &name), body, "{name}");
            // Windows takes no folder with dots at its end.
            let written: std::path::PathBuf = name.split('/').map(local_file_name).collect();
            assert_eq!(fs::read(out.join(written)).unwrap(), body, "{name}");
        }

        // The CRC of the uninstaller covers the changed program too.
        let file = TempArchive::new(&uninstaller);
        let inner = read(&file, &Default::default()).unwrap();
        assert_eq!(fact(&inner, "Program").unwrap(), "An uninstaller");
        assert_eq!(fact(&inner, "Installer CRC32").unwrap(), "Correct");
        assert_eq!(bytes(&inner, "Third.txt"), THIRD.repeat(4));
    }
}

/// Data that does not compress is in stored blocks. Those of NSIS 2 have
/// their length once, and those of NSIS 3 have its complement too.
#[test]
fn stored_deflate_blocks_are_read_as_the_version_writes_them() {
    let stored = |data: &[u8], old: bool, last: bool| {
        let mut packed = Vec::new();
        let mut blocks = data.chunks(500).peekable();
        while let Some(block) = blocks.next() {
            packed.push(u8::from(last && blocks.peek().is_none()));
            let length = block.len() as u16;
            packed.extend(length.to_le_bytes());
            if !old {
                packed.extend((!length).to_le_bytes());
            }
            packed.extend(block);
        }
        packed
    };
    for (source, old) in [
        (reference!("script-codes-2.bin"), true),
        (reference!("script.bin"), false),
    ] {
        let file = TempArchive::new(source);
        let whole = read(&file, &Default::default()).unwrap();
        let solid = Solid::of(source);
        let header = 4 + solid.number(0);
        for coded in [0, header, solid.stream.len() - 100] {
            // The first part in ordinary blocks, up to a stored block without
            // data.
            let (first, rest) = solid.stream.split_at(coded);
            let mut packed = Vec::new();
            if coded > 0 {
                use std::io::Write as _;
                let level = flate2::Compression::fast();
                let mut packer = flate2::write::DeflateEncoder::new(Vec::new(), level);
                packer.write_all(first).unwrap();
                packer.flush().unwrap();
                packed.clone_from(packer.get_ref());
                assert!(packed.ends_with(&[0, 0, 255, 255]));
                if old {
                    packed.truncate(packed.len() - 2);
                }
            }
            packed.extend(stored(rest, old, true));
            let file = TempArchive::new(&solid.wrap(&packed));
            let doc = read(&file, &Default::default()).unwrap();
            assert_eq!(doc.entries.len(), whole.entries.len());
            for (entry, other) in doc.entries.iter().zip(&whole.entries) {
                let name = &entry.name.display;
                assert_eq!(*name, other.name.display);
                // The uninstaller starts with the program of its installer.
                if !name.contains("ninstall") {
                    assert_eq!(bytes(&doc, name), bytes(&whole, name), "{name}");
                }
            }
        }
    }
}

/// Installers of makensis 2.46 and 2.51 with our program in front.
#[test]
fn installers_of_the_nsis_2_compilers_open() {
    for data in [
        reference!("real-2.46-zlib.bin"),
        reference!("real-2.46-bzip2.bin"),
        reference!("real-2.46-lzma.bin"),
        reference!("real-2.51-zlib.bin"),
        reference!("real-2.51-bzip2.bin"),
        reference!("real-2.51-lzma.bin"),
    ] {
        let file = TempArchive::new(data);
        let doc = read(&file, &Default::default()).unwrap();
        assert_eq!(fact(&doc, "Format").unwrap(), "NSIS 2 ANSI");
        assert_eq!(fact(&doc, "Installer CRC32").unwrap(), "Correct");
        // The order of the script, which makensis writes in reverse.
        assert_eq!(fact(&doc, "Languages").unwrap(), "1049, 1033");
        assert_eq!(doc.entries.len(), 4);
        assert_eq!(
            bytes(&doc, "Guides/First.txt"),
            b"Light and shade\n".repeat(90)
        );
        let noise = <sha2::Sha256 as sha2::Digest>::digest(bytes(&doc, "Guides/noise.bin"));
        assert_eq!(format!("{noise:x}")[..8], *"2c827b4a");
        assert_eq!(bytes(&doc, "$PLUGINSDIR/Привет.txt"), b"A small page.\n");
        let first = &doc.entries[1];
        assert_eq!(first.modified_time.utc_seconds, Some(1_768_566_600));
    }
}

#[test]
fn ansi_names_are_read_in_the_code_page_of_the_language_or_as_the_user_says() {
    for (data, format, name) in [
        (reference!("script-ansi.bin"), "NSIS 3 ANSI", "Письмо.txt!"),
        (
            reference!("script-codes-2.bin"),
            "NSIS 2 ANSI",
            "Письмо.txt",
        ),
    ] {
        let file = TempArchive::new(data);
        let doc = read(&file, &Default::default()).unwrap();
        assert_eq!(fact(&doc, "Format").unwrap(), format);
        for (name, body) in script_files(name) {
            assert_eq!(bytes(&doc, &name), body, "{name}");
        }
        let entry = |doc: &ArchiveSnapshot| {
            let mut entries = doc.entries.iter();
            let found = entries.find(|entry| entry.size == 31).unwrap();
            found.name.clone()
        };
        let found = entry(&doc);
        assert_eq!(found.encoding, Some(FilenameEncoding::Windows1251));
        assert_eq!(found.provenance, NameProvenance::DetectedEncoding);
        // The script has English too.
        assert_eq!(found.state, NameState::Provisional);
        assert!(found.diagnostics[0].contains("1251"), "{found:?}");
        let choose = |encoding| {
            let names = FilenamePolicy {
                archive: FilenameChoice {
                    encoding: Some(encoding),
                    ..Default::default()
                },
                ..Default::default()
            };
            let cancel = CancellationToken::new();
            open_archive(&file.path, &names, &Default::default(), &cancel).unwrap()
        };
        let confirmed = choose(FilenameEncoding::Windows1251);
        let out = file.directory.join("extracted");
        assert_eq!(extract(&confirmed, &out), ExtractionStatus::Completed);
        assert!(out.join(name).is_file());
        let found = entry(&choose(FilenameEncoding::Windows1252));
        assert!(found.display.starts_with("Ïèñüìî.txt"), "{found:?}");
        assert_eq!(found.provenance, NameProvenance::UserFallback);
    }
}

/// The first language of a script that is not English is the best sign of
/// where its author wrote the names. A name is provisional unless all
/// languages have one code page.
#[test]
fn the_code_page_of_ansi_names_follows_the_languages_in_the_order_of_the_script() {
    for (data, languages, page, encoding, name) in [
        (
            reference!("ansi-russian-english.bin"),
            "1049, 1033",
            "1251",
            FilenameEncoding::Windows1251,
            "Привет.txt",
        ),
        (
            reference!("ansi-english-russian.bin"),
            "1033, 1049",
            "1251",
            FilenameEncoding::Windows1251,
            "Привет.txt",
        ),
        (
            reference!("ansi-french-greek.bin"),
            "1036, 1032",
            "1252",
            FilenameEncoding::Windows1252,
            "Été.txt",
        ),
        (
            reference!("ansi-greek-french.bin"),
            "1032, 1036",
            "1253",
            FilenameEncoding::Windows1253,
            "Γεια.txt",
        ),
    ] {
        let file = TempArchive::new(data);
        let doc = read(&file, &Default::default()).unwrap();
        assert_eq!(fact(&doc, "Languages").unwrap(), languages);
        let found = &doc.entries.last().unwrap().name;
        assert_eq!(found.display, name, "{languages}");
        assert_eq!(found.encoding, Some(encoding), "{languages}");
        assert_eq!(found.state, NameState::Provisional, "{languages}");
        assert!(found.diagnostics[0].contains(page), "{found:?}");
        assert!(found.diagnostics[0].contains("one of the languages"));
        let chosen = FilenamePolicy {
            archive: FilenameChoice {
                encoding: Some(encoding),
                ..Default::default()
            },
            ..Default::default()
        };
        let confirmed = reinterpret(&doc, &chosen, &CancellationToken::new()).unwrap();
        let out = file.directory.join("extracted");
        assert_eq!(extract(&confirmed, &out), ExtractionStatus::Completed);
        assert!(out.join(name).is_file(), "{languages}");
    }

    let with = |second: u16, first: u16| {
        let data = Solid::of(reference!("ansi-russian-english.bin")).with(|solid| {
            // The compiler writes the last language first.
            let at = solid.table(4);
            let size = (solid.table(5) - at) / 2;
            solid.stream[at..at + 2].copy_from_slice(&second.to_le_bytes());
            solid.stream[at + size..at + size + 2].copy_from_slice(&first.to_le_bytes());
        });
        let doc = read(&TempArchive::new(&data), &Default::default()).unwrap();
        doc.entries.last().unwrap().name.clone()
    };
    for (first, second, display, state) in [
        (1049, 1058, "Привет.txt", NameState::Resolved),
        (1036, 1033, "Ïðèâåò.txt", NameState::Resolved),
        // English is in every script that names no language, and nothing is
        // known about the last one.
        (1033, 1033, "Ïðèâåò.txt", NameState::Provisional),
        (9998, 1033, "Ïðèâåò.txt", NameState::Provisional),
    ] {
        let found = with(second, first);
        assert_eq!(found.display, display, "{first}, {second}");
        assert_eq!(found.state, state, "{first}, {second}");
    }
}

/// A solid installer with Deflate, taken apart to change it.
struct Solid {
    head: Vec<u8>,
    /// The length of the header, the header, and the blocks.
    stream: Vec<u8>,
}

impl Solid {
    fn of(source: &[u8]) -> Self {
        use std::io::Read as _;
        let start = source.len() - {
            let mark = b"\xef\xbe\xad\xdeNullsoftInst";
            let at = source.windows(16).position(|bytes| bytes == mark).unwrap();
            source.len() - (at - 4)
        };
        let mut stream = Vec::new();
        flate2::read::DeflateDecoder::new(&source[start + 28..source.len() - 4])
            .read_to_end(&mut stream)
            .unwrap();
        Self {
            head: source[..start + 28].to_vec(),
            stream,
        }
    }

    fn number(&self, at: usize) -> usize {
        u32::from_le_bytes(self.stream[at..at + 4].try_into().unwrap()) as usize
    }

    /// Where a table of a 32-bit installer is in the stream.
    fn table(&self, index: usize) -> usize {
        4 + self.number(8 + index * 8)
    }

    /// The instructions with this number.
    fn instructions(&self, number: usize) -> Vec<usize> {
        let count = self.number(8 + 2 * 8 + 4);
        let code = self.table(2);
        (0..count)
            .map(|index| code + index * 28)
            .filter(|&at| self.number(at) == number)
            .collect()
    }

    fn set(&mut self, at: usize, value: u32) {
        self.stream[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// Change the installer and write it, with a CRC unless its flags say
    /// that it has none.
    fn with(mut self, change: impl FnOnce(&mut Self)) -> Vec<u8> {
        change(&mut self);
        self.pack()
    }

    fn pack(&self) -> Vec<u8> {
        use std::io::Write as _;
        let mut packer =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        packer.write_all(&self.stream).unwrap();
        self.wrap(&packer.finish().unwrap())
    }

    /// The installer with this Deflate data, whatever is in it.
    fn wrap(&self, packed: &[u8]) -> Vec<u8> {
        let mut data = self.head.clone();
        let start = data.len() - 28;
        data.extend(packed);
        let crc = data[start] & 4 == 0;
        let length = data.len() - start + if crc { 4 } else { 0 };
        data[start + 24..start + 28].copy_from_slice(&(length as u32).to_le_bytes());
        if crc {
            data.extend([0; 4]);
            repair_crc(&mut data);
        }
        data
    }
}

#[test]
fn an_installer_without_a_crc_and_with_other_data_behind_it_opens_and_says_so() {
    let mut bare = reference!("stored.bin").to_vec();
    bare.truncate(bare.len() - 4);
    bare[START] = 4;
    let length = (bare.len() - START) as u32;
    bare[START + 24..START + 28].copy_from_slice(&length.to_le_bytes());
    let file = TempArchive::new(&bare);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(doc.entries.len(), 4);
    assert!(
        fact(&doc, "Installer CRC32").unwrap().starts_with("None"),
        "{:?}",
        fact(&doc, "Installer CRC32")
    );
    assert_eq!(bytes(&doc, "Guides/First.txt"), FIRST.repeat(90));

    // A CRC that is forced is there whatever the other flag says.
    let mut forced = reference!("stored.bin").to_vec();
    forced[START] |= 12;
    repair_crc(&mut forced);
    let doc = read(&TempArchive::new(&forced), &Default::default()).unwrap();
    assert_eq!(fact(&doc, "Installer CRC32").unwrap(), "Correct");

    let behind = [reference!("stored.bin"), b"Data of somebody else"].concat();
    let doc = read(&TempArchive::new(&behind), &Default::default()).unwrap();
    assert_eq!(doc.entries.len(), 4);
    assert_eq!(
        fact(&doc, "Data after the installer").unwrap(),
        "21 bytes that do not belong to it, not listed"
    );
    assert!(doc.session.unlisted_part().unwrap().contains("21 bytes"));
}

#[test]
fn an_uninstaller_that_cannot_be_built_is_listed_as_its_data() {
    let data = Solid::of(reference!("script.bin")).with(|solid| {
        let write = solid.instructions(62)[0];
        let icons = solid.number(write + 8);
        // The place of the icons is now behind the program.
        let block = 4 + solid.number(0) + icons;
        solid.set(block + 8, 0x0100_0000);
    });
    let file = TempArchive::new(&data);
    let doc = read(&file, &Default::default()).unwrap();
    let entry = doc
        .entries
        .iter()
        .find(|entry| entry.name.display == "Uninstall.exe")
        .unwrap();
    assert!(
        entry
            .warnings
            .iter()
            .any(|text| text.contains("only the data")),
        "{:?}",
        entry.warnings
    );
    assert_eq!(
        bytes(&doc, "Uninstall.exe")[4..20],
        *b"\xef\xbe\xad\xdeNullsoftInst"
    );
    // The icons are data without a name then.
    assert_eq!(
        fact(&doc, "Data without a file record").unwrap(),
        "2 blocks, listed in Installer data"
    );
}

#[test]
fn instructions_that_do_not_fit_the_data_are_never_a_quiet_partial_list() {
    // One of them is damage. All of them are another build.
    let one = Solid::of(reference!("script.bin")).with(|solid| {
        let at = solid.instructions(20)[3];
        solid.set(at + 12, 5);
    });
    let result = read(&TempArchive::new(&one), &Default::default());
    assert!(matches!(result, Err(ArchiveError::InvalidArchive(_))));
    let all = Solid::of(reference!("script.bin")).with(|solid| {
        for at in solid.instructions(20) {
            solid.set(at + 12, 5);
        }
    });
    let result = read(&TempArchive::new(&all), &Default::default());
    assert!(matches!(result, Err(ArchiveError::Unsupported(_))));
}

#[test]
fn a_solid_installer_is_decoded_once_for_all_files_in_order() {
    let mut solid = Solid::of(reference!("script.bin"));
    // Data that does not compress, so the count of read bytes shows a second
    // start of the decoder. The last block is used by nothing.
    let mut state = 1_u32;
    let noise: Vec<u8> = (0..300_000)
        .map(|_| {
            state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (state >> 16) as u8
        })
        .collect();
    let first = 4 + solid.number(0);
    let shift = noise.len() as u32 + 4;
    let block = [&(noise.len() as u32).to_le_bytes()[..], &noise].concat();
    solid.stream.splice(first..first, block);
    for (number, operand) in [(20, 3), (62, 2)] {
        for at in solid.instructions(number) {
            let field = at + 4 * operand;
            let offset = solid.number(field) as u32;
            solid.set(field, offset + shift);
        }
    }
    let data = solid.pack();
    let file = TempArchive::new(&data);
    let doc = read(&file, &Default::default()).unwrap();
    assert!(doc.session.bytes_read_opening().unwrap() < 3 * data.len() as u64);
    let cancel = CancellationToken::new();
    let mut reader = begin_stream(&doc, &Default::default(), &cancel).unwrap();
    for entry in doc.entries.iter() {
        let mut output = Vec::new();
        reader
            .copy_entry(entry.id, &mut output, &mut |_| {})
            .unwrap();
        assert_eq!(output.len() as u64, entry.size);
    }
    let totals = reader.finish().unwrap();
    // The program in front of the uninstaller is read besides.
    assert!(
        totals.bytes_read <= (data.len() + START + 64 * 1024) as u64,
        "{}",
        totals.bytes_read
    );
}

/// Open changed data, and read all that it lists. Any result is right that
/// is not a panic, as long as no path leaves the folder.
fn try_all(data: &[u8]) -> bool {
    let limits = ArchiveLimits {
        max_metadata_bytes: 64 * 1024 * 1024,
        max_read_bytes: 16 * 1024 * 1024,
        ..Default::default()
    };
    let file = TempArchive::new(data);
    let doc = match read(&file, &limits) {
        Ok(doc) => doc,
        Err(
            ArchiveError::InvalidArchive(_)
            | ArchiveError::Unsupported(_)
            | ArchiveError::LimitExceeded(_),
        ) => return false,
        Err(error) => panic!("{error:?}"),
    };
    let cancel = CancellationToken::new();
    for entry in doc.entries.iter() {
        let name = &entry.name.display;
        assert!(
            !name.starts_with('/') && name.split('/').all(|part| !matches!(part, "" | "." | "..")),
            "{name:?}"
        );
        let _ = preview_entry(&doc, entry.id, &limits, &cancel);
    }
    doc.capabilities().format.id == "nsis"
}

#[test]
fn a_changed_byte_in_the_header_never_panics_or_leaves_the_folder() {
    let mut opened = 0;
    for source in [
        reference!("script.bin"),
        reference!("script-codes-2.bin"),
        reference!("script-64.bin"),
    ] {
        let solid = Solid::of(source);
        let end = 4 + solid.number(0);
        // The tables at the start and the instructions, then a part of the
        // strings.
        let tables = (0..400).chain((400..end).step_by(23));
        for (count, at) in tables.enumerate() {
            let mut changed = Solid {
                head: solid.head.clone(),
                stream: solid.stream.clone(),
            };
            changed.stream[at] ^= [0x01, 0x80, 0xff][count % 3];
            opened += u32::from(try_all(&changed.pack()));
        }
    }
    assert!(opened > 100, "{opened}");
}

#[test]
fn cut_and_changed_data_without_a_crc_never_panics() {
    for source in [
        reference!("script-blocks.bin"),
        reference!("solid-bzip2.bin"),
        reference!("bzip2.bin"),
        reference!("lzma.bin"),
        reference!("real-2.46-zlib.bin"),
    ] {
        let start = source
            .windows(16)
            .position(|bytes| bytes == b"\xef\xbe\xad\xdeNullsoftInst")
            .unwrap()
            - 4;
        let mut bare = source[..source.len() - 4].to_vec();
        bare[start] |= 4;
        bare[start] &= !8;
        let resize = |data: &mut Vec<u8>| {
            let length = (data.len() - start) as u32;
            data[start + 24..start + 28].copy_from_slice(&length.to_le_bytes());
        };
        resize(&mut bare);
        assert!(try_all(&bare));
        for at in (start..bare.len()).step_by(7) {
            let mut changed = bare.clone();
            changed[at] ^= 0x41;
            try_all(&changed);
            // Without the new length the file is incomplete.
            assert!(!try_all(&bare[..at.max(start + 1)]), "{at}");
            let mut cut = bare[..at.max(start + 28)].to_vec();
            resize(&mut cut);
            try_all(&cut);
        }
    }
}

/// Variables and a folder as they are in a string: a code, and the number in
/// the lower seven bits of each byte.
const INSTDIR: &str = "\u{3}\u{8095}";
const OUTDIR: &str = "\u{3}\u{8096}";
const TEMP: &str = "\u{3}\u{8099}";
const KEPT: &str = "\u{3}\u{809f}";

/// What a test adds to an installer, with its name.
type Case<'a> = (&'a str, &'a dyn Fn(&mut Made));

/// An installer with the instructions and the strings of a test.
#[derive(Default)]
struct Made {
    /// Without the empty string that every table starts with.
    strings: Vec<u16>,
    records: Vec<[u32; 7]>,
    blocks: Vec<u8>,
}

impl Made {
    fn text(&mut self, text: &str) -> u32 {
        let at = self.strings.len() as u32 + 1;
        self.strings.extend(text.encode_utf16().chain([0]));
        at
    }

    fn run(&mut self, number: u32, operands: &[u32]) {
        let mut record = [0; 7];
        record[0] = number;
        record[1..=operands.len()].copy_from_slice(operands);
        self.records.push(record);
    }

    fn folder(&mut self, text: &str) {
        let text = self.text(text);
        self.run(11, &[text, 1]);
    }

    fn push(&mut self, text: &str) {
        let text = self.text(text);
        self.run(31, &[text]);
    }

    fn pop(&mut self, variable: u32) {
        self.run(31, &[variable, 1]);
    }

    fn file(&mut self, name: &str) {
        let at = self.blocks.len() as u32;
        self.blocks.extend(1_u32.to_le_bytes());
        self.blocks.push(b'x');
        let name = self.text(name);
        self.run(20, &[0, name, at]);
    }

    fn pack(&self) -> Vec<u8> {
        const CODE: usize = 68 + 24;
        let count = self.records.len();
        let strings = CODE + 28 * count;
        let end = strings + 2 * (self.strings.len() + 1);
        let mut words = vec![0];
        for (offset, number) in [(68, 0), (68, 1), (CODE, count), (strings, 0)] {
            words.extend([offset, number]);
        }
        words.extend([end, 0].repeat(4));
        // One section with all the instructions.
        words.extend([0, 0, 0, 0, count, 0]);
        let mut header: Vec<u8> = words
            .into_iter()
            .flat_map(|word| (word as u32).to_le_bytes())
            .collect();
        header.extend(self.records.iter().flatten().flat_map(|n| n.to_le_bytes()));
        header.extend([0, 0]);
        header.extend(self.strings.iter().flat_map(|unit| unit.to_le_bytes()));
        assert_eq!(header.len(), end);
        let mut solid = Solid::of(reference!("script.bin"));
        let size = (header.len() as u32).to_le_bytes();
        let field = solid.head.len() - 8;
        solid.head[field..field + 4].copy_from_slice(&size);
        solid.stream = [&size[..], &header, &self.blocks].concat();
        solid.pack()
    }

    fn open(&self) -> Result<ArchiveSnapshot, ArchiveError> {
        read(
            &TempArchive::new(&self.pack()),
            &ArchiveLimits::user_started(),
        )
    }

    /// The paths of the list, without the header.
    fn paths(&self) -> Vec<String> {
        let doc = self.open().unwrap();
        let names = doc.entries.iter().map(|entry| entry.name.display.clone());
        names.skip(1).collect()
    }
}

/// `StrCpy $OUTDIR "$OUTDIR\…"` makes a longer folder each time.
#[test]
fn a_folder_that_grows_with_each_instruction_has_a_longest_path() {
    let mut script = Made::default();
    let longer = script.text(&format!("{OUTDIR}\\{}", "a".repeat(6000)));
    for _ in 0..500 {
        script.run(25, &[22, longer]);
    }
    let result = script.open();
    assert!(
        matches!(result, Err(ArchiveError::InvalidArchive(_))),
        "{:?}",
        result.as_ref().err()
    );
}

/// A file of 100 KB can name one long string in a million instructions. An
/// open without limits for the user has to end too.
#[test]
fn a_long_string_that_many_instructions_share_reaches_a_limit() {
    let long = "a".repeat(60_000);
    let set_folder = |script: &mut Made| {
        script.folder(&long);
        script.records = script.records.repeat(20_000);
    };
    let copy_folder = |script: &mut Made| {
        script.folder(&long);
        let same = script.text(&format!("{OUTDIR}\\"));
        for _ in 0..20_000 {
            script.run(11, &[same, 1]);
        }
    };
    // The list would hold each path several times.
    let files = |script: &mut Made| {
        script.file(&long);
        script.records = script.records.repeat(1500);
        for (index, record) in script.records.iter_mut().enumerate() {
            record[3] = 5 * index as u32;
        }
        script.blocks = script.blocks.repeat(1500);
    };
    let cases: &[Case<'_>] = &[
        ("SetOutPath", &set_folder),
        ("SetOutPath $OUTDIR", &copy_folder),
        ("File", &files),
    ];
    for &(case, fill) in cases {
        let mut script = Made::default();
        fill(&mut script);
        let result = script.open();
        assert!(
            matches!(&result, Err(ArchiveError::LimitExceeded(what)) if what == "NSIS path bytes"),
            "{case}: {:?}",
            result.as_ref().err()
        );
    }
}

/// What the script restores is known when nothing between can change it.
#[test]
fn a_folder_that_the_script_keeps_on_the_stack_comes_back() {
    let restored = |between: &dyn Fn(&mut Made)| {
        let mut script = Made::default();
        script.folder(&format!("{INSTDIR}\\Guides"));
        script.push(OUTDIR);
        script.folder(&format!("{TEMP}\\Helper"));
        script.file("b.txt");
        between(&mut script);
        script.pop(22);
        script.folder(OUTDIR);
        script.file("c.txt");
        let paths = script.paths();
        assert_eq!(paths[0], "$TEMP/Helper/b.txt");
        paths[1].clone()
    };
    assert_eq!(restored(&|_| {}), "Guides/c.txt");
    assert_eq!(
        restored(&|script| {
            script.push("other");
            script.pop(0);
        }),
        "Guides/c.txt"
    );
    let unknown: &[Case<'_>] = &[
        ("Push", &|script| script.push("other")),
        ("Pop", &|script| script.pop(0)),
        ("Exch", &|script| script.run(31, &[0, 0, 1])),
        ("Call", &|script| script.run(5, &[1])),
        ("plug-in", &|script| script.run(44, &[1])),
        ("StrCmp", &|script| script.run(26, &[1, 1, 1])),
    ];
    for &(case, between) in unknown {
        assert_eq!(restored(between), "$OUTDIR/c.txt", "{case}");
    }
}

#[test]
fn every_instruction_that_writes_the_folder_makes_it_unknown() {
    // The numbers are those of NSIS 3.11, and 22 is $OUTDIR.
    let writes: [&[u32]; 34] = [
        &[15, 22, 1],
        &[17, 1, 22],
        &[18, 22, 1],
        &[19, 22, 1],
        &[24, 22, 1],
        &[25, 22, 1, 1],
        &[27, 22, 1, 1],
        &[29, 22, 1, 1],
        &[30, 22, 1, 1],
        &[31, 22, 1],
        &[32, 22, 1, 1],
        &[33, 22, 1, 1],
        &[35, 22, 1, 1],
        &[37, 22, 1, 1],
        &[38, 22, 1, 1],
        &[41, 1, 22, 1],
        &[42, 22, 1, 1],
        &[42, 1, 22, 1],
        &[43, 22, 1, 1],
        &[43, 1, 22, 1],
        &[49, 22, 1, 1, 1],
        &[52, 22, 1, 1, 1],
        &[53, 22, 1, 1, 1],
        &[55, 22, 1, 1, 1],
        &[57, 1, 22, 1],
        &[58, 1, 22, 1],
        &[60, 22, 1],
        &[61, 22, 1, 1],
        &[61, 1, 22, 1],
        &[63, 1, 22, 1],
        &[64, 1, 22],
        &[65, 1, 22, 1],
        &[69, 1, 22, 1],
        // The same one in a build that logs.
        &[70, 1, 22, 1],
    ];
    let folder = |record: &[u32]| {
        let mut script = Made::default();
        script.folder(&format!("{INSTDIR}\\Known"));
        script.run(record[0], &record[1..]);
        script.file("a.txt");
        script.paths().remove(0)
    };
    for record in writes {
        assert_eq!(folder(record), "$OUTDIR/a.txt", "{record:?}");
        let other: Vec<_> = record
            .iter()
            .map(|word| if *word == 22 { 9 } else { *word })
            .collect();
        assert_eq!(folder(&other), "Known/a.txt", "{other:?}");
    }
    for record in [
        // A program without its result, a folder that is only made, and a
        // text that starts at 22.
        [41, 1, 22, 0],
        [11, 1, 0, 0],
        [56, 1, 22, 0],
    ] {
        assert_eq!(folder(&record), "Known/a.txt", "{record:?}");
    }
}

/// `File /r` keeps the folder in a variable. Another value there is unknown.
#[test]
fn the_kept_folder_ends_with_the_next_value_of_its_variable() {
    let paths = |change: &dyn Fn(&mut Made)| {
        let mut script = Made::default();
        script.folder(&format!("{INSTDIR}\\Tree"));
        let folder = script.text(OUTDIR);
        script.run(25, &[31, folder]);
        change(&mut script);
        script.folder(&format!("{KEPT}\\Deep"));
        script.file("a.txt");
        script.paths().remove(0)
    };
    assert_eq!(paths(&|_| {}), "Tree/Deep/a.txt");
    let changes: &[Case<'_>] = &[
        ("StrCpy", &|script| {
            let text = script.text("D:\\Other");
            script.run(25, &[31, text]);
        }),
        ("StrCpy with a length", &|script| {
            let folder = script.text(OUTDIR);
            script.run(25, &[31, folder, folder]);
        }),
        ("ReadEnvStr", &|script| script.run(27, &[31, 1, 1])),
        ("Pop", &|script| script.pop(31)),
    ];
    for &(case, change) in changes {
        assert_eq!(paths(change), "$_OUTDIR/Deep/a.txt", "{case}");
    }
}

/// The script keeps a folder on the stack, reads another one from the
/// registry, and has a function that nothing calls.
#[test]
fn a_compiled_script_with_changed_folders_and_an_unused_function_says_what_it_knows() {
    let file = TempArchive::new(reference!("folders.bin"));
    let doc = read(&file, &Default::default()).unwrap();
    let names: Vec<_> = doc.entries.iter().map(|e| &*e.name.display).collect();
    assert_eq!(
        names,
        [
            "Installer data/Header.bin",
            "Installer data/Block at 0.bin",
            "Guides/First.txt",
            "$TEMP/Helper/Second.txt",
            "Guides/Read me.txt",
            "$OUTDIR/Extra.txt",
        ]
    );
    assert_eq!(
        bytes(&doc, "Installer data/Block at 0.bin"),
        b"No instruction writes this data.\n"
    );
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    let removed = fact(&doc, "Unused functions").unwrap();
    assert!(removed.contains("Installer data"), "{removed}");
    let used = read(
        &TempArchive::new(reference!("script.bin")),
        &Default::default(),
    )
    .unwrap();
    assert_eq!(fact(&used, "Unused functions"), None);
}

/// The installer copies its own program, with the place of its signature,
/// into the uninstaller.
#[test]
fn the_uninstaller_of_a_signed_installer_opens_without_that_signature() {
    let plain = reference!("script.bin");
    let field = certificate_field(plain);
    let signed = |at: usize, padding: usize| {
        let mut data = [plain, &vec![0; padding], &[7; 64]].concat();
        data[field..field + 4].copy_from_slice(&(at as u32).to_le_bytes());
        data[field + 4..field + 8].copy_from_slice(&64_u32.to_le_bytes());
        data
    };
    let end = plain.len().next_multiple_of(8);
    let file = TempArchive::new(&signed(end, end - plain.len()));
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(
        fact(&doc, "Authenticode signature").unwrap(),
        "Present, not checked (64 bytes after the installer data)"
    );
    let uninstaller = bytes(&doc, "Uninstall.exe");
    let naming = |at: u32| {
        let mut data = uninstaller.clone();
        data[field..field + 4].copy_from_slice(&at.to_le_bytes());
        data
    };
    for (case, data) in [
        ("as it is", &uninstaller),
        ("a place in the data", &naming(1024)),
        ("a place behind the file", &naming(1 << 20)),
    ] {
        let file = TempArchive::new(data);
        let inner =
            read(&file, &Default::default()).unwrap_or_else(|error| panic!("{case}: {error:?}"));
        assert_eq!(fact(&inner, "Installer CRC32").unwrap(), "Correct");
        assert_eq!(fact(&inner, "Data after the installer"), None);
        let signature = fact(&inner, "Authenticode signature").unwrap();
        assert!(signature.contains("not in this file"), "{signature}");
        assert_eq!(bytes(&inner, "Third.txt"), THIRD.repeat(4));
    }
    // An installer keeps its signature, so there it is damage.
    let result = read(
        &TempArchive::new(&signed(end + 4096, 0)),
        &Default::default(),
    );
    assert!(matches!(result, Err(ArchiveError::InvalidArchive(_))));
}
