use std::cell::Cell;

use super::*;

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn approval_rechecks_disk_evidence_while_an_ordinary_save_keeps_its_input_contract() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"old.txt", b"payload")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let input = file.directory.join("input.txt");
    fs::write(&input, b"disk data").unwrap();
    let snapshot = file.open();
    let cancel = CancellationToken::new();
    let mut files = StagedFiles::new();
    let staged = super::super::inputs::StagedInput::new_for_test(input.clone());
    files.added.insert("input.txt".into(), staged);
    let edits = ArchiveEdits {
        removed: &BTreeSet::new(),
        renamed: &Renames::new(),
        utf8: &Utf8Conversions::new(),
        archive_comment: None,
        new_folders: &NewFolders::new(),
        files: &files,
    };
    let output = file.directory.join("reviewed.zip");
    let target = SaveTarget::NewFile(&output);
    let limits = StreamLimits::default();
    let review = preview_archive_rewrite(&snapshot, edits, target, &limits, &cancel).unwrap();
    let handle = File::options().write(true).open(&input).unwrap();
    let modified = handle.metadata().unwrap().modified().unwrap();
    handle
        .set_modified(modified + std::time::Duration::from_secs(2))
        .unwrap();
    handle.set_modified(modified).unwrap();

    let rejected = save_archive_with_review_id(
        &snapshot,
        edits,
        target,
        &limits,
        &cancel,
        review.review_id.as_deref().unwrap(),
        &WorkProgressSink::default(),
    );
    assert!(matches!(
        rejected,
        Err(ArchiveError::RewriteReviewChanged { .. })
    ));
    assert!(!output.exists());
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 2);
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    let saved = save_archive(&snapshot, edits, target, &limits, &cancel).unwrap();
    assert_eq!(preview(&saved.snapshot, 1).bytes, b"disk data");
}

#[cfg(unix)]
#[test]
fn a_source_touch_retries_a_silent_review_but_cannot_reuse_an_approval() {
    for decision in [
        RewriteReviewDecision::Proceed,
        RewriteReviewDecision::Approved,
    ] {
        let fixture = zip_fixture(&[EntryFixture::stored(b"old.txt", b"payload")], b"");
        let file = TempArchive::new(&fixture.bytes);
        let snapshot = file.open();
        let cancel = CancellationToken::new();
        let removed = BTreeSet::new();
        let renamed = plan_rename(
            &snapshot,
            &removed,
            RenameTarget::Entry(0),
            "new.txt",
            &cancel,
        )
        .unwrap();
        let edits = ArchiveEdits {
            removed: &removed,
            renamed: &renamed,
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &NewFolders::new(),
            files: &NO_STAGED_FILES,
        };
        let calls = Cell::new(0);
        let result = save_archive_reviewed(
            &snapshot,
            edits,
            SaveTarget::ReplaceSource,
            &StreamLimits::default(),
            &cancel,
            &|report| {
                assert!(report.file_metadata.stage_verified);
                if calls.replace(calls.get() + 1) == 0 {
                    let modified = fs::metadata(&file.path).unwrap().modified().unwrap();
                    rewrite_unchanged(&file.path, modified + Duration::from_secs(2));
                }
                Ok(decision)
            },
        );
        if decision == RewriteReviewDecision::Approved {
            assert!(matches!(result, Err(ArchiveError::SourceChanged)));
            assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
            assert_eq!(calls.get(), 1);
        } else {
            let saved = result.unwrap();
            assert_eq!(saved.snapshot.entries[0].name.display, "new.txt");
            assert_eq!(calls.get(), 2);
        }
    }
}

/// The system can write an attribute of its own while the user reads the
/// review of a save. The approval holds. An attribute the save carries over
/// is a change of what was approved (#1054).
#[cfg(target_os = "macos")]
#[test]
fn an_attribute_the_system_writes_does_not_spoil_an_approval() {
    for (name, kept) in [
        ("com.apple.lastuseddate#PS", true),
        ("com.example.arcforge-test", false),
    ] {
        let fixture = zip_fixture(&[EntryFixture::stored(b"old.txt", b"payload")], b"");
        let file = TempArchive::new(&fixture.bytes);
        let snapshot = file.open();
        let cancel = CancellationToken::new();
        let removed = BTreeSet::new();
        let target = RenameTarget::Entry(0);
        let renamed = plan_rename(&snapshot, &removed, target, "new.txt", &cancel).unwrap();
        let result = save_archive_reviewed(
            &snapshot,
            ArchiveEdits {
                removed: &removed,
                renamed: &renamed,
                utf8: &Utf8Conversions::new(),
                archive_comment: None,
                new_folders: &NewFolders::new(),
                files: &NO_STAGED_FILES,
            },
            SaveTarget::ReplaceSource,
            &StreamLimits::default(),
            &cancel,
            &|_| {
                std::thread::sleep(Duration::from_millis(20));
                let flags = rustix::fs::XattrFlags::empty();
                rustix::fs::lsetxattr(&file.path, name, b"noted", flags).unwrap();
                Ok(RewriteReviewDecision::Approved)
            },
        );
        if kept {
            assert_eq!(result.unwrap().snapshot.entries[0].name.display, "new.txt");
        } else {
            assert!(result.is_err());
            assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
        }
    }
}

