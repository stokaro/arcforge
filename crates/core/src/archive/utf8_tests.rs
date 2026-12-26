//! Independent ZIP fixtures exercise intentional conversion and raw preservation.

use super::*;
use std::collections::BTreeMap;
use std::sync::Arc;

fn edits<'a>(removed: &'a BTreeSet<EntryId>, utf8: &'a Utf8Conversions) -> ArchiveEdits<'a> {
    // Callers supply explicit empty renames where the temporary lifetime matters.
    static RENAMES: std::sync::OnceLock<Renames> = std::sync::OnceLock::new();
    ArchiveEdits {
        removed,
        renamed: RENAMES.get_or_init(Renames::new),
        utf8,
        archive_comment: None,
        new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
        files: &crate::archive::NO_STAGED_FILES,
    }
}

fn open_with_encoding(file: &TempArchive, encoding: FilenameEncoding) -> ArchiveSnapshot {
    open_archive(
        &file.path,
        &FilenamePolicy {
            archive: FilenameChoice {
                encoding: Some(encoding),
                ..FilenameChoice::default()
            },
            ..FilenamePolicy::default()
        },
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

fn unicode_comment(raw: &[u8], value: &str) -> Vec<u8> {
    let mut field = unicode_path(raw, value);
    field[..2].copy_from_slice(&0x6375_u16.to_le_bytes());
    field
}

#[derive(Debug, PartialEq)]
struct RawRecord {
    local_header: Vec<u8>,
    local_name: Vec<u8>,
    local_extra: Vec<u8>,
    central_header: Vec<u8>,
    central_name: Vec<u8>,
    central_extra: Vec<u8>,
    comment: Vec<u8>,
    compressed: Vec<u8>,
}

// A small independent reader for the known classic fixtures. The central offset
// is normalized because raw-preserving rewrites necessarily relocate records.
fn raw_record(bytes: &[u8], id: usize, archive_comment_len: usize) -> RawRecord {
    fn short(bytes: &[u8], offset: usize) -> usize {
        usize::from(u16::from_le_bytes(
            bytes[offset..offset + 2].try_into().unwrap(),
        ))
    }
    fn long(bytes: &[u8], offset: usize) -> usize {
        u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize
    }
    let footer = bytes.len() - 22 - archive_comment_len;
    assert_eq!(&bytes[footer..footer + 4], b"PK\x05\x06");
    let mut central = long(bytes, footer + 16);
    for _ in 0..id {
        central += 46
            + short(bytes, central + 28)
            + short(bytes, central + 30)
            + short(bytes, central + 32);
    }
    assert_eq!(&bytes[central..central + 4], b"PK\x01\x02");
    let local = long(bytes, central + 42);
    assert_eq!(&bytes[local..local + 4], b"PK\x03\x04");
    let local_extra = local + 30 + short(bytes, local + 26);
    let data = local_extra + short(bytes, local + 28);
    let central_extra = central + 46 + short(bytes, central + 28);
    let comment = central_extra + short(bytes, central + 30);
    let mut central_header = bytes[central..central + 46].to_vec();
    central_header[42..46].fill(0);
    RawRecord {
        local_header: bytes[local..local + 30].to_vec(),
        local_name: bytes[local + 30..local_extra].to_vec(),
        local_extra: bytes[local_extra..data].to_vec(),
        central_header,
        central_name: bytes[central + 46..central_extra].to_vec(),
        central_extra: bytes[central_extra..comment].to_vec(),
        comment: bytes[comment..comment + short(bytes, central + 32)].to_vec(),
        compressed: bytes[data..data + long(bytes, central + 20)].to_vec(),
    }
}

#[test]
fn same_display_conversion_sets_both_efs_flags_and_preserves_unselected_raw_records() {
    let mut selected =
        EntryFixture::deflated(b"S\x9bren.txt", b"compressed payload stays identical");
    selected.descriptor = Some(true);
    selected.comment = b"ASCII comment".to_vec();
    let mut untouched = EntryFixture::stored(b"other-\x82.txt", b"untouched");
    untouched.comment = b"legacy \x82".to_vec();
    let archive_comment = b"EOCD \xff";
    let fixture = zip_fixture(&[selected, untouched], archive_comment);
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = open_with_encoding(&file, FilenameEncoding::Cp850);
    let cancel = CancellationToken::new();
    let removed = BTreeSet::new();
    let empty = Utf8Conversions::new();
    let plan = plan_utf8_conversion(
        &snapshot,
        edits(&removed, &empty),
        &BTreeSet::from([0]),
        CommentChoice::default(),
        &cancel,
    )
    .unwrap();
    assert_eq!(plan.rows.len(), 1);
    assert_eq!(plan.rows[0].name_before, "Søren.txt");
    assert_eq!(plan.rows[0].name_after, plan.rows[0].name_before);
    assert!(plan.rows[0].representation_changed);
    assert_eq!(plan.conversions[&0].name(), "Søren.txt");
    assert_eq!(plan.conversions[&0].comment(), "ASCII comment");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    let saved = save_archive_copy(
        &snapshot,
        edits(&removed, &plan.conversions),
        &file.directory.join("converted.zip"),
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap();
    assert_eq!(saved.report.entries_converted, 1);
    assert_eq!(saved.report.entries_renamed, 0);
    let output = fs::read(file.directory.join("converted.zip")).unwrap();
    let converted = raw_record(&output, 0, archive_comment.len());
    let original = raw_record(&fixture.bytes, 0, archive_comment.len());
    assert_eq!(converted.local_name, "Søren.txt".as_bytes());
    assert_eq!(converted.central_name, converted.local_name);
    assert_eq!(converted.local_header[6..8], (0x0808_u16).to_le_bytes());
    assert_eq!(converted.central_header[8..10], (0x0808_u16).to_le_bytes());
    assert_eq!(converted.compressed, original.compressed);
    assert_eq!(converted.comment, original.comment);
    assert_eq!(
        raw_record(&output, 1, archive_comment.len()),
        raw_record(&fixture.bytes, 1, archive_comment.len())
    );
    assert!(output.ends_with(archive_comment));
    assert_eq!(
        preview(&saved.snapshot, 0).bytes,
        b"compressed payload stays identical"
    );
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn selected_conversion_reports_unverified_metadata_on_a_retained_record() {
    let selected = EntryFixture::stored(b"S\x9bren.txt", b"selected");
    let retired = EntryFixture::stored(b"retired.txt", b"unselected");
    for (local, central) in [(true, false), (false, true), (true, true)] {
        let mut retained = retired.clone();
        retained.local_extra = Some(if local {
            vec![0xfe, 0xca, 1, 0, 42]
        } else {
            Vec::new()
        });
        if central {
            retained.extra = vec![0xef, 0xbe, 1, 0, 43];
        }
        let fixture = zip_fixture(&[selected.clone(), retained], b"raw archive comment");
        let file = TempArchive::new(&fixture.bytes);
        let snapshot = open_with_encoding(&file, FilenameEncoding::Cp850);
        let cancel = CancellationToken::new();
        let empty = Utf8Conversions::new();
        let selected_ids = BTreeSet::from([0]);
        let error = plan_utf8_conversion(
            &snapshot,
            edits(&BTreeSet::new(), &empty),
            &selected_ids,
            CommentChoice::default(),
            &cancel,
        )
        .expect_err("the conversion would have to retain the unverified field");
        let ArchiveError::Unsupported(detail) = error else {
            panic!("expected unsupported metadata, got {error}");
        };
        assert!(detail.contains("entry 1"), "{detail}");
        assert_eq!(detail.contains("local header"), local, "{detail}");
        assert_eq!(detail.contains("0xcafe"), local, "{detail}");
        assert_eq!(detail.contains("central header"), central, "{detail}");
        assert_eq!(detail.contains("0xbeef"), central, "{detail}");
        assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);

        let removed = BTreeSet::from([1]);
        let allowed = plan_utf8_conversion(
            &snapshot,
            edits(&removed, &empty),
            &selected_ids,
            CommentChoice::default(),
            &cancel,
        )
        .unwrap();
        let output = file.directory.join("converted.zip");
        let saved = save_archive_copy(
            &snapshot,
            edits(&removed, &allowed.conversions),
            &output,
            &StreamLimits::default(),
            &cancel,
        )
        .unwrap();
        assert_eq!(saved.snapshot.entries.len(), 1);
        assert_eq!(preview(&saved.snapshot, 0).bytes, b"selected");
        assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    }
}

#[test]
fn an_unchanged_conversion_can_be_inspected_without_a_supported_rewrite() {
    let mut selected = EntryFixture::stored("Søren.txt".as_bytes(), b"selected");
    selected.flags = 1 << 11;
    let mut retained = EntryFixture::stored(b"retained.txt", b"unselected");
    retained.extra = vec![0xfe, 0xca, 1, 0, 42];
    let fixture = zip_fixture(&[selected, retained], b"");
    let file = TempArchive::new(&fixture.bytes);
    let plan = plan_utf8_conversion(
        &file.open(),
        edits(&BTreeSet::new(), &Utf8Conversions::new()),
        &BTreeSet::from([0]),
        CommentChoice::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(!plan.rows[0].representation_changed);
    assert!(plan.conversions.is_empty());
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn conversion_uses_the_staged_disk_payload_instead_of_the_original_codec() {
    let mut selected = EntryFixture::stored(b"selected.txt", b"original");
    selected.method = 96;
    let fixture = zip_fixture(&[selected], b"keep comment");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let disk = file.directory.join("selected.txt");
    fs::write(&disk, b"replacement").unwrap();
    let cancel = CancellationToken::new();
    let mut removed = BTreeSet::new();
    let mut files = StagedFiles::new();
    let mut folders = NewFolders::new();
    let empty = Utf8Conversions::new();
    let selection = BTreeSet::from([0]);
    let error = plan_utf8_conversion(
        &snapshot,
        edits(&removed, &empty),
        &selection,
        CommentChoice::default(),
        &cancel,
    )
    .unwrap_err();
    assert!(matches!(error, ArchiveError::Unsupported(detail) if detail.contains("method 96")));
    let plan = plan_inputs(
        &snapshot,
        edits(&removed, &empty),
        &InputRequest {
            sources: &[disk],
            destination: "",
            mode: UpdateMode::AddReplace,
            filter: None,
        },
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    assert_eq!(plan.summary().replaced, 1);
    plan.stage(&mut removed, &mut files, &mut folders);
    let staged = ArchiveEdits {
        files: &files,
        ..edits(&removed, &empty)
    };
    let replacement_only = save_archive_copy(
        &snapshot,
        staged,
        &file.directory.join("replacement.zip"),
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap();
    assert_eq!(preview(&replacement_only.snapshot, 0).bytes, b"replacement");
    let converted = plan_utf8_conversion(
        &snapshot,
        staged,
        &selection,
        CommentChoice::default(),
        &cancel,
    )
    .unwrap();
    assert!(converted.rows[0].representation_changed);
    let saved = save_archive_copy(
        &snapshot,
        ArchiveEdits {
            utf8: &converted.conversions,
            ..staged
        },
        &file.directory.join("converted.zip"),
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap();
    assert_eq!(saved.snapshot.entries[0].flags & (1 << 11), 1 << 11);
    assert_eq!(preview(&saved.snapshot, 0).bytes, b"replacement");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn mixed_cp866_windows1251_cp850_and_declared_unicode_round_trip_with_explicit_comments() {
    let mut dos = EntryFixture::stored(b"866/\xe4\xa0\xa9\xab.txt", b"DOS payload");
    dos.comment = b"\xe4\xa0\xa9\xab".to_vec();
    let mut windows = EntryFixture::deflated(b"1251/\xf4\xe0\xe9\xeb.txt", b"Windows payload");
    windows.comment = b"\xf4\xe0\xe9\xeb".to_vec();
    let mut western = EntryFixture::stored(b"850/S\x9bren.txt", b"Western payload");
    western.comment = b"S\x9bren".to_vec();
    let mut unicode = EntryFixture::stored("日本語.txt".as_bytes(), b"Unicode payload");
    unicode.flags = 1 << 11;
    unicode.comment = "日本語".as_bytes().to_vec();
    let fixture = zip_fixture(
        &[dos, windows, western, unicode],
        b"unchanged archive comment",
    );
    let file = TempArchive::new(&fixture.bytes);
    let encodings = [
        FilenameEncoding::Cp866,
        FilenameEncoding::Windows1251,
        FilenameEncoding::Cp850,
    ];
    let policy = FilenamePolicy {
        entries: encodings
            .iter()
            .enumerate()
            .map(|(id, &encoding)| {
                (
                    id as u64,
                    FilenameChoice {
                        encoding: Some(encoding),
                        ..FilenameChoice::default()
                    },
                )
            })
            .collect(),
        ..FilenamePolicy::default()
    };
    let cancel = CancellationToken::new();
    let source = open_archive(&file.path, &policy, &ArchiveLimits::default(), &cancel).unwrap();
    let removed = BTreeSet::new();
    let mut conversions = Utf8Conversions::new();
    for (id, encoding) in encodings.into_iter().enumerate() {
        let selected = BTreeSet::from([id as u64]);
        assert!(matches!(
            plan_utf8_conversion(
                &source,
                edits(&removed, &conversions),
                &selected,
                CommentChoice::default(),
                &cancel
            ),
            Err(ArchiveError::Unsupported(_))
        ));
        let plan = plan_utf8_conversion(
            &source,
            edits(&removed, &conversions),
            &selected,
            CommentChoice {
                encoding: Some(encoding),
                recovery: false,
            },
            &cancel,
        )
        .unwrap();
        conversions.extend(plan.conversions);
    }
    let saved = save_archive_copy(
        &source,
        edits(&removed, &conversions),
        &file.directory.join("mixed.zip"),
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap();
    assert_eq!(saved.report.entries_converted, 3);
    let names: Vec<_> = saved
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "866/файл.txt",
            "1251/файл.txt",
            "850/Søren.txt",
            "日本語.txt"
        ]
    );
    let output = fs::read(file.directory.join("mixed.zip")).unwrap();
    for (id, entry) in saved.snapshot.entries.iter().enumerate() {
        let before = raw_record(&fixture.bytes, id, 25);
        let after = raw_record(&output, id, 25);
        assert_eq!(before.compressed, after.compressed);
        assert_eq!(before.central_header[10..28], after.central_header[10..28]);
        assert_eq!(before.local_header[8..26], after.local_header[8..26]);
        assert_eq!(entry.name.state, NameState::Resolved);
    }
    assert_eq!(raw_record(&output, 0, 25).comment, "файл".as_bytes());
    assert_eq!(raw_record(&output, 2, 25).comment, "Søren".as_bytes());
    assert_eq!(
        raw_record(&output, 3, 25),
        raw_record(&fixture.bytes, 3, 25)
    );
    let destination = file.directory.join("extracted");
    let report = extract_archive(
        &saved.snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(
        fs::read(destination.join("1251/файл.txt")).unwrap(),
        b"Windows payload"
    );
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

/// A name in each code page is read, written in UTF-8 and read again without
/// a choice.
#[test]
fn a_name_in_each_code_page_survives_the_conversion_to_utf8() {
    for (encoding, raw, name) in [
        (
            FilenameEncoding::Cp737,
            &b"\x82\x9c\xa0\xe1 \xa9\xa6\xac.txt"[..],
            "Γειά σου.txt",
        ),
        (
            FilenameEncoding::Cp775,
            &b"\xb5\xd8uolas.txt"[..],
            "Ąžuolas.txt",
        ),
        (
            FilenameEncoding::Cp852,
            &b"P\xfd\xa1li\xe7 k\x85\xe5.txt"[..],
            "Příliš kůň.txt",
        ),
        (
            FilenameEncoding::Cp857,
            &b"\x9fark\x8ds\x8d.txt"[..],
            "şarkısı.txt",
        ),
        (
            FilenameEncoding::Cp862,
            &b"\x99\x8c\x85\x8d.txt"[..],
            "שלום.txt",
        ),
        (
            FilenameEncoding::Windows874,
            &b"\xc0\xd2\xc9\xd2\xe4\xb7\xc2.txt"[..],
            "ภาษาไทย.txt",
        ),
        (
            FilenameEncoding::Windows1250,
            &b"Za\xbf\xf3\xb3\xe6 ja\x9f\xf1.txt"[..],
            "Zażółć jaźń.txt",
        ),
        (
            FilenameEncoding::Windows1253,
            &b"\xc3\xe5\xe9\xdc \xf3\xef\xf5.txt"[..],
            "Γειά σου.txt",
        ),
        (
            FilenameEncoding::Windows1254,
            &b"\xfeark\xfds\xfd.txt"[..],
            "şarkısı.txt",
        ),
        (
            FilenameEncoding::Windows1255,
            &b"\xf9\xec\xe5\xed.txt"[..],
            "שלום.txt",
        ),
        (
            FilenameEncoding::Windows1256,
            &b"\xe3\xd1\xcd\xc8\xc7.txt"[..],
            "مرحبا.txt",
        ),
        (
            FilenameEncoding::Windows1257,
            &b"\xc0\xfeuolas.txt"[..],
            "Ąžuolas.txt",
        ),
        (
            FilenameEncoding::Windows1258,
            &b"Vi\xea\xf2t Nam.txt"[..],
            "Viê\u{323}t Nam.txt",
        ),
    ] {
        let fixture = zip_fixture(&[EntryFixture::stored(raw, b"payload")], b"");
        let file = TempArchive::new(&fixture.bytes);
        let source = open_with_encoding(&file, encoding);
        assert_eq!(source.entries[0].name.display, name, "{encoding:?}");
        let (removed, none) = (BTreeSet::new(), Utf8Conversions::new());
        let cancel = CancellationToken::new();
        let plan = plan_utf8_conversion(
            &source,
            edits(&removed, &none),
            &BTreeSet::from([0]),
            CommentChoice::default(),
            &cancel,
        )
        .unwrap();
        save_archive_copy(
            &source,
            edits(&removed, &plan.conversions),
            &file.directory.join("utf8.zip"),
            &StreamLimits::default(),
            &cancel,
        )
        .unwrap();
        let saved = open_archive(
            &file.directory.join("utf8.zip"),
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &cancel,
        )
        .unwrap();
        let found = &saved.entries[0].name;
        assert_eq!(found.display, name, "{encoding:?}");
        assert_eq!(found.provenance, NameProvenance::DeclaredUtf8);
        let output = file.directory.join("extracted");
        let report = extract_archive(
            &saved,
            &ExtractionSelection::All,
            &output,
            &ExtractionLimits::default(),
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed);
        assert_eq!(fs::read(output.join(name)).unwrap(), b"payload");
    }
}

#[test]
fn unicode_comments_are_resolved_independently_and_changed_unicode_fields_are_removed() {
    let mut entry = EntryFixture::stored(b"old.txt", b"data");
    entry.extra = unicode_path(&entry.name, "café.txt");
    entry.comment = b"legacy comment".to_vec();
    entry
        .extra
        .extend(unicode_comment(&entry.comment, "éditorial"));
    entry.extra.extend([0x55, 0x54, 0x01, 0x00, 0x00]); // supported timestamp field
    let fixture = zip_fixture(&[entry], b"archive \x82");
    let file = TempArchive::new(&fixture.bytes);
    let source = file.open();
    let cancel = CancellationToken::new();
    let plan = plan_utf8_conversion(
        &source,
        edits(&BTreeSet::new(), &Utf8Conversions::new()),
        &BTreeSet::new(),
        CommentChoice::default(),
        &cancel,
    )
    .unwrap();
    assert_eq!(
        plan.rows[0].comment_before_hex,
        "6c656761637920636f6d6d656e74"
    );
    assert_eq!(plan.rows[0].comment_after, "éditorial");
    assert_eq!(plan.rows[0].removed_local_unicode_fields, [0x7075, 0x6375]);
    assert_eq!(
        plan.rows[0].removed_central_unicode_fields,
        [0x7075, 0x6375]
    );
    let saved = save_archive_copy(
        &source,
        edits(&BTreeSet::new(), &plan.conversions),
        &file.directory.join("unicode.zip"),
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap();
    assert_eq!(saved.snapshot.entries[0].name.display, "café.txt");
    let raw = raw_record(&fs::read(file.directory.join("unicode.zip")).unwrap(), 0, 9);
    assert_eq!(raw.local_extra, [0x55, 0x54, 0x01, 0x00, 0x00]);
    assert_eq!(raw.central_extra, raw.local_extra);
    assert_eq!(raw.comment, "éditorial".as_bytes());
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn invalid_or_conflicting_unicode_comment_metadata_requires_explicit_raw_recovery() {
    let mut invalid_version = unicode_comment(b"raw", "comment");
    invalid_version[4] = 2;
    let mut stale_crc = unicode_comment(b"other", "comment");
    stale_crc[5] ^= 0x80;
    let mut invalid_utf8 = unicode_comment(b"raw", "comment");
    invalid_utf8[9] = 0xff;
    let mut conflicting = unicode_comment(b"raw", "first");
    conflicting.extend(unicode_comment(b"raw", "second"));
    for extra in [invalid_version, stale_crc, invalid_utf8, conflicting] {
        let mut entry = EntryFixture::stored(b"name.txt", b"payload");
        entry.comment = b"raw".to_vec();
        entry.extra = extra;
        let fixture = zip_fixture(&[entry], b"");
        let file = TempArchive::new(&fixture.bytes);
        let source = file.open();
        let cancel = CancellationToken::new();
        let removed = BTreeSet::new();
        let empty = Utf8Conversions::new();
        for choice in [
            CommentChoice::default(),
            CommentChoice {
                encoding: Some(FilenameEncoding::Cp850),
                recovery: false,
            },
        ] {
            assert!(matches!(
                plan_utf8_conversion(
                    &source,
                    edits(&removed, &empty),
                    &BTreeSet::new(),
                    choice,
                    &cancel
                ),
                Err(ArchiveError::Unsupported(_))
            ));
        }
        let plan = plan_utf8_conversion(
            &source,
            edits(&removed, &empty),
            &BTreeSet::new(),
            CommentChoice {
                encoding: Some(FilenameEncoding::Cp850),
                recovery: true,
            },
            &cancel,
        )
        .unwrap();
        assert_eq!(plan.rows[0].comment_after, "raw");
        assert!(plan.rows[0].comment_provenance.contains("recovery"));
        let saved = save_archive_copy(
            &source,
            edits(&removed, &plan.conversions),
            &file.directory.join("recovered.zip"),
            &StreamLimits::default(),
            &cancel,
        )
        .unwrap();
        assert!(saved.snapshot.entries[0].raw_extra_hex.is_empty());
        assert_eq!(saved.snapshot.entries[0].raw_comment_hex, "726177");
        assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    }
}

#[test]
fn raw_copy_keeps_untouched_conflicting_names_invalid_extras_and_comments_without_a_decision() {
    let discarded = EntryFixture::stored(b"delete.txt", b"remove");
    let mut retained = EntryFixture::deflated(b"central.txt", b"keep compressed bytes");
    retained.local_name = Some(b"local.txt".to_vec());
    retained.comment = b"legacy \xff".to_vec();
    retained.extra = unicode_path(&retained.name, "central-choice.txt");
    retained.local_extra = Some(unicode_path(b"local.txt", "local-choice.txt"));
    let mut invalid = unicode_comment(b"wrong", "invalid comment declaration");
    invalid[4] = 99;
    retained.extra.extend(&invalid);
    retained.local_extra.as_mut().unwrap().extend(invalid);
    let fixture = zip_fixture(&[discarded, retained], b"archive \xff");
    let file = TempArchive::new(&fixture.bytes);
    let source = file.open();
    assert_eq!(source.entries[1].name.state, NameState::Conflict);
    let saved = save_without_entries(
        &source,
        &BTreeSet::from([0]),
        &file.directory.join("retained.zip"),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(saved.snapshot.entries[0].name.state, NameState::Conflict);
    assert!(saved.snapshot.policy.entries.is_empty());
    assert_eq!(
        raw_record(
            &fs::read(file.directory.join("retained.zip")).unwrap(),
            0,
            9
        ),
        raw_record(&fixture.bytes, 1, 9)
    );
    let cancel = CancellationToken::new();
    assert!(matches!(
        plan_utf8_conversion(
            &saved.snapshot,
            edits(&BTreeSet::new(), &Utf8Conversions::new()),
            &BTreeSet::new(),
            CommentChoice::default(),
            &cancel
        ),
        Err(ArchiveError::FilenameEncodingRequired(_))
    ));
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn policy_reset_keeps_explicit_conversions_and_renames_bound_to_the_same_entry() {
    let mut entry = EntryFixture::stored(b"caf\x82.txt", b"payload");
    entry.comment = b"caf\x82".to_vec();
    let fixture = zip_fixture(
        &[entry, EntryFixture::stored(b"another.txt", b"other")],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let source = Arc::new(open_with_encoding(&file, FilenameEncoding::Cp850));
    let cancel = CancellationToken::new();
    let removed = BTreeSet::new();
    let plan = plan_utf8_conversion(
        &source,
        edits(&removed, &Utf8Conversions::new()),
        &BTreeSet::from([0]),
        CommentChoice {
            encoding: Some(FilenameEncoding::Cp850),
            recovery: false,
        },
        &cancel,
    )
    .unwrap();
    let converted = project_names(&source, edits(&removed, &plan.conversions), &cancel).unwrap();
    let rename = plan_rename_with_edits(
        &converted,
        edits(&removed, &plan.conversions),
        RenameTarget::Entry(0),
        "renamed.txt",
        &cancel,
    )
    .unwrap()
    .renamed;
    let reset = Arc::new(reinterpret(&source, &FilenamePolicy::default(), &cancel).unwrap());
    assert_eq!(reset.entries[0].name.state, NameState::Provisional);
    let projected = project_names(
        &reset,
        ArchiveEdits {
            removed: &removed,
            renamed: &rename,
            utf8: &plan.conversions,
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
        },
        &cancel,
    )
    .unwrap();
    assert_eq!(projected.id, source.id);
    assert_eq!(projected.entries[0].id, 0);
    assert_eq!(projected.entries[0].name.display, "renamed.txt");
    assert_eq!(
        projected.entries[0].name.provenance,
        NameProvenance::StagedRename
    );
    let undo_rename = project_names(&reset, edits(&removed, &plan.conversions), &cancel).unwrap();
    assert_eq!(undo_rename.entries[0].name.display, "café.txt");
    assert_eq!(
        undo_rename.entries[0].name.provenance,
        NameProvenance::StagedUtf8Conversion
    );
    let undo_conversion =
        project_names(&reset, edits(&removed, &Utf8Conversions::new()), &cancel).unwrap();
    assert_eq!(
        undo_conversion.entries[0].name.state,
        NameState::Provisional
    );
    let saved = save_archive_copy(
        &reset,
        ArchiveEdits {
            removed: &removed,
            renamed: &rename,
            utf8: &plan.conversions,
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
        },
        &file.directory.join("both.zip"),
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap();
    assert_eq!(saved.snapshot.entries[0].name.display, "renamed.txt");
    assert_eq!(
        raw_record(&fs::read(file.directory.join("both.zip")).unwrap(), 0, 0).comment,
        "café".as_bytes()
    );
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn policy_reset_keeps_plain_staged_renames_without_requiring_original_name_resolution() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"caf\x82.txt", b"payload")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let source = open_with_encoding(&file, FilenameEncoding::Cp850);
    let cancel = CancellationToken::new();
    let removed = BTreeSet::new();
    let rename = plan_rename(
        &source,
        &removed,
        RenameTarget::Entry(0),
        "explicit.txt",
        &cancel,
    )
    .unwrap();
    let reset = Arc::new(reinterpret(&source, &FilenamePolicy::default(), &cancel).unwrap());
    let projected = project_names(
        &reset,
        ArchiveEdits {
            removed: &removed,
            renamed: &rename,
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
        },
        &cancel,
    )
    .unwrap();
    assert_eq!(projected.entries[0].name.display, "explicit.txt");
    assert_eq!(projected.entries[0].name.state, NameState::Resolved);
    assert!(matches!(
        plan_rename(
            &reset,
            &removed,
            RenameTarget::Entry(0),
            "other.txt",
            &cancel
        ),
        Err(ArchiveError::FilenameEncodingRequired(_))
    ));
}

#[test]
fn conversion_preflight_rejects_collisions_unsafe_paths_length_overflows_and_unknown_fields() {
    let fixtures = [
        zip_fixture(
            &[
                EntryFixture::stored(b"duplicate", b"a"),
                EntryFixture::stored(b"duplicate", b"b"),
            ],
            b"",
        ),
        zip_fixture(&[EntryFixture::stored(b"../unsafe", b"a")], b""),
    ];
    for fixture in fixtures {
        let file = TempArchive::new(&fixture.bytes);
        let result = plan_utf8_conversion(
            &file.open(),
            edits(&BTreeSet::new(), &Utf8Conversions::new()),
            &BTreeSet::new(),
            CommentChoice::default(),
            &CancellationToken::new(),
        );
        assert!(matches!(
            result,
            Err(ArchiveError::PathCollision { .. } | ArchiveError::UnsafeEntryPath { .. })
        ));
        assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
        assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);
    }
    let mut long_comment = EntryFixture::stored(b"name", b"a");
    long_comment.comment = vec![0x82; 32768];
    let mut long_name = EntryFixture::stored(&vec![0x82; 32768], b"b");
    long_name.comment = b"ASCII".to_vec();
    for entry in [long_comment, long_name] {
        let fixture = zip_fixture(&[entry], b"");
        let file = TempArchive::new(&fixture.bytes);
        let source = open_with_encoding(&file, FilenameEncoding::Cp850);
        let result = plan_utf8_conversion(
            &source,
            edits(&BTreeSet::new(), &Utf8Conversions::new()),
            &BTreeSet::new(),
            CommentChoice {
                encoding: Some(FilenameEncoding::Cp850),
                recovery: false,
            },
            &CancellationToken::new(),
        );
        assert!(matches!(result, Err(ArchiveError::LimitExceeded(_))));
        assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    }
    let mut unknown = EntryFixture::stored(b"name", b"a");
    unknown.extra = vec![0x08, 0x00, 0x01, 0x00, 0x01];
    let fixture = zip_fixture(&[unknown], b"");
    let file = TempArchive::new(&fixture.bytes);
    let result = plan_utf8_conversion(
        &file.open(),
        edits(&BTreeSet::new(), &Utf8Conversions::new()),
        &BTreeSet::new(),
        CommentChoice::default(),
        &CancellationToken::new(),
    );
    assert!(matches!(result, Err(ArchiveError::Unsupported(reason)) if reason.contains("0x0008")));
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);
}

#[test]
fn conversion_is_bound_to_snapshot_entry_identity_and_source_metadata() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"name", b"data"),
            EntryFixture::stored(b"other", b"more"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let source = file.open();
    let removed = BTreeSet::new();
    let cancel = CancellationToken::new();
    let plan = plan_utf8_conversion(
        &source,
        edits(&removed, &Utf8Conversions::new()),
        &BTreeSet::from([0]),
        CommentChoice::default(),
        &cancel,
    )
    .unwrap();
    let reopened = file.open();
    let destination = file.directory.join("rejected.zip");
    assert_eq!(
        save_archive_copy(
            &reopened,
            edits(&removed, &plan.conversions),
            &destination,
            &StreamLimits::default(),
            &cancel
        )
        .unwrap_err(),
        ArchiveError::SourceChanged
    );
    let swapped = BTreeMap::from([(1, plan.conversions[&0].clone())]);
    assert_eq!(
        save_archive_copy(
            &source,
            edits(&removed, &swapped),
            &destination,
            &StreamLimits::default(),
            &cancel
        )
        .unwrap_err(),
        ArchiveError::SourceChanged
    );
    let modified = fs::metadata(&file.path).unwrap().modified().unwrap();
    let mut writer = OpenOptions::new().write(true).open(&file.path).unwrap();
    writer.seek(SeekFrom::Start(30)).unwrap();
    writer.write_all(b"N").unwrap();
    writer
        .set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    drop(writer);
    let changed = fs::read(&file.path).unwrap();
    assert_eq!(
        plan_utf8_conversion(
            &source,
            edits(&removed, &Utf8Conversions::new()),
            &BTreeSet::from([0]),
            CommentChoice::default(),
            &cancel
        )
        .unwrap_err(),
        ArchiveError::SourceChanged
    );
    assert_eq!(
        save_archive_copy(
            &source,
            edits(&removed, &plan.conversions),
            &destination,
            &StreamLimits::default(),
            &cancel
        )
        .unwrap_err(),
        ArchiveError::SourceChanged
    );
    assert!(!destination.exists());
    assert_eq!(fs::read(&file.path).unwrap(), changed);
}

#[test]
fn conversion_rejects_removed_unknown_and_unresolved_ids_without_disturbing_existing_edits() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"caf\x82", b"a"),
            EntryFixture::stored(b"other", b"b"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    let source = file.open();
    let cancel = CancellationToken::new();
    let removed = BTreeSet::from([1]);
    for id in [1, 90] {
        assert_eq!(
            plan_utf8_conversion(
                &source,
                edits(&removed, &Utf8Conversions::new()),
                &BTreeSet::from([id]),
                CommentChoice::default(),
                &cancel
            )
            .unwrap_err(),
            ArchiveError::EntryNotFound(id)
        );
    }
    assert_eq!(
        plan_utf8_conversion(
            &source,
            edits(&removed, &Utf8Conversions::new()),
            &BTreeSet::from([0]),
            CommentChoice::default(),
            &cancel
        )
        .unwrap_err(),
        ArchiveError::FilenameEncodingRequired(vec![0])
    );
    assert_eq!(removed, BTreeSet::from([1]));
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn cancelled_conversion_and_save_leave_the_source_and_destination_unchanged() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"name", b"data")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let source = file.open();
    let removed = BTreeSet::new();
    let cancel = CancellationToken::new();
    let plan = plan_utf8_conversion(
        &source,
        edits(&removed, &Utf8Conversions::new()),
        &BTreeSet::new(),
        CommentChoice::default(),
        &cancel,
    )
    .unwrap();
    cancel.cancel();
    assert_eq!(
        plan_utf8_conversion(
            &source,
            edits(&removed, &plan.conversions),
            &BTreeSet::new(),
            CommentChoice::default(),
            &cancel
        )
        .unwrap_err(),
        ArchiveError::Cancelled
    );
    let destination = file.directory.join("cancelled.zip");
    assert_eq!(
        save_archive_copy(
            &source,
            edits(&removed, &plan.conversions),
            &destination,
            &StreamLimits::default(),
            &cancel
        )
        .unwrap_err(),
        ArchiveError::Cancelled
    );
    assert!(!destination.exists());
    assert_eq!(plan.conversions[&0].name(), "name");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn already_consistent_utf8_is_a_clean_noop_and_fallback_does_not_override_comment_declarations() {
    let mut entry = EntryFixture::stored("café.txt".as_bytes(), b"data");
    entry.flags = 1 << 11;
    entry.comment = "éditorial".as_bytes().to_vec();
    let fixture = zip_fixture(&[entry], b"");
    let file = TempArchive::new(&fixture.bytes);
    let plan = plan_utf8_conversion(
        &file.open(),
        edits(&BTreeSet::new(), &Utf8Conversions::new()),
        &BTreeSet::new(),
        CommentChoice {
            encoding: Some(FilenameEncoding::Cp866),
            recovery: false,
        },
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(plan.conversions.is_empty());
    assert!(!plan.rows[0].representation_changed);
    assert_eq!(plan.rows[0].comment_after, "éditorial");
    assert_eq!(plan.rows[0].comment_provenance, "EFS UTF-8 comment");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn every_unresolved_selected_id_is_reported_together() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"caf\x82", b"a"),
            EntryFixture::stored(b"S\x9bren", b"b"),
            EntryFixture::stored(b"safe", b"c"),
        ],
        b"",
    );
    let file = TempArchive::new(&fixture.bytes);
    assert_eq!(
        plan_utf8_conversion(
            &file.open(),
            edits(&BTreeSet::new(), &Utf8Conversions::new()),
            &BTreeSet::new(),
            CommentChoice::default(),
            &CancellationToken::new()
        )
        .unwrap_err(),
        ArchiveError::FilenameEncodingRequired(vec![0, 1])
    );
}

#[test]
fn invalid_efs_comment_requires_recovery_and_strict_decoding_never_replaces_bytes() {
    let mut entry = EntryFixture::stored(b"declared.txt", b"data");
    entry.flags = 1 << 11;
    entry.comment = b"caf\x82".to_vec();
    let fixture = zip_fixture(&[entry], b"");
    let file = TempArchive::new(&fixture.bytes);
    let source = file.open();
    let cancel = CancellationToken::new();
    for choice in [
        CommentChoice::default(),
        CommentChoice {
            encoding: Some(FilenameEncoding::Cp850),
            recovery: false,
        },
        CommentChoice {
            encoding: Some(FilenameEncoding::Utf8),
            recovery: true,
        },
        CommentChoice {
            encoding: None,
            recovery: true,
        },
    ] {
        assert!(matches!(
            plan_utf8_conversion(
                &source,
                edits(&BTreeSet::new(), &Utf8Conversions::new()),
                &BTreeSet::new(),
                choice,
                &cancel
            ),
            Err(ArchiveError::Unsupported(_))
        ));
    }
    let plan = plan_utf8_conversion(
        &source,
        edits(&BTreeSet::new(), &Utf8Conversions::new()),
        &BTreeSet::new(),
        CommentChoice {
            encoding: Some(FilenameEncoding::Cp850),
            recovery: true,
        },
        &cancel,
    )
    .unwrap();
    assert_eq!(plan.rows[0].comment_after, "café");
    assert_eq!(plan.rows[0].comment_before_hex, "63616682");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[test]
fn unsupported_method_or_encryption_stops_conversion_without_creating_output() {
    let mut unsupported = EntryFixture::stored(b"unsupported", b"data");
    unsupported.method = 96;
    let mut encrypted = EntryFixture::stored(b"encrypted", b"data");
    encrypted.flags = 0x41;
    for entry in [unsupported, encrypted] {
        let fixture = zip_fixture(&[entry], b"");
        let file = TempArchive::new(&fixture.bytes);
        let source = file.open();
        assert!(matches!(
            plan_utf8_conversion(
                &source,
                edits(&BTreeSet::new(), &Utf8Conversions::new()),
                &BTreeSet::new(),
                CommentChoice::default(),
                &CancellationToken::new()
            ),
            Err(ArchiveError::Unsupported(_))
        ));
        assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);
        assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    }
}

#[test]
fn converted_copy_uses_the_shared_cancel_source_change_and_exclusive_commit_boundary() {
    for failure in 0..3 {
        let fixture = zip_fixture(&[EntryFixture::stored(b"name", b"verified payload")], b"");
        let file = TempArchive::new(&fixture.bytes);
        let source = file.open();
        let cancel = CancellationToken::new();
        let plan = plan_utf8_conversion(
            &source,
            edits(&BTreeSet::new(), &Utf8Conversions::new()),
            &BTreeSet::new(),
            CommentChoice::default(),
            &cancel,
        )
        .unwrap();
        let destination = file.directory.join("converted.zip");
        let modified = fs::metadata(&file.path).unwrap().modified().unwrap();
        let result = provider::save_edits_with_publish_hook(
            &file.path,
            &source.policy,
            edits(&BTreeSet::new(), &plan.conversions),
            &destination,
            &StreamLimits::default(),
            &cancel,
            || match failure {
                0 => cancel.cancel(),
                1 => {
                    let mut writer = OpenOptions::new().write(true).open(&file.path).unwrap();
                    writer.seek(SeekFrom::Start(30)).unwrap();
                    writer.write_all(b"N").unwrap();
                    writer
                        .set_times(FileTimes::new().set_modified(modified))
                        .unwrap();
                }
                _ => fs::write(&destination, b"another writer's file").unwrap(),
            },
        );
        let error = result.unwrap_err();
        if failure == 0 {
            assert_eq!(error, ArchiveError::Cancelled);
        } else if failure == 1 {
            assert_eq!(error, ArchiveError::SourceChanged);
        } else {
            assert!(matches!(error, ArchiveError::DestinationExists(_)));
        }
        if failure == 2 {
            assert_eq!(fs::read(&destination).unwrap(), b"another writer's file");
            assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 2);
        } else {
            assert!(!destination.exists());
            assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);
        }
        let mut expected = fixture.bytes.clone();
        if failure == 1 {
            expected[30] = b'N';
        }
        assert_eq!(fs::read(&file.path).unwrap(), expected);
        assert_eq!(plan.conversions[&0].name(), "name");
    }
}

/// The user's conversion has no limit; a script that sets one, as with the
/// CLI's limit flags, still has its edit maps bounded before they are cloned.
#[test]
fn conversion_bounds_existing_edit_maps_and_retained_strings_before_cloning_them() {
    let mut entry = EntryFixture::stored(b"name", b"data");
    entry.comment = vec![b'x'; 30_000];
    let fixture = zip_fixture(&[entry], b"");
    let file = TempArchive::new(&fixture.bytes);
    let source = file.open();
    let cancel = CancellationToken::new();
    let initial = plan_utf8_conversion(
        &source,
        edits(&BTreeSet::new(), &Utf8Conversions::new()),
        &BTreeSet::new(),
        CommentChoice::default(),
        &cancel,
    )
    .unwrap();
    let conversion = initial.conversions[&0].clone();
    let limits = ArchiveLimits::default();
    let no_progress = WorkProgressSink::default();
    let excessive = limits.max_entries + 1;
    for kind in 0..3 {
        let mut removed = BTreeSet::new();
        let mut renamed = Renames::new();
        let mut utf8 = Utf8Conversions::new();
        let name: Arc<str> = Arc::from("name");
        for id in 0..excessive {
            match kind {
                0 => {
                    removed.insert(id);
                }
                1 => {
                    renamed.insert(id, name.clone());
                }
                _ => {
                    utf8.insert(id, conversion.clone());
                }
            }
        }
        assert!(matches!(plan_utf8_conversion_with(&source, ArchiveEdits {
            removed: &removed, renamed: &renamed, utf8: &utf8, archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
        }, &BTreeSet::new(), CommentChoice::default(), &limits, &cancel, &no_progress),
            Err(ArchiveError::LimitExceeded(reason)) if reason == "UTF-8 conversion entries"));
    }
    // Shared Arc strings still count toward the retained-state budget: a
    // caller may later keep independent history entries for each intent.
    let too_much: Utf8Conversions = (0..1200).map(|id| (id, conversion.clone())).collect();
    assert!(
        matches!(plan_utf8_conversion_with(&source, edits(&BTreeSet::new(), &too_much),
        &BTreeSet::new(), CommentChoice::default(), &limits, &cancel, &no_progress),
        Err(ArchiveError::LimitExceeded(reason)) if reason == "UTF-8 conversion preview metadata")
    );
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);
}
