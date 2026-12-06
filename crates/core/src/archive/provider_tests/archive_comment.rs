//! Staged archive (end record) comment edits.

use super::*;

fn edits(comment: Option<&str>) -> ArchiveEdits<'_> {
    static REMOVED: BTreeSet<EntryId> = BTreeSet::new();
    static RENAMED: Renames = Renames::new();
    static UTF8: Utf8Conversions = Utf8Conversions::new();
    ArchiveEdits {
        removed: &REMOVED,
        renamed: &RENAMED,
        utf8: &UTF8,
        archive_comment: comment,
        new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
        files: &crate::archive::NO_STAGED_FILES,
    }
}

fn save(
    source: &ArchiveSnapshot,
    destination: &Path,
    comment: Option<&str>,
) -> Result<SavedArchive, ArchiveError> {
    save_archive(
        source,
        edits(comment),
        SaveTarget::NewFile(destination),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
}

fn comment_property(snapshot: &ArchiveSnapshot) -> CommentProperty {
    archive_properties(
        snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap()
    .comment
}

#[test]
fn an_edited_comment_is_written_as_utf8_and_every_record_keeps_its_bytes() {
    let mut legacy = EntryFixture::stored(b"legacy-\x82.txt", b"legacy data");
    legacy.comment = b"entry \x82".to_vec();
    let original_comment = b"archive \x82";
    let fixture = zip_fixture(
        &[
            EntryFixture::deflated(b"docs/readme.txt", b"compressed payload"),
            legacy,
        ],
        original_comment,
    );
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    assert!(
        source
            .capabilities()
            .supports(ArchiveCapability::EditComment)
    );
    assert_eq!(comment_property(&source).text, None);
    let comment = "Привет, архив\nsecond line";
    let destination = archive.directory.join("commented.zip");
    let saved = save(&source, &destination, Some(comment)).unwrap();

    assert!(saved.report.archive_comment_changed);
    assert_eq!(saved.report.entries_retained, 2);
    assert_eq!(saved.snapshot.comment_hex, hex(comment.as_bytes()));
    let property = comment_property(&saved.snapshot);
    assert_eq!(property.text.as_deref(), Some(comment));
    assert_eq!(property.encoding, Some("utf-8"));
    for (before, after) in source.entries.iter().zip(&saved.snapshot.entries) {
        assert_eq!(after.raw_name_hex, before.raw_name_hex);
        assert_eq!(after.raw_comment_hex, before.raw_comment_hex);
        assert_eq!(after.flags, before.flags);
    }
    assert_eq!(preview(&saved.snapshot, 0).bytes, b"compressed payload");
    // Local records and the central directory are byte-identical; only the
    // end record's comment length and comment differ.
    let bytes = fs::read(&destination).unwrap();
    let footer = bytes.len() - 22 - comment.len();
    assert_eq!(
        &bytes[..footer],
        &fixture.bytes[..fixture.bytes.len() - 22 - original_comment.len()]
    );
    assert_eq!(
        u16::from_le_bytes(bytes[footer + 20..footer + 22].try_into().unwrap()) as usize,
        comment.len()
    );
    assert_eq!(&bytes[footer + 22..], comment.as_bytes());
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}

#[test]
fn an_empty_comment_removes_it() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"a.txt", b"a")], b"old comment");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let destination = archive.directory.join("plain.zip");
    let saved = save(&source, &destination, Some("")).unwrap();
    assert!(saved.report.archive_comment_changed);
    assert!(saved.snapshot.comment_hex.is_empty());
    let bytes = fs::read(&destination).unwrap();
    assert_eq!(&bytes[bytes.len() - 2..], &[0, 0]);
}

#[test]
fn the_same_comment_is_saved_but_not_reported_as_changed() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"a.txt", b"a")], b"same");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let destination = archive.directory.join("same.zip");
    let saved = save(&source, &destination, Some("same")).unwrap();
    assert!(!saved.report.archive_comment_changed);
    assert_eq!(fs::read(&destination).unwrap(), fixture.bytes);
}