#[test]
fn rewrite_review_matches_serialized_rename_and_copy_and_can_cancel_publication() {
    let mut entry = EntryFixture::stored(b"old.txt", b"payload");
    let name_field = unicode_path(&entry.name, "old.txt");
    entry.extra = [name_field, vec![0x55, 0x54, 5, 0, 1, 1, 0, 0, 0]].concat();
    let fixture = zip_fixture(&[entry], b"archive comment");
    let file = TempArchive::new(&fixture.bytes);
    let snapshot = file.open();
    let cancel = CancellationToken::new();
    let removed = BTreeSet::new();
    let renamed = plan_rename(
        &snapshot,
        &removed,
        RenameTarget::Entry(0),
        "new.txt",
        &cancel,
    )
    .unwrap();
    let mut files = StagedFiles::new();
    files.copied.insert("copy.txt".into(), 0);
    let edits = ArchiveEdits {
        removed: &removed,
        renamed: &renamed,
        utf8: &Utf8Conversions::new(),
        archive_comment: Some(""),
        new_folders: &NewFolders::new(),
        files: &files,
    };
    let output = file.directory.join("output.zip");
    let target = SaveTarget::NewFile(&output);
    let limits = StreamLimits::default();
    let plan = preview_archive_rewrite(&snapshot, edits, target, &limits, &cancel).unwrap();
    let review_id = plan.review_id.as_deref().unwrap();
    assert!(matches!(
        plan.approve(review_id),
        Err(ArchiveError::RewriteReviewChanged { .. })
    ));
    assert_eq!(plan.archive_comment.as_ref().unwrap().output_bytes, 0);
    assert!(!plan.file_metadata.stage_verified);
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);
    assert_eq!(plan.entries.len(), 2);
    for (row, path, copy) in [
        (&plan.entries[0], "new.txt", false),
        (&plan.entries[1], "copy.txt", true),
    ] {
        assert_eq!(row.output_path, path);
        assert_eq!(row.copy, copy);
        assert_eq!(row.local.removed_extra_fields, [0x7075]);
        assert_eq!(row.central.removed_extra_fields, [0x7075]);
        assert_eq!(row.local.utf8, Some(true));
        assert_eq!(row.central.utf8, Some(true));
    }

    let calls = Cell::new(0);
    let declined = save_archive_reviewed(&snapshot, edits, target, &limits, &cancel, &|review| {
        calls.set(calls.get() + 1);
        assert!(review.file_metadata.stage_verified);
        assert_eq!(review.entries, plan.entries);
        assert_eq!(review.archive_comment, plan.archive_comment);
        assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
        assert!(!output.exists());
        Err(ArchiveError::Cancelled)
    });
    assert!(matches!(declined, Err(ArchiveError::Cancelled)));
    assert_eq!(calls.get(), 1);
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let changed = save_archive_reviewed(&snapshot, edits, target, &limits, &cancel, &|_| {
            let staged = fs::read_dir(&file.directory)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|path| path.is_dir())
                .unwrap()
                .join("archive.zip");
            // The umask can already have left 0644. Toggle group read so
            // the reviewed mode changes even on a volume with a coarse clock.
            let mode = fs::metadata(&staged).unwrap().permissions().mode() & 0o777;
            fs::set_permissions(&staged, fs::Permissions::from_mode(mode ^ 0o040)).unwrap();
            assert_eq!(
                fs::metadata(&staged).unwrap().permissions().mode() & 0o777,
                mode ^ 0o040
            );
            Ok(RewriteReviewDecision::Approved)
        });
        assert!(matches!(changed, Err(ArchiveError::DestinationChanged)));
        assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
        assert!(!output.exists());
        assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 1);
    }

    let saved = save_archive_reviewed(&snapshot, edits, target, &limits, &cancel, &|review| {
        assert_eq!(review.entries, plan.entries);
        let mut warned = review.clone();
        warned
            .file_metadata
            .stage_warnings
            .push("Test metadata loss".into());
        assert_eq!(
            warned.approve(review_id),
            Err(ArchiveError::RewriteReviewChanged {
                stage_warnings: vec!["Test metadata loss".into()]
            })
        );
        review.approve(review_id)
    })
    .unwrap();
    assert_eq!(saved.snapshot.comment_hex, "");
    for item in &saved.snapshot.entries {
        assert_eq!(item.raw_extra_hex, "555405000101000000");
        assert_eq!(item.raw_local_extra_hex, item.raw_extra_hex);
        assert_eq!(preview(&saved.snapshot, item.id).bytes, b"payload");
    }
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
}

