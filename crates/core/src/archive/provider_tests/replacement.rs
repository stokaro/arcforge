//! Replacing saves: same-path Save, confirmed overwrite and their failure states.

use super::*;

fn two_entries() -> ZipFixture {
    zip_fixture(
        &[
            EntryFixture::stored(b"keep.txt", b"kept payload"),
            EntryFixture::stored(b"drop.txt", b"removed payload"),
        ],
        b"archive comment",
    )
}

fn names(snapshot: &ArchiveSnapshot) -> Vec<&str> {
    snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect()
}

fn directory_names(directory: &Path) -> BTreeSet<String> {
    fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn save_replaces_the_opened_source_and_keeps_its_permission_bits() {
    let fixture = two_entries();
    let file = TempArchive::new(&fixture.bytes);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&file.path, fs::Permissions::from_mode(0o640)).unwrap();
    }
    let source = file.open();
    let saved = save_archive(
        &source,
        ArchiveEdits {
            removed: &BTreeSet::from([1]),
            renamed: &Renames::new(),
            utf8: &Utf8Conversions::new(),
        },
        SaveTarget::ReplaceSource,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(saved.report.publication, Publication::ReplaceSource);
    assert_eq!(saved.report.entries_removed, 1);
    assert_eq!(saved.report.entries_retained, 1);
    assert!(saved.report.post_commit_warnings.is_empty());
    assert_eq!(saved.snapshot.path(), file.path);
    assert_eq!(names(&saved.snapshot), ["keep.txt"]);
    assert_eq!(preview(&saved.snapshot, 0).bytes, b"kept payload");
    assert_eq!(saved.snapshot.comment_hex, source.comment_hex);
    // No staging directory or second copy remains beside the archive.
    assert_eq!(
        directory_names(&file.directory),
        BTreeSet::from(["fixture.zip".to_owned()])
    );
    let reopened = file.open();
    assert_eq!(names(&reopened), ["keep.txt"]);
    assert_eq!(reopened.metadata_revision, saved.snapshot.metadata_revision);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&file.path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
    }
    // The old snapshot no longer matches the file on disk.
    assert_eq!(
        save_archive(
            &source,
            ArchiveEdits {
                removed: &BTreeSet::from([0]),
                renamed: &Renames::new(),
                utf8: &Utf8Conversions::new(),
            },
            SaveTarget::ReplaceSource,
            &StreamLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap_err(),
        ArchiveError::SourceChanged
    );
}

#[test]
fn confirmed_overwrite_replaces_only_the_chosen_existing_file() {
    let fixture = two_entries();
    let file = TempArchive::new(&fixture.bytes);
    let destination = file.directory.join("existing.zip");
    fs::write(&destination, b"another application's data").unwrap();
    let source = file.open();
    let removed = BTreeSet::from([0]);
    let edits = ArchiveEdits {
        removed: &removed,
        renamed: &Renames::new(),
        utf8: &Utf8Conversions::new(),
    };
    let limits = StreamLimits::default();
    let cancel = CancellationToken::new();
    // Without the explicit overwrite decision an existing name stays intact.
    assert!(matches!(
        save_archive(
            &source,
            edits,
            SaveTarget::NewFile(&destination),
            &limits,
            &cancel
        ),
        Err(ArchiveError::DestinationExists(_))
    ));
    assert_eq!(
        fs::read(&destination).unwrap(),
        b"another application's data"
    );
    let saved = save_archive(
        &source,
        edits,
        SaveTarget::ReplaceExisting(&destination),
        &limits,
        &cancel,
    )
    .unwrap();
    assert_eq!(saved.report.publication, Publication::ReplaceExisting);
    assert_eq!(saved.snapshot.path(), destination);
    assert_eq!(names(&saved.snapshot), ["drop.txt"]);
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    assert_eq!(
        directory_names(&file.directory),
        BTreeSet::from(["existing.zip".to_owned(), "fixture.zip".to_owned()])
    );
    // A destination that disappeared is not recreated under replace semantics.
    let missing = file.directory.join("missing.zip");
    assert!(matches!(
        save_archive(
            &source,
            edits,
            SaveTarget::ReplaceExisting(&missing),
            &limits,
            &cancel
        ),
        Err(ArchiveError::InvalidDestination(_))
    ));
    assert!(!missing.exists());
}