#[test]
fn comments_that_do_not_fit_or_contain_an_end_record_signature_create_no_output() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"a.txt", b"a")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let too_long = "x".repeat(MAX_ZIP_COMMENT_BYTES + 1);
    assert!(validate_archive_comment(&source, &"x".repeat(MAX_ZIP_COMMENT_BYTES)).is_ok());
    assert_eq!(source.archive_comment_limit(), Some(MAX_ZIP_COMMENT_BYTES));
    for comment in [
        too_long.as_str(),
        "before PK\u{5}\u{6} after",
        "PK\u{6}\u{6}",
        "PK\u{6}\u{7}",
    ] {
        let error = validate_archive_comment(&source, comment).unwrap_err();
        assert!(
            matches!(
                error,
                ArchiveError::LimitExceeded(_) | ArchiveError::Unsupported(_)
            ),
            "{error:?}"
        );
        let destination = archive.directory.join("refused.zip");
        assert_eq!(
            save(&source, &destination, Some(comment)).unwrap_err(),
            error
        );
        assert!(!destination.exists());
    }
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}

#[test]
fn a_legacy_end_record_comment_that_is_not_utf8_stays_undecoded() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"a.txt", b"a")], b"caf\x82");
    let archive = TempArchive::new(&fixture.bytes);
    let property = comment_property(&archive.open());
    assert_eq!(property.byte_length, 4);
    assert_eq!(property.text, None);
    assert_eq!(property.encoding, None);
}

#[test]
fn a_comment_with_a_deletion_and_a_rename_writes_all_three() {
    let fixture = zip_fixture(
        &[
            EntryFixture::deflated(b"keep.txt", b"kept payload"),
            EntryFixture::stored(b"drop.txt", b"removed"),
            EntryFixture::stored(b"old.txt", b"renamed payload"),
        ],
        b"before",
    );
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let removed = BTreeSet::from([1]);
    let renamed = Renames::from([(2, Arc::from("new.txt"))]);
    let destination = archive.directory.join("combined.zip");
    let saved = save_archive(
        &source,
        ArchiveEdits {
            removed: &removed,
            renamed: &renamed,
            utf8: &Utf8Conversions::new(),
            archive_comment: Some("after"),
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
        },
        SaveTarget::NewFile(&destination),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(saved.report.archive_comment_changed);
    assert_eq!(saved.report.entries_removed, 1);
    assert_eq!(saved.report.entries_renamed, 1);
    let names = saved
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, ["keep.txt", "new.txt"]);
    assert_eq!(
        comment_property(&saved.snapshot).text.as_deref(),
        Some("after")
    );
    assert_eq!(preview(&saved.snapshot, 0).bytes, b"kept payload");
    assert_eq!(preview(&saved.snapshot, 1).bytes, b"renamed payload");
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}

#[test]
fn an_in_place_comment_save_survives_a_touched_source_and_refuses_a_changed_one() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"a.txt", b"a")], b"original");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let in_place = |source: &ArchiveSnapshot| {
        save_archive(
            source,
            edits(Some("replaced in place")),
            SaveTarget::ReplaceSource,
            &StreamLimits::default(),
            &CancellationToken::new(),
        )
    };
    // A new modification time alone: the retry against the same bytes keeps
    // the staged comment.
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(120);
    fs::File::options()
        .write(true)
        .open(&archive.path)
        .unwrap()
        .set_modified(later)
        .unwrap();
    let saved = in_place(&source).unwrap();
    assert!(saved.report.source_revalidated);
    assert!(saved.report.archive_comment_changed);
    assert_eq!(
        comment_property(&archive.open()).text.as_deref(),
        Some("replaced in place")
    );

    // Another application changed only the comment: the end record is part
    // of the metadata revision, so the save is refused.
    let source = archive.open();
    let mut changed = fs::read(&archive.path).unwrap();
    let last = changed.len() - 1;
    changed[last] = b'X';
    fs::write(&archive.path, &changed).unwrap();
    assert_eq!(in_place(&source).unwrap_err(), ArchiveError::SourceChanged);
    assert_eq!(fs::read(&archive.path).unwrap(), changed);
}

#[test]
fn a_signature_completed_by_the_length_field_is_refused() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"a.txt", b"a")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    // 0x4B50 bytes: the length field reads "PK", and the comment starts with
    // the rest of the end-record signature.
    let mut comment = String::from("\u{5}\u{6}");
    comment.push_str(&"x".repeat(0x4B50 - 2));
    let error = validate_archive_comment(&source, &comment).unwrap_err();
    assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
    let destination = archive.directory.join("refused.zip");
    assert!(save(&source, &destination, Some(&comment)).is_err());
    assert!(!destination.exists());
}
