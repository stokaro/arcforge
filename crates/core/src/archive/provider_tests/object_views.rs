//! Data-only objects and resource libraries from research/object-fixtures.
use super::*;

macro_rules! reference {
    ($file:literal) => {
        include_bytes!(concat!(
            "../../../../../tests/fixtures/object-views/",
            $file
        ))
        .as_slice()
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

#[test]
fn executable_resources_keep_raw_bytes_languages_and_named_ids_separate_from_exports() {
    for original in [
        reference!("library32.bin"),
        reference!("library64.bin"),
        reference!("program.bin"),
        reference!("native.bin"),
    ] {
        let file = TempArchive::new(original);
        let doc = read(&file, &Default::default()).unwrap();
        assert_eq!(doc.capabilities().format.id, "pe");
        assert!(!doc.capabilities().format.write);
        assert_eq!(bytes(&doc, "Resources/RCDATA/106/1033.bin"), b"Notes\n");
        assert_eq!(bytes(&doc, "Resources/RCDATA/106/1036.bin"), b"Carnet\n");
        assert_eq!(bytes(&doc, "Resources/RCDATA/NOTES/1036.bin"), b"Notes\n");
        assert_eq!(bytes(&doc, "Resources/197/107/1033.bin"), b"Other\n");
        assert_eq!(
            bytes(&doc, "Resources/BITMAP/103/1033.bin"),
            &reference!("card.bmp")[14..]
        );
        assert_eq!(
            bytes(&doc, "Resources/ICON/1/1033.bin"),
            &reference!("badge.ico")[22..]
        );
        assert_eq!(
            bytes(&doc, "Resources/MANIFEST/108/1033.bin"),
            b"<assembly/>\n"
        );
        assert_eq!(bytes(&doc, "Resources/MENU/104/1033.bin").len(), 20);
        assert_eq!(bytes(&doc, "Resources/DIALOG/105/1033.bin").len(), 84);
        assert_eq!(
            bytes(&doc, "Converted/GROUP_ICON/101/1033.ico"),
            reference!("badge.ico")
        );
        assert_eq!(
            bytes(&doc, "Converted/GROUP_CURSOR/102/1033.cur"),
            reference!("dot.cur")
        );
        assert_eq!(
            bytes(&doc, "Converted/BITMAP/103/1033.bmp"),
            reference!("card.bmp")
        );
        let strings = String::from_utf8(bytes(&doc, "Converted/STRING/63/1033.txt")).unwrap();
        assert!(
            strings.contains("1001") && strings.contains("Paper & ink") && strings.contains("1007")
        );
        let version = String::from_utf8(bytes(&doc, "Converted/VERSION/109/1033.txt")).unwrap();
        assert!(version.contains("4.3.2.1"));
        assert_eq!(bytes(&doc, "Sections/1 .rsrc"), &original[512..]);
        let out = file.directory.join("out");
        let done = extract_archive(
            &doc,
            &ExtractionSelection::All,
            &out,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(done.status, ExtractionStatus::Completed);
        verify_pe_pairs(&doc, original, &out);
        for item in &doc.entries {
            if !item.is_directory {
                assert_eq!(
                    fs::read(out.join(&item.name.display)).unwrap(),
                    bytes(&doc, &item.name.display)
                );
            }
        }
        let again = read(&file, &Default::default()).unwrap();
        assert_eq!(doc.metadata_revision, again.metadata_revision);
        let index = |listing: &ArchiveSnapshot| {
            listing
                .entries
                .iter()
                .map(|e| (e.id, e.name.display.clone(), e.size, e.local_header_offset))
                .collect::<Vec<_>>()
        };
        assert_eq!(index(&doc), index(&again));
        assert_eq!(fs::read(&file.path).unwrap(), original);
    }
}

#[test]
fn elf_coff_mach_and_te_sections_point_at_the_original_bytes() {
    for (sample, name, count) in [
        (reference!("linux.bin"), ".data", 1),
        (reference!("linux32.bin"), ".data", 1),
        (reference!("windows.bin"), ".data", 1),
        (reference!("silicon.bin"), "__data", 1),
        (reference!("universal.bin"), "__data", 2),
        (reference!("te.bin"), ".rsrc", 1),
    ] {
        let file = TempArchive::new(sample);
        let doc = read(&file, &Default::default()).unwrap();
        assert_eq!(doc.capabilities().format.id, "object-files");
        let names = doc
            .entries
            .iter()
            .filter(|item| item.name.display.ends_with(name))
            .collect::<Vec<_>>();
        assert_eq!(names.len(), count);
        for item in names {
            let at = item.local_header_offset as usize;
            let data = bytes(&doc, &item.name.display);
            assert_eq!(data, &sample[at..at + data.len()]);
            if name == ".rsrc" {
                assert_eq!(data, &reference!("library64.bin")[512..]);
            } else {
                assert_eq!(data, b"ArcForge archive sample\n");
            }
        }
    }
}

#[test]
fn object_views_hold_the_open_file_and_obey_limits() {
    let file = TempArchive::new(reference!("library64.bin"));
    for limits in [
        ArchiveLimits {
            max_entries: 2,
            ..Default::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 512,
            ..Default::default()
        },
        ArchiveLimits {
            max_read_bytes: 300,
            ..Default::default()
        },
        ArchiveLimits {
            operation_timeout: Duration::ZERO,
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
        .find(|e| e.name.display.ends_with(".ico"))
        .unwrap()
        .id;
    let cancel = CancellationToken::new();
    let small = ArchiveLimits {
        max_preview_bytes: 100,
        ..Default::default()
    };
    assert!(preview_entry(&doc, id, &small, &cancel).is_err());
    let canceled = CancellationToken::new();
    canceled.cancel();
    assert!(matches!(
        preview_entry(&doc, id, &Default::default(), &canceled),
        Err(ArchiveError::Cancelled)
    ));
    fs::write(&file.path, b"changed").unwrap();
    assert!(matches!(
        preview_entry(&doc, id, &Default::default(), &cancel),
        Err(ArchiveError::SourceChanged)
    ));
}

fn number(b: &mut [u8], at: usize, n: u32) {
    b[at..at + 4].copy_from_slice(&n.to_le_bytes());
}

fn rejected(b: &[u8]) {
    let file = TempArchive::new(b);
    assert!(
        matches!(
            read(&file, &Default::default()),
            Err(ArchiveError::InvalidArchive(_))
        ),
        "expected the object reader to reject the malformed range"
    )
}

#[test]
fn section_directory_and_leaf_ranges_must_fit_without_recursion_or_overlap() {
    for (field, invalid) in [
        (384 + 20, 256), // A section covers the PE header.
        (384 + 16, u32::MAX),
        (532, 0x80000000), // The type directory points to itself.
        (532, 0x80000078), // Overlapping subdirectories.
        (532, 0xfffffff0),
        (940, 0x80000070), // A fourth level.
        (940, 0x0013ffff),
        (1240, 0x1000),                  // Resource data in the directory.
        (1244, u32::MAX),                // Outside the section.
        (1352, 0x1000 + 5248 - 512 + 1), // Two distinct resources intersect.
    ] {
        let mut b = reference!("library64.bin").to_vec();
        number(&mut b, field, invalid);
        rejected(&b);
    }
    let mut fat = reference!("universal.bin").to_vec();
    let first = fat[16..20].to_vec();
    fat[36..40].copy_from_slice(&first);
    rejected(&fat);
    let mut linux = reference!("linux.bin").to_vec();
    linux[40..48].copy_from_slice(&u64::MAX.to_le_bytes());
    rejected(&linux);
    let mut te = reference!("te.bin").to_vec();
    number(&mut te, 40 + 20, 0);
    rejected(&te);
    let mut win = reference!("windows.bin").to_vec();
    number(&mut win, 20 + 40 + 20, 10);
    rejected(&win);
    let mut thin = reference!("silicon.bin").to_vec();
    number(&mut thin, 36, 0);
    rejected(&thin);
}

#[test]
fn duplicate_names_are_retained_by_entry_id_and_cannot_create_subpaths() {
    let mut b = reference!("library64.bin").to_vec();
    number(&mut b, 1112, 1033);
    b[1466..1476].copy_from_slice(b".\0.\0/\0x\0:\0");
    let file = TempArchive::new(&b);
    let doc = read(&file, &Default::default()).unwrap();
    let mut found = Vec::new();
    for row in &doc.entries {
        if row.name.display == "Resources/RCDATA/106/1033.bin" {
            assert!(row.warnings.iter().any(|w| w.contains("entry by ID")));
            found.push(
                preview_entry(&doc, row.id, &Default::default(), &CancellationToken::new())
                    .unwrap()
                    .bytes,
            );
        }
    }
    assert_eq!(found, [b"Notes\n".to_vec(), b"Carnet\n".to_vec()]);
    assert_eq!(
        bytes(&doc, "Resources/RCDATA/..%2Fx%3A/1036.bin"),
        b"Notes\n"
    );
}

#[test]
fn generated_headers_cost_output_and_only_read_the_original_images() {
    let file = TempArchive::new(reference!("library32.bin"));
    let doc = read(&file, &Default::default()).unwrap();
    let ico = doc
        .entries
        .iter()
        .find(|row| row.name.display.ends_with(".ico"))
        .unwrap();
    let cancel = CancellationToken::new();
    let limits = StreamLimits {
        max_read_bytes: 1128,
        max_total_bytes: 1150,
        ..Default::default()
    };
    let mut stream = begin_stream(&doc, &limits, &cancel).unwrap();
    stream.preflight_entries(&mut [ico.id].into_iter()).unwrap();
    let mut output = Vec::new();
    let copied = stream.copy_entry(ico.id, &mut output, &mut |_| {}).unwrap();
    assert!(!copied.crc32_verified);
    assert_eq!(output, reference!("badge.ico"));
    let totals = stream.finish().unwrap();
    assert_eq!((totals.bytes_read, totals.bytes_written), (1128, 1150));
    for limits in [
        StreamLimits {
            max_total_bytes: 1149,
            ..limits.clone()
        },
        StreamLimits {
            max_read_bytes: 1127,
            ..limits.clone()
        },
    ] {
        let mut stream = begin_stream(&doc, &limits, &cancel).unwrap();
        assert!(matches!(
            stream.preflight_entries(&mut [ico.id].into_iter()),
            Err(ArchiveError::LimitExceeded(_))
        ));
        assert_eq!(stream.totals().bytes_read, 0);
        assert!(stream.finish().is_err());
    }
}

#[test]
fn changed_overlay_length_changes_the_revision_and_a_long_dos_stub_is_probed() {
    let b = reference!("library64.bin");
    let mut moved = b[..120].to_vec();
    moved.extend([0; 512]);
    moved.extend_from_slice(&b[120..]);
    number(&mut moved, 60, 632);
    number(&mut moved, 632 + 24 + 60, 1024);
    number(&mut moved, 384 + 512 + 20, 1024);
    let file = TempArchive::new(&moved);
    let before = read(&file, &Default::default()).unwrap();
    assert_eq!(
        bytes(&before, "Converted/BITMAP/103/1033.bmp"),
        reference!("card.bmp")
    );
    OpenOptions::new()
        .append(true)
        .open(&file.path)
        .unwrap()
        .write_all(b"added")
        .unwrap();
    let after = read(&file, &Default::default()).unwrap();
    assert_eq!(bytes(&after, "Overlay.bin"), b"added");
    assert_ne!(before.metadata_revision, after.metadata_revision);
}

#[test]
fn a_certificate_range_is_preserved_in_the_overlay_and_does_not_authorize_edits() {
    let mut b = reference!("program.bin").to_vec();
    let table = 120 + 24 + 112 + 4 * 8;
    let at = b.len() as u32;
    number(&mut b, table, at);
    number(&mut b, table + 4, 16);
    let record = b"\x10\x00\x00\x00\x00\x02\x02\x00testdata";
    b.extend(record);
    let file = TempArchive::new(&b);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(bytes(&doc, "Overlay.bin"), record);
    assert!(!doc.capabilities().format.write);
    number(&mut b, table, at + 8);
    rejected(&b);
}

fn budget() -> TraversalBudget {
    TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new())
}

#[test]
fn executable_stays_default_and_the_checked_embedded_zip_has_its_own_identity() {
    let mut b = reference!("program.bin").to_vec();
    b.extend(b"PK\x03\x04 decoy PK\x05\x06");
    let registry = registry::builtin_registry();
    let limits = ArchiveLimits::default();
    let decoy = TempArchive::new(&b);
    let choices = registry.detect(&decoy.path, &budget(), &limits).unwrap();
    assert_eq!(choices.interpretations.len(), 1);
    let offset = b.len();
    let zip = zip_fixture(&[EntryFixture::stored(b"greeting.txt", b"Hello\n")], b"").bytes;
    b.extend(&zip);
    let file = TempArchive::new(&b);
    let choices = registry.detect(&file.path, &budget(), &limits).unwrap();
    assert_eq!(choices.interpretations[choices.default.unwrap()].id, "pe@0");
    let id = format!("zip@{offset}");
    assert!(choices.interpretations.iter().any(|i| i.id == id));
    let defaults = FilenamePolicy::default();
    let budget = budget();
    let mut open = OpenRequest::new(&defaults, &limits, &budget);
    open.open_as = Some(&id);
    let inner = registry.open_request(&file.path, &open).unwrap();
    assert_eq!(bytes(&inner, "greeting.txt"), b"Hello\n");
    assert!(!inner.capabilities().supports(ArchiveCapability::Rename));
    assert_eq!(read(&file, &limits).unwrap().capabilities().format.id, "pe");
}

#[test]
fn two_checked_zip_end_records_leave_both_choices_and_the_executable_default() {
    let mut b = reference!("program.bin").to_vec();
    let tail = zip_fixture(&[EntryFixture::stored(b"second", b"2")], b"").bytes;
    let zip = zip_fixture(&[EntryFixture::stored(b"first", b"1")], &tail).bytes;
    let first = b.len();
    b.extend(&zip);
    let last = b.len() - tail.len();
    let file = TempArchive::new(&b);
    let choices = registry::builtin_registry()
        .detect(&file.path, &budget(), &Default::default())
        .unwrap();
    assert_eq!(choices.interpretations[choices.default.unwrap()].id, "pe@0");
    let offsets = choices
        .interpretations
        .iter()
        .filter(|i| i.format == "zip")
        .map(|i| i.offset)
        .collect::<BTreeSet<_>>();
    assert_eq!(offsets, BTreeSet::from([first as u64, last as u64]));

    for (offset, name, data) in [(first, "first", b"1"), (last, "second", b"2")] {
        let defaults = FilenamePolicy::default();
        let limits = ArchiveLimits::default();
        let budget = budget();
        let mut open = OpenRequest::new(&defaults, &limits, &budget);
        let id = format!("zip@{offset}");
        open.open_as = Some(&id);
        let inner = registry::builtin_registry()
            .open_request(&file.path, &open)
            .unwrap();
        assert_eq!(bytes(&inner, name), data);
    }
}

#[test]
fn a_program_may_have_a_zip_even_with_a_32_bit_mach_header() {
    let mut b = reference!("intel32.bin").to_vec();
    let offset = b.len();
    let id = format!("zip@{offset}");
    b.extend(zip_fixture(&[EntryFixture::stored(b"note", b"hello")], b"").bytes);
    let file = TempArchive::new(&b);
    let defaults = FilenamePolicy::default();
    let limits = ArchiveLimits::default();
    let budget = budget();
    let mut open = OpenRequest::new(&defaults, &limits, &budget);
    let registry = registry::builtin_registry();
    assert_eq!(
        registry
            .open_request(&file.path, &open)
            .unwrap()
            .capabilities()
            .format
            .id,
        "object-files"
    );
    open.open_as = Some(&id);
    let doc = registry.open_request(&file.path, &open).unwrap();
    assert_eq!(bytes(&doc, "note"), b"hello");
}

#[test]
fn magic_alone_cannot_displace_a_checked_payload_in_a_program_stub() {
    let zip = zip_fixture(&[EntryFixture::stored(b"note", b"hello")], b"").bytes;
    for (header, offset) in [
        (b"MZ".as_slice(), 128),
        (b"MZ".as_slice(), 640),
        (
            b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0\x02\0\x3e\0".as_slice(),
            0,
        ),
        (
            b"\xcf\xfa\xed\xfe\x0c\0\0\x01\0\0\0\0\x02\0\0\0".as_slice(),
            0,
        ),
    ] {
        let mut stub = vec![0x5b; 1024];
        stub[..header.len()].copy_from_slice(header);
        if offset != 0 {
            number(&mut stub, 60, offset);
            stub[offset as usize..offset as usize + 4].copy_from_slice(b"PE\0\0");
        }
        let plain = TempArchive::new(&stub);
        assert!(matches!(
            read(&plain, &Default::default()),
            Err(ArchiveError::Unsupported(_))
        ));
        stub.extend(&zip);
        let file = TempArchive::new(&stub);
        let opened = read(&file, &Default::default()).unwrap();
        assert_eq!(bytes(&opened, "note"), b"hello");
        assert!(
            opened
                .location
                .as_ref()
                .unwrap()
                .current()
                .unwrap()
                .alternatives
                .is_empty()
        );
    }
}

#[test]
fn a_sectionless_elf_keeps_the_checked_zip_default_and_the_explicit_error() {
    let mut b = reference!("linux.bin").to_vec();
    b[40..48].fill(0);
    b[60..64].fill(0);
    b.extend(zip_fixture(&[EntryFixture::stored(b"note", b"hello")], b"").bytes);
    let file = TempArchive::new(&b);
    let limits = ArchiveLimits::default();
    let policy = FilenamePolicy::default();
    let budget = budget();
    let mut open = OpenRequest::new(&policy, &limits, &budget);
    let registry = registry::builtin_registry();
    let doc = registry.open_request(&file.path, &open).unwrap();
    assert_eq!(bytes(&doc, "note"), b"hello");
    open.open_as = Some("object-files@0");
    assert!(matches!(
        registry.open_request(&file.path, &open),
        Err(ArchiveError::Unsupported(_))
    ));
}

#[test]
fn zero_fill_and_empty_mach_sections_cost_no_listed_entries() {
    let file = TempArchive::new(reference!("silicon.bin"));
    let doc = read(
        &file,
        &ArchiveLimits {
            max_entries: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(doc.entries.len(), 1);
    assert_eq!(
        bytes(&doc, "Sections/1 __data"),
        b"ArcForge archive sample\n"
    );
}

#[test]
fn windows_device_names_and_long_resource_names_remain_exportable() {
    for name in ["AUX.X".to_owned(), "é".repeat(90)] {
        let mut b = reference!("library64.bin").to_vec();
        let data = name
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        let at = b.len();
        b.extend(((data.len() / 2) as u16).to_le_bytes());
        b.extend(&data);
        let size = (b.len() - 512) as u32;
        number(&mut b, 384 + 16, size);
        number(&mut b, 384 + 8, size);
        number(&mut b, 120 + 24 + 112 + 20, size);
        number(&mut b, 512 + 0x100 + 16, 0x80000000 + (at as u32 - 512));
        let file = TempArchive::new(&b);
        let doc = read(&file, &Default::default()).unwrap();
        let item = doc
            .entries
            .iter()
            .find(|e| e.raw_name_hex == hex(&data))
            .unwrap();
        let out = file.directory.join("portable");
        let done = extract_archive(
            &doc,
            &ExtractionSelection::All,
            &out,
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(done.status, ExtractionStatus::Completed);
        assert_eq!(fs::read(out.join(&item.name.display)).unwrap(), b"Notes\n");
    }
}

#[test]
fn coff_resolves_long_section_names_only_inside_its_string_table() {
    let b = reference!("long.bin");
    let file = TempArchive::new(b);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(
        bytes(&doc, "Sections/4 .notes_extra"),
        b"ArcForge archive sample\n"
    );
    let mut bad = b.to_vec();
    bad[140..148].copy_from_slice(b"/9999999");
    rejected(&bad);
    rejected(&b[..b.len() - 1]);
}

fn exported_row<'a>(doc: &'a ArchiveSnapshot, path: &str) -> &'a ArchiveEntry {
    doc.entries
        .iter()
        .find(|row| row.name.display == path)
        .unwrap_or_else(|| panic!("missing export {path}"))
}

fn verify_pe_pairs(doc: &ArchiveSnapshot, original: &[u8], out: &Path) {
    for (resource, extension, operation, expected) in [
        (
            "GROUP_ICON/101",
            "ico",
            "ICO directory with original icon images",
            reference!("badge.ico"),
        ),
        (
            "BITMAP/103",
            "bmp",
            "BMP file header plus original bitmap",
            reference!("card.bmp"),
        ),
        (
            "STRING/63",
            "txt",
            "UTF-16 string table to numbered UTF-8 text",
            b"1001\t\"Paper & ink\"\n1007\t\"Line two\"\n".as_slice(),
        ),
        (
            "VERSION/109",
            "txt",
            "Fixed version fields to UTF-8 text",
            b"File version 4.3.2.1\nProduct version 4.3.2.1\n".as_slice(),
        ),
    ] {
        let raw = exported_row(doc, &format!("Resources/{resource}/1033.bin"));
        let converted = exported_row(doc, &format!("Converted/{resource}/1033.{extension}"));
        assert_ne!(raw.id, converted.id);
        let at = raw.local_header_offset as usize;
        assert_eq!(
            fs::read(out.join(&raw.name.display)).unwrap(),
            &original[at..at + raw.size as usize]
        );
        assert!(
            !entry_properties(doc, raw)
                .format_details
                .iter()
                .any(|d| d.label == "Transformation")
        );
        let properties = entry_properties(doc, converted);
        let field = |key| {
            properties
                .format_details
                .iter()
                .find(|d| d.label == key)
                .unwrap_or_else(|| panic!("missing {key} for {resource}"))
                .value
                .as_str()
        };
        assert_eq!(field("Transformation"), operation);
        assert_eq!(
            field("Original resource"),
            format!("Entry {} at byte {at}", raw.id)
        );
        let result = fs::read(out.join(&converted.name.display)).unwrap();
        assert_eq!(result, expected, "{resource}");
        if extension == "ico" {
            let image = exported_row(doc, "Resources/ICON/1/1033.bin");
            assert_eq!(field("Image entries"), image.id.to_string());
            assert_eq!(
                &result[22..],
                fs::read(out.join(&image.name.display)).unwrap()
            );
        } else if extension == "bmp" {
            assert_eq!(
                &result[14..],
                fs::read(out.join(&raw.name.display)).unwrap()
            );
        }
    }
}

macro_rules! game_sample {
    ($file:literal) => {
        include_bytes!(concat!(
            "../../../../../research/game-archives/fixtures/",
            $file
        ))
        .as_slice()
    };
}

fn verify_raw_exports(
    file: &TempArchive,
    doc: &ArchiveSnapshot,
    original: &[u8],
    expected: &[(&str, &[u8])],
) {
    assert!(
        !doc.capabilities()
            .format
            .operations
            .contains(&ArchiveCapability::TransformedExport)
    );
    assert_eq!(doc.entries.len(), expected.len());
    let out = file.directory.join("out");
    let report = extract_archive(
        doc,
        &ExtractionSelection::All,
        &out,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    let mut ids = BTreeSet::new();
    for &(path, input) in expected {
        let row = exported_row(doc, path);
        assert!(ids.insert(row.id));
        let at = row.local_header_offset as usize;
        assert_eq!(row.size, input.len() as u64);
        assert_eq!(&original[at..at + input.len()], input, "{path}");
        assert_eq!(bytes(doc, path), input, "{path}");
        assert_eq!(fs::read(out.join(path)).unwrap(), input, "{path}");
        assert!(
            !entry_properties(doc, row)
                .format_details
                .iter()
                .any(|d| d.label == "Transformation")
        );
    }
    assert_eq!(fs::read(&file.path).unwrap(), original);
}

#[test]
fn game_exports_preserve_the_stored_resources_and_never_advertise_conversions() {
    let inputs = [
        (
            "text/readme.txt",
            "readme.40.lmp",
            game_sample!("inputs/text/readme.txt"),
        ),
        (
            "sound/tone.wav",
            "tone.40.lmp",
            game_sample!("inputs/sound/tone.wav"),
        ),
        (
            "art/pixels.tga",
            "pixels.40.lmp",
            game_sample!("inputs/art/pixels.tga"),
        ),
        (
            "data/big.bin",
            "big.40.lmp",
            game_sample!("inputs/data/big.bin"),
        ),
    ];
    for original in [
        game_sample!("quake.pak"),
        game_sample!("quake.wad"),
        game_sample!("goldsrc.wad"),
    ] {
        let file = TempArchive::new(original);
        let doc = read(&file, &Default::default()).unwrap();
        assert_eq!(doc.capabilities().format.id, "quake-pak");
        let mut expected = inputs
            .iter()
            .map(|&(pak, wad, data)| {
                (
                    if original.starts_with(b"PACK") {
                        pak
                    } else {
                        wad
                    },
                    data,
                )
            })
            .collect::<Vec<_>>();
        if original.starts_with(b"WAD3") {
            // The synthetic 16x16 miptexture includes all levels and its palette.
            let start = 12 + inputs.iter().map(|i| i.2.len()).sum::<usize>();
            let texture = &original[start..start + 1150];
            assert_eq!(&texture[..6], b"bricks");
            expected.push(("bricks.43.lmp", texture));
        }
        verify_raw_exports(&file, &doc, original, &expected);
        let reopened = read(&file, &Default::default()).unwrap();
        assert_eq!(doc.metadata_revision, reopened.metadata_revision);
        for row in &doc.entries {
            assert_eq!(exported_row(&reopened, &row.name.display).id, row.id);
        }
    }
}

#[test]
fn game_exports_validate_the_directory_and_payload_ranges_before_listing() {
    let pak = game_sample!("quake.pak");
    let table = pak.len() - 4 * 64;
    let wad = game_sample!("goldsrc.wad");
    let rows = wad.len() - 5 * 32;
    for (source, at, patch) in [
        (pak, table, b"../".as_slice()),
        (pak, table, b"/"),
        (pak, table, b"a\\"),
        (pak, table + 56, &0u32.to_le_bytes()),
        (pak, table + 56, &(table as u32).to_le_bytes()),
        (wad, rows + 32, &12u32.to_le_bytes()),
        (wad, rows + 8, &3u32.to_le_bytes()),
        (wad, rows + 16, b"a/"),
    ] {
        let mut bad = source.to_vec();
        bad[at..at + patch.len()].copy_from_slice(patch);
        assert!(
            matches!(
                read(&TempArchive::new(&bad), &Default::default()),
                Err(ArchiveError::InvalidArchive(_))
            ),
            "at {at}"
        );
    }
    assert!(matches!(
        read(
            &TempArchive::new(game_sample!("bad-pak-size.pak")),
            &Default::default()
        ),
        Err(ArchiveError::InvalidArchive(_))
    ));
    let mut compressed = wad.to_vec();
    compressed[rows + 13] = 1;
    assert!(
        matches!(read(&TempArchive::new(&compressed),&Default::default()), Err(ArchiveError::Unsupported(reason)) if reason.contains("WAD"))
    );
    for limits in [
        ArchiveLimits {
            max_entries: 2,
            ..Default::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 90,
            ..Default::default()
        },
    ] {
        assert!(matches!(
            read(&TempArchive::new(pak), &limits),
            Err(ArchiveError::LimitExceeded(_))
        ));
    }
    // A Git pack starts with the same four letters and a big-endian version.
    assert!(!views::ObjectProvider::Automatic.recognizes(b"PACK\0\0\0\x02\0\0\0\x01"));
}

#[cfg(unix)]
#[test]
fn a_pak_directory_at_32_or_48_mib_is_told_from_a_git_pack_by_its_first_row() {
    let mut row = b"data/a.bin".to_vec();
    row.resize(56, 0);
    row.extend(12u32.to_le_bytes());
    row.extend(5u32.to_le_bytes());
    let mut unsafe_name = row.clone();
    unsafe_name[..3].copy_from_slice(b"../");
    let mut leftover = row.clone();
    leftover[20] = b'x';
    for start in [0x0200_0000u32, 0x0300_0000] {
        for (directory, is_pak) in [
            (row.as_slice(), true),
            (unsafe_name.as_slice(), false),
            (leftover.as_slice(), false),
            (&[0x9c; 64], false),
        ] {
            let mut head = b"PACK".to_vec();
            head.extend(start.to_le_bytes());
            head.extend(64u32.to_le_bytes());
            head.extend(b"hello");
            let file = TempArchive::new(&head);
            let mut out = OpenOptions::new().write(true).open(&file.path).unwrap();
            out.seek(SeekFrom::Start(start.into())).unwrap();
            out.write_all(directory).unwrap();
            drop(out);
            let opened = read(&file, &Default::default());
            if is_pak {
                let doc = opened.unwrap();
                assert_eq!(doc.capabilities().format.id, "quake-pak");
                assert_eq!(bytes(&doc, "data/a.bin"), b"hello");
            } else {
                assert!(
                    matches!(&opened, Err(ArchiveError::Unsupported(_))),
                    "{start:#x}: {:?}",
                    opened.err()
                );
            }
        }
    }
}

#[cfg(unix)]
#[test]
fn game_exports_read_past_four_gib_without_buffering_the_gap() {
    // The byte offset is a 32-bit field. The end of its span is not.
    let mut pak = b"PACK".to_vec();
    pak.extend(12u32.to_le_bytes());
    pak.extend(64u32.to_le_bytes());
    pak.extend(b"data/high.bin");
    pak.resize(68, 0);
    pak.extend((u32::MAX - 1).to_le_bytes());
    pak.extend(5u32.to_le_bytes());
    let file = TempArchive::new(&pak);
    let mut out = OpenOptions::new().write(true).open(&file.path).unwrap();
    out.seek(SeekFrom::Start(u64::from(u32::MAX) - 1)).unwrap();
    out.write_all(b"hello").unwrap();
    drop(out);
    let doc = read(&file, &Default::default()).unwrap();
    assert_eq!(doc.entries[0].local_header_offset, u64::from(u32::MAX) - 1);
    assert_eq!(bytes(&doc, "data/high.bin"), b"hello");
}

const STORED_PDF: &[u8] =
    include_bytes!("../../../../../research/documents-debug-media/fixtures/stored-files.pdf");

fn attachments(
    file: &TempArchive,
    limits: &ArchiveLimits,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let policy = FilenamePolicy::default();
    let budget = budget();
    let mut request = OpenRequest::new(&policy, limits, &budget);
    request.open_as = Some("pdf");
    registry::builtin_registry().open_request(&file.path, &request)
}

#[test]
fn pdf_exports_only_named_streams_by_declared_length_on_explicit_open() {
    let file = TempArchive::new(STORED_PDF);
    let limits = ArchiveLimits::default();
    assert!(read(&file, &limits).is_err());
    let doc = attachments(&file, &limits).unwrap();
    assert_eq!(doc.capabilities().format.id, "pdf");
    verify_raw_exports(
        &file,
        &doc,
        STORED_PDF,
        &[
            ("part.bin", b"\x00\xff\x10\x0a\x01"),
            ("readme.txt", b"Keep\nendstream\nendobj\nthese lines.\n"),
        ],
    );
    let again = attachments(&file, &limits).unwrap();
    for (name, reference) in [("part.bin", "9 0 R"), ("readme.txt", "10 0 R")] {
        let row = exported_row(&doc, name);
        assert!(
            entry_properties(&doc, row)
                .format_details
                .iter()
                .any(|d| d.label == "Embedded file" && d.value == reference)
        );
        assert_eq!(row.id, exported_row(&again, name).id);
    }
    for limits in [
        ArchiveLimits {
            max_entries: 1,
            ..Default::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 64,
            ..Default::default()
        },
        ArchiveLimits {
            max_read_bytes: 24,
            ..Default::default()
        },
    ] {
        assert!(matches!(
            attachments(&file, &limits),
            Err(ArchiveError::LimitExceeded(_))
        ));
    }
}

fn patch_attachment(needle: &[u8], replacement: &[u8]) -> TempArchive {
    let mut data = STORED_PDF.to_vec();
    let offset = data
        .windows(needle.len())
        .position(|w| w == needle)
        .unwrap();
    assert!(needle.len() >= replacement.len());
    data[offset..offset + needle.len()].fill(b' ');
    data[offset..offset + replacement.len()].copy_from_slice(replacement);
    TempArchive::new(&data)
}

#[test]
fn pdf_exports_fail_closed_on_invalid_or_unsupported_objects() {
    for (needle, replacement) in [
        (b"5 0 R 6 0 R".as_slice(), b"4 0 R".as_slice()),
        (b"5 0 R 6 0 R", b"5 0 R 5 0 R"),
        (b"9 0 obj", b"9 1 obj"),
        (b"/Size 5", b"/Size 4"),
        (b"13 0 obj\n35", b"13 0 obj\n05"),
        (b"13 0 obj\n35", b"13 0 obj\n()"),
        (b"/Length 13 0 R", b"/Length 10 0 R"),
        (b"/Size 13 0 R", b"/Size 14 0 R"),
        (b"/F 9 0 R", b"/F 2 0 R"),
        (b"/F 9 0 R", b"/F 9 1 R"),
        (b"/Params << /Size 5 >>", b"/Filter /FlateDecode"),
        (b"/Params << /Size 5 >>", b"/F (external.bin)"),
        (b"/Params << /Size 5 >>", b"/Length 5"),
        (b"/Root 1 0 R", b"/Encrypt 1"),
        (b"startxref", b"startXref"),
    ] {
        let file = patch_attachment(needle, replacement);
        assert!(
            attachments(&file, &Default::default()).is_err(),
            "accepted {replacement:?}"
        );
    }
    let file = patch_attachment(b"part.bin", b"../x.bin");
    let doc = attachments(&file, &Default::default()).unwrap();
    assert_eq!(bytes(&doc, "..%2Fx.bin"), b"\x00\xff\x10\x0a\x01");
}

/// A document with one attachment list. Object 1 is the catalog and the
/// others follow in order.
fn pdf_document(names: &str, objects: &[Vec<u8>]) -> TempArchive {
    let catalog = format!("<< /Type /Catalog /Names << /EmbeddedFiles << /Names {names} >> >> >>");
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 2);
    for (i, body) in std::iter::once(catalog.as_bytes())
        .chain(objects.iter().map(Vec::as_slice))
        .enumerate()
    {
        table.push_str(&format!("{:010} 00000 n \n", out.len()));
        out.extend(format!("{} 0 obj\n", i + 1).bytes());
        out.extend(body);
        out.extend(b"\nendobj\n");
    }
    let start = out.len();
    out.extend(table.bytes());
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n",
            objects.len() + 2
        )
        .bytes(),
    );
    TempArchive::new(&out)
}

fn embedded_file(length: &str, payload: &[u8]) -> Vec<u8> {
    let mut out = format!("<< /Type /EmbeddedFile /Length {length} >>\nstream\n").into_bytes();
    out.extend(payload);
    out.extend(b"\nendstream");
    out
}

#[test]
fn pdf_attachment_bytes_do_not_count_as_metadata() {
    let limits = ArchiveLimits {
        max_metadata_bytes: 4096,
        ..Default::default()
    };
    // Around the read-ahead for the stream dictionary, and well past it.
    for size in [0, 9_000, 16_300, 16_384, 65_536] {
        let payload = (0..size).map(|i| (i % 251) as u8).collect::<Vec<_>>();
        let file = pdf_document(
            "[(a) << /F (a.bin) /EF << /F 2 0 R >> >>]",
            &[embedded_file(&size.to_string(), &payload)],
        );
        let doc = attachments(&file, &limits).unwrap();
        assert_eq!(bytes(&doc, "a.bin"), payload);
    }
}

#[test]
fn pdf_attachment_lists_and_names_can_be_separate_objects() {
    // The list is longer than the read-ahead for a stream dictionary.
    let count = 700;
    let list = (0..count)
        .map(|i| {
            format!(
                "(key{i:04}) << /F {} 0 R /EF << /F {} 0 R >> >> ",
                i * 2 + 3,
                i * 2 + 4
            )
        })
        .collect::<String>();
    let mut objects = vec![format!("[{list}]").into_bytes()];
    for i in 0..count {
        objects.push(format!("(file{i:04}.txt)").into_bytes());
        let payload = format!("attachment {i}");
        objects.push(embedded_file(
            &payload.len().to_string(),
            payload.as_bytes(),
        ));
    }
    let file = pdf_document("2 0 R", &objects);
    let doc = attachments(&file, &Default::default()).unwrap();
    assert_eq!(doc.entries.len(), count);
    assert_eq!(bytes(&doc, "file0000.txt"), b"attachment 0");
    assert_eq!(bytes(&doc, "file0699.txt"), b"attachment 699");
}