#[test]
fn overwriting_the_source_through_save_as_is_reported_as_a_source_replacement() {
    let fixture = two_entries();
    let file = TempArchive::new(&fixture.bytes);
    let source = file.open();
    let saved = save_archive(
        &source,
        ArchiveEdits {
            removed: &BTreeSet::from([1]),
            renamed: &Renames::new(),
            utf8: &Utf8Conversions::new(),
        },
        SaveTarget::ReplaceExisting(&file.path),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(saved.report.publication, Publication::ReplaceSource);
    assert_eq!(names(&file.open()), ["keep.txt"]);
}

#[test]
fn read_only_and_multiply_linked_destinations_are_refused_before_any_output() {
    let fixture = two_entries();
    let file = TempArchive::new(&fixture.bytes);
    let source = file.open();
    let removed = BTreeSet::from([1]);
    let edits = ArchiveEdits {
        removed: &removed,
        renamed: &Renames::new(),
        utf8: &Utf8Conversions::new(),
    };
    let limits = StreamLimits::default();
    let cancel = CancellationToken::new();

    let read_only = file.directory.join("read-only.zip");
    fs::write(&read_only, b"protected").unwrap();
    let mut permissions = fs::metadata(&read_only).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&read_only, permissions).unwrap();
    let error = save_archive(
        &source,
        edits,
        SaveTarget::ReplaceExisting(&read_only),
        &limits,
        &cancel,
    )
    .unwrap_err();
    assert!(
        matches!(error, ArchiveError::DestinationNotWritable { .. }),
        "{error:?}"
    );
    assert_eq!(fs::read(&read_only).unwrap(), b"protected");

    let linked = file.directory.join("linked.zip");
    let other_name = file.directory.join("other-name.zip");
    fs::write(&linked, b"shared inode").unwrap();
    fs::hard_link(&linked, &other_name).unwrap();
    let error = save_archive(
        &source,
        edits,
        SaveTarget::ReplaceExisting(&linked),
        &limits,
        &cancel,
    )
    .unwrap_err();
    assert!(
        matches!(&error, ArchiveError::DestinationNotWritable { reason, .. } if reason.contains("hard links")),
        "{error:?}"
    );
    assert_eq!(fs::read(&linked).unwrap(), b"shared inode");
    assert_eq!(fs::read(&other_name).unwrap(), b"shared inode");

    let directory = file.directory.join("folder.zip");
    fs::create_dir(&directory).unwrap();
    assert!(matches!(
        save_archive(
            &source,
            edits,
            SaveTarget::ReplaceExisting(&directory),
            &limits,
            &cancel
        ),
        Err(ArchiveError::InvalidDestination(_))
    ));

    // Nothing was staged next to the refused destinations.
    assert!(
        directory_names(&file.directory)
            .iter()
            .all(|name| !name.starts_with(".arcforge-save-"))
    );
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    let mut permissions = fs::metadata(&read_only).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)] // Test cleanup only.
    permissions.set_readonly(false);
    fs::set_permissions(&read_only, permissions).unwrap();
}