#[cfg(unix)]
#[test]
fn reviewed_rewrite_rejects_target_metadata_changed_during_confirmation() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = zip_fixture(&[EntryFixture::stored(b"old.txt", b"payload")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let other = file.directory.join("existing.zip");
    fs::write(&other, b"keep original target").unwrap();
    fs::set_permissions(&other, fs::Permissions::from_mode(0o4644)).unwrap();
    let original_mode = fs::metadata(&other).unwrap().permissions().mode() & 0o7777;
    let snapshot = file.open();
    let cancel = CancellationToken::new();
    let removed = BTreeSet::new();
    let renamed = plan_rename(
        &snapshot,
        &removed,
        RenameTarget::Entry(0),
        "new.txt",
        &cancel,
    )
    .unwrap();
    let edits = ArchiveEdits {
        removed: &removed,
        renamed: &renamed,
        utf8: &Utf8Conversions::new(),
        archive_comment: None,
        new_folders: &NewFolders::new(),
        files: &NO_STAGED_FILES,
    };
    let changed = save_archive_reviewed(
        &snapshot,
        edits,
        SaveTarget::ReplaceExisting(&other),
        &StreamLimits::default(),
        &cancel,
        &|review| {
            assert_eq!(
                review.file_metadata.mode.as_ref().unwrap().original,
                original_mode
            );
            assert_eq!(review.file_metadata.mode.as_ref().unwrap().output, 0o644);
            fs::set_permissions(&other, fs::Permissions::from_mode(0o600)).unwrap();
            Ok(RewriteReviewDecision::Approved)
        },
    );
    assert!(matches!(changed, Err(ArchiveError::DestinationChanged)));
    assert_eq!(fs::read(&other).unwrap(), b"keep original target");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 2);
}

#[cfg(windows)]
#[test]
fn reviewed_windows_rewrite_verifies_the_download_mark_before_publication() {
    fn mark(path: &Path) -> PathBuf {
        let mut native = path.as_os_str().to_owned();
        native.push(":Zone.Identifier");
        PathBuf::from(native)
    }

    let fixture = zip_fixture(&[EntryFixture::stored(b"old.txt", b"payload")], b"");
    let file = TempArchive::new(&fixture.bytes);
    let source_mark = mark(&file.path);
    let contents = b"[ZoneTransfer]\r\nZoneId=3\r\n";
    fs::write(&source_mark, contents).unwrap();
    let snapshot = file.open();
    let cancel = CancellationToken::new();
    let removed = BTreeSet::new();
    let renamed = plan_rename(
        &snapshot,
        &removed,
        RenameTarget::Entry(0),
        "new.txt",
        &cancel,
    )
    .unwrap();
    let edits = ArchiveEdits {
        removed: &removed,
        renamed: &renamed,
        utf8: &Utf8Conversions::new(),
        archive_comment: None,
        new_folders: &NewFolders::new(),
        files: &NO_STAGED_FILES,
    };
    let destination = file.directory.join("destination.zip");
    fs::write(&destination, b"old destination").unwrap();
    let target = SaveTarget::ReplaceExisting(&destination);
    let limits = StreamLimits::default();
    let preview = preview_archive_rewrite(&snapshot, edits, target, &limits, &cancel).unwrap();
    assert_eq!(
        preview.file_metadata.download_mark,
        RewriteDownloadMark::CarryFromSource
    );
    assert!(preview.file_metadata.attributes.is_none());
    save_archive_reviewed(&snapshot, edits, target, &limits, &cancel, &|review| {
        assert!(review.file_metadata.stage_verified);
        assert!(review.file_metadata.stage_warnings.is_empty());
        assert_eq!(fs::read(&destination).unwrap(), b"old destination");
        let staged = fs::read_dir(&file.directory)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.is_dir())
            .unwrap()
            .join("archive.zip");
        let denied = File::options().write(true).open(staged).unwrap_err();
        assert_eq!(denied.raw_os_error(), Some(32));
        Ok(RewriteReviewDecision::Approved)
    })
    .unwrap();
    assert_eq!(fs::read(mark(&destination)).unwrap(), contents);
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);

    let oversized = vec![b' '; 64 * 1024 + 1];
    fs::write(&source_mark, oversized).unwrap();
    let snapshot = file.open();
    let copy = file.directory.join("unsafe-copy.zip");
    let target = SaveTarget::NewFile(&copy);
    let preview = preview_archive_rewrite(&snapshot, edits, target, &limits, &cancel).unwrap();
    assert_eq!(
        preview.file_metadata.download_mark,
        RewriteDownloadMark::Unverified
    );
    let error = save_archive_reviewed(&snapshot, edits, target, &limits, &cancel, &|_| {
        panic!("a download mark that exceeds the budget cannot be reviewed as copied");
    })
    .unwrap_err();
    assert!(matches!(error, ArchiveError::Io(detail) if detail.contains("download mark exceeds")));
    assert!(!copy.exists());
    assert_eq!(fs::read_dir(&file.directory).unwrap().count(), 2);
}