#[cfg(unix)]
#[test]
fn a_symbolic_link_is_not_replaced_by_a_regular_file() {
    let fixture = two_entries();
    let file = TempArchive::new(&fixture.bytes);
    let target = file.directory.join("target.zip");
    fs::write(&target, b"link target").unwrap();
    let link = file.directory.join("link.zip");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let source = file.open();
    let error = save_archive(
        &source,
        ArchiveEdits {
            removed: &BTreeSet::from([1]),
            renamed: &Renames::new(),
            utf8: &Utf8Conversions::new(),
        },
        SaveTarget::ReplaceExisting(&link),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap_err();
    assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
    assert!(
        fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read(&target).unwrap(), b"link target");
}

#[test]
fn a_source_change_before_commit_keeps_the_other_applications_bytes() {
    let fixture = two_entries();
    let file = TempArchive::new(&fixture.bytes);
    let modified = fs::metadata(&file.path).unwrap().modified().unwrap();
    let result = provider::save_publication_with_hook(
        &file.path,
        &BTreeSet::from([1]),
        &file.path,
        Publication::ReplaceSource,
        &StreamLimits::default(),
        &CancellationToken::new(),
        || {
            // Same length and timestamp: only content verification sees it.
            let mut writer = OpenOptions::new().write(true).open(&file.path).unwrap();
            writer.seek(SeekFrom::End(-1)).unwrap();
            writer.write_all(b"X").unwrap();
            writer
                .set_times(FileTimes::new().set_modified(modified))
                .unwrap();
        },
    );
    assert_eq!(result.unwrap_err(), ArchiveError::SourceChanged);
    let mut expected = fixture.bytes.clone();
    *expected.last_mut().unwrap() = b'X';
    assert_eq!(fs::read(&file.path).unwrap(), expected);
    assert_eq!(
        directory_names(&file.directory),
        BTreeSet::from(["fixture.zip".to_owned()])
    );
}

#[test]
fn a_destination_written_after_planning_is_not_overwritten() {
    let fixture = two_entries();
    let file = TempArchive::new(&fixture.bytes);
    let destination = file.directory.join("existing.zip");
    fs::write(&destination, b"before").unwrap();
    let result = provider::save_publication_with_hook(
        &file.path,
        &BTreeSet::from([1]),
        &destination,
        Publication::ReplaceExisting,
        &StreamLimits::default(),
        &CancellationToken::new(),
        || fs::write(&destination, b"written by another app").unwrap(),
    );
    assert_eq!(result.unwrap_err(), ArchiveError::DestinationChanged);
    assert_eq!(fs::read(&destination).unwrap(), b"written by another app");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    assert_eq!(directory_names(&file.directory).len(), 2);
}

#[test]
fn cancellation_before_commit_leaves_the_source_unchanged() {
    let fixture = two_entries();
    let file = TempArchive::new(&fixture.bytes);
    let cancel = CancellationToken::new();
    let result = provider::save_publication_with_hook(
        &file.path,
        &BTreeSet::from([1]),
        &file.path,
        Publication::ReplaceSource,
        &StreamLimits::default(),
        &cancel,
        || cancel.cancel(),
    );
    assert_eq!(result.unwrap_err(), ArchiveError::Cancelled);
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    assert_eq!(directory_names(&file.directory).len(), 1);
}

#[test]
fn a_failed_replacement_keeps_both_the_original_and_the_verified_output() {
    let fixture = two_entries();
    let file = TempArchive::new(&fixture.bytes);
    provider::fail_next_replace(std::io::ErrorKind::PermissionDenied);
    let result = provider::save_publication_with_hook(
        &file.path,
        &BTreeSet::from([1]),
        &file.path,
        Publication::ReplaceSource,
        &StreamLimits::default(),
        &CancellationToken::new(),
        || {},
    );
    let ArchiveError::SaveNotPublished {
        reason,
        recovery_path,
    } = result.unwrap_err()
    else {
        panic!("expected a recoverable unpublished save");
    };
    assert!(reason.contains("injected replacement failure"), "{reason}");
    assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
    let recovery = PathBuf::from(recovery_path);
    assert!(recovery.starts_with(&file.directory));
    let recovered = open_archive(
        &recovery,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(names(&recovered), ["keep.txt"]);
    assert_eq!(preview(&recovered, 0).bytes, b"kept payload");
}

#[test]
fn zip64_documents_do_not_offer_replacement() {
    let file = TempArchive::new(&zip64_fixture().bytes);
    let snapshot = file.open();
    assert!(
        !snapshot
            .capabilities
            .supports(ArchiveCapability::ReplaceArchive)
    );
    assert!(matches!(
        save_archive(
            &snapshot,
            ArchiveEdits {
                removed: &BTreeSet::from([0]),
                renamed: &Renames::new(),
                utf8: &Utf8Conversions::new(),
            },
            SaveTarget::ReplaceSource,
            &StreamLimits::default(),
            &CancellationToken::new(),
        ),
        Err(ArchiveError::Unsupported(_))
    ));
    assert_eq!(fs::read(&file.path).unwrap(), zip64_fixture().bytes);
}
