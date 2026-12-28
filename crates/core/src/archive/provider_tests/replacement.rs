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
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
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
                archive_comment: None,
                new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
                files: &crate::archive::NO_STAGED_FILES,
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
        archive_comment: None,
        new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
        files: &crate::archive::NO_STAGED_FILES,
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
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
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
        archive_comment: None,
        new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
        files: &crate::archive::NO_STAGED_FILES,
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
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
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
fn a_lost_rename_reply_reports_the_committed_replacement() {
    let fixture = two_entries();
    let file = TempArchive::new(&fixture.bytes);
    let check_injection = provider::lose_next_replace_reply();
    let saved = provider::save_publication_with_hook(
        &file.path,
        &BTreeSet::from([1]),
        &file.path,
        Publication::ReplaceSource,
        &StreamLimits::default(),
        &CancellationToken::new(),
        || {},
    )
    .unwrap();
    check_injection();
    assert_eq!(saved.report.publication, Publication::ReplaceSource);
    assert_eq!(saved.report.entries_removed, 1);
    let reopened = file.open();
    assert_eq!(names(&reopened), ["keep.txt"]);
    assert_eq!(saved.metadata_revision, reopened.metadata_revision);
    assert_eq!(preview(&reopened, 0).bytes, b"kept payload");
    assert_eq!(
        directory_names(&file.directory),
        BTreeSet::from(["fixture.zip".to_owned()])
    );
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
    assert!(reason.contains("injected replacement failure"));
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
fn zip64_in_place_failure_preserves_the_source_then_the_same_edit_can_commit() {
    let original = zip64_fixture().bytes;
    let file = TempArchive::new(&original);
    let snapshot = file.open();
    assert!(
        snapshot
            .capabilities
            .supports(ArchiveCapability::ReplaceArchive)
    );
    let save = || {
        save_archive(
            &snapshot,
            ArchiveEdits {
                removed: &BTreeSet::from([0]),
                renamed: &Renames::new(),
                utf8: &Utf8Conversions::new(),
                archive_comment: None,
                new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
                files: &crate::archive::NO_STAGED_FILES,
            },
            SaveTarget::ReplaceSource,
            &StreamLimits::default(),
            &CancellationToken::new(),
        )
    };
    provider::fail_next_replace(std::io::ErrorKind::StorageFull);
    let Err(ArchiveError::SaveNotPublished { recovery_path, .. }) = save() else {
        panic!("verified copy should be recoverable after the failed replacement");
    };
    assert_eq!(fs::read(&file.path).unwrap(), original);
    let recovered = open_with_limits(Path::new(&recovery_path), &ArchiveLimits::default()).unwrap();
    assert!(recovered.entries.is_empty());
    let saved = save().unwrap();
    assert_eq!(saved.report.publication, Publication::ReplaceSource);
    assert!(saved.snapshot.entries.is_empty());
    assert!(file.open().entries.is_empty());
}

#[test]
fn an_automatic_source_retry_shares_read_and_time_budgets_with_the_first_attempt() {
    const RAW_LEN: usize = 512 * 1024;
    const TIME_BUDGET: Duration = Duration::from_secs(30);
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"retained.bin", &vec![42; RAW_LEN]),
            EntryFixture::stored(b"delete.txt", b"delete"),
        ],
        b"",
    );
    for (read_budget, elapsed_before_retry, expected_limit) in [
        (3 * RAW_LEN, [Duration::ZERO; 2], Some("bytes read")),
        (6 * RAW_LEN, [TIME_BUDGET; 2], Some("operation time budget")),
        (
            6 * RAW_LEN,
            [Duration::ZERO, TIME_BUDGET],
            Some("operation time budget"),
        ),
        (6 * RAW_LEN, [Duration::ZERO; 2], None),
    ] {
        let file = TempArchive::new(&fixture.bytes);
        let path = file.directory.join("copy.zip");
        let mut touched = false;
        let result = provider::save_revalidated_with_hook(
            &file.path,
            &BTreeSet::from([1]),
            &path,
            &StreamLimits {
                max_read_bytes: read_budget as u64,
                operation_timeout: TIME_BUDGET,
                ..StreamLimits::default()
            },
            elapsed_before_retry,
            || {
                if !touched {
                    let time = std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
                    rewrite_unchanged(&file.path, time);
                    touched = true;
                }
            },
        );
        assert!(touched, "the first attempt must reach publication");
        assert_eq!(fs::read(&file.path).unwrap(), fixture.bytes);
        if let Some(expected_limit) = expected_limit {
            let Err(ArchiveError::LimitExceeded(detail)) = result else {
                panic!("automatic retry should exhaust the {expected_limit} limit");
            };
            assert!(
                detail.contains(expected_limit),
                "expected the {expected_limit} limit"
            );
            assert!(!path.exists());
            assert_eq!(
                directory_names(&file.directory),
                BTreeSet::from(["fixture.zip".into()])
            );
        } else {
            let report = result.unwrap().report;
            assert!(report.source_revalidated && report.retained_crc32_verified);
            assert!(path.is_file());
            let reopened = open_with_limits(&path, &ArchiveLimits::default()).unwrap();
            assert_eq!(names(&reopened), ["retained.bin"]);
        }
    }
}

/// Platform attribute helpers for the metadata tests below.
#[cfg(any(target_os = "macos", target_os = "linux", windows))]
mod marks {
    use std::path::Path;
    #[cfg(windows)]
    use std::path::PathBuf;

    #[cfg(target_os = "macos")]
    pub const NOTE: &str = "com.example.arcforge-note";
    #[cfg(target_os = "linux")]
    pub const NOTE: &str = "user.arcforge-note";
    #[cfg(target_os = "macos")]
    pub const DOWNLOAD_MARK: &str = "com.apple.quarantine";
    pub const MARK_VALUE: &[u8] = b"0081;00000000;ArcForge test;";

    /// Set an extended attribute; `false` when the file system lacks them.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn set(path: &Path, name: &str, value: &[u8]) -> bool {
        match rustix::fs::setxattr(path, name, value, rustix::fs::XattrFlags::empty()) {
            Ok(()) => true,
            Err(rustix::io::Errno::NOTSUP) => false,
            Err(error) => panic!("set {name}: {error}"),
        }
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub fn get(path: &Path, name: &str) -> Option<Vec<u8>> {
        let mut value = vec![0_u8; 4096];
        rustix::fs::getxattr(path, name, &mut value[..])
            .ok()
            .map(|length| value[..length].to_vec())
    }

    #[cfg(windows)]
    fn stream(path: &Path) -> PathBuf {
        let mut name = path.as_os_str().to_owned();
        name.push(":Zone.Identifier");
        PathBuf::from(name)
    }

    /// Mark a file as downloaded from the internet.
    pub fn set_download_mark(path: &Path) -> bool {
        #[cfg(target_os = "macos")]
        return set(path, DOWNLOAD_MARK, MARK_VALUE);
        #[cfg(target_os = "linux")]
        return {
            let _ = path;
            false
        };
        #[cfg(windows)]
        return std::fs::write(stream(path), MARK_VALUE).is_ok();
    }

    pub fn download_mark(path: &Path) -> Option<Vec<u8>> {
        #[cfg(target_os = "macos")]
        return get(path, DOWNLOAD_MARK);
        #[cfg(target_os = "linux")]
        return {
            let _ = path;
            None
        };
        #[cfg(windows)]
        return std::fs::read(stream(path)).ok();
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn save_in_place_keeps_extended_attributes_and_the_download_mark() {
    let file = TempArchive::new(&two_entries().bytes);
    if !marks::set(&file.path, marks::NOTE, b"kept note") {
        eprintln!("skipped: the temporary file system has no extended attributes");
        return;
    }
    let marked = marks::set_download_mark(&file.path);
    let source = file.open();
    let saved = save_archive(
        &source,
        ArchiveEdits {
            removed: &BTreeSet::from([1]),
            renamed: &Renames::new(),
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
        },
        SaveTarget::ReplaceSource,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(
        saved.report.post_commit_warnings.is_empty(),
        "{:?}",
        saved.report.post_commit_warnings
    );
    assert_eq!(names(&file.open()), ["keep.txt"]);
    assert_eq!(
        marks::get(&file.path, marks::NOTE).as_deref(),
        Some(&b"kept note"[..])
    );
    if marked {
        assert_eq!(
            marks::download_mark(&file.path).as_deref(),
            Some(marks::MARK_VALUE)
        );
    }
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn a_new_copy_keeps_the_sources_download_mark_only() {
    let file = TempArchive::new(&two_entries().bytes);
    assert!(
        marks::set_download_mark(&file.path),
        "mark the fixture as downloaded"
    );
    #[cfg(target_os = "macos")]
    assert!(marks::set(&file.path, marks::NOTE, b"source note"));
    let source = file.open();
    let copy = file.directory.join("copy.zip");
    save_archive(
        &source,
        ArchiveEdits {
            removed: &BTreeSet::from([1]),
            renamed: &Renames::new(),
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
        },
        SaveTarget::NewFile(&copy),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(
        marks::download_mark(&copy).as_deref(),
        Some(marks::MARK_VALUE)
    );
    // Other attributes describe the source file, not the new copy.
    #[cfg(target_os = "macos")]
    assert_eq!(marks::get(&copy, marks::NOTE), None);
}

#[cfg(windows)]
#[test]
fn save_in_place_keeps_the_windows_download_mark() {
    let file = TempArchive::new(&two_entries().bytes);
    assert!(
        marks::set_download_mark(&file.path),
        "mark the fixture as downloaded"
    );
    let source = file.open();
    save_archive(
        &source,
        ArchiveEdits {
            removed: &BTreeSet::from([1]),
            renamed: &Renames::new(),
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
        },
        SaveTarget::ReplaceSource,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(
        marks::download_mark(&file.path).as_deref(),
        Some(marks::MARK_VALUE)
    );
}

#[cfg(unix)]
#[test]
fn save_through_a_symbolic_link_replaces_its_file_and_keeps_the_link() {
    let file = TempArchive::new(&two_entries().bytes);
    let link = file.directory.join("link.zip");
    std::os::unix::fs::symlink(&file.path, &link).unwrap();
    let source = open_archive(
        &link,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let saved = save_archive(
        &source,
        ArchiveEdits {
            removed: &BTreeSet::from([1]),
            renamed: &Renames::new(),
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
        },
        SaveTarget::ReplaceSource,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(saved.report.publication, Publication::ReplaceSource);
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(names(&file.open()), ["keep.txt"]);
    assert_eq!(
        fs::canonicalize(saved.snapshot.path()).unwrap(),
        fs::canonicalize(&file.path).unwrap()
    );
}

fn save_in_place(source: &ArchiveSnapshot) -> Result<SavedArchive, ArchiveError> {
    save_archive(
        source,
        ArchiveEdits {
            removed: &BTreeSet::from([1]),
            renamed: &Renames::new(),
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
        },
        SaveTarget::ReplaceSource,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
}

#[test]
fn a_touched_source_with_unchanged_bytes_is_revalidated_and_saved() {
    let file = TempArchive::new(&two_entries().bytes);
    let source = file.open();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(120);
    rewrite_unchanged(&file.path, later);
    let saved = save_in_place(&source).unwrap();
    assert!(saved.report.source_revalidated);
    assert_eq!(names(&file.open()), ["keep.txt"]);
}

#[test]
fn a_byte_identical_replacement_is_revalidated_and_saved() {
    let fixture = two_entries();
    let file = TempArchive::new(&fixture.bytes);
    let source = file.open();
    // Another application writes the same bytes to a new file and renames it
    // over the archive, which changes the file's identity.
    let copy = file.directory.join("sync-copy.tmp");
    fs::write(&copy, &fixture.bytes).unwrap();
    fs::rename(&copy, &file.path).unwrap();
    let saved = save_in_place(&source).unwrap();
    assert!(saved.report.source_revalidated);
    assert_eq!(names(&file.open()), ["keep.txt"]);
    assert_eq!(
        directory_names(&file.directory),
        BTreeSet::from(["fixture.zip".to_owned()])
    );
}

#[test]
fn a_header_change_by_another_application_is_still_refused() {
    let fixture = two_entries();
    let file = TempArchive::new(&fixture.bytes);
    let source = file.open();
    let mut changed = fixture.bytes.clone();
    let comment = changed
        .windows(b"archive comment".len())
        .rposition(|window| window == b"archive comment")
        .unwrap();
    changed[comment] = b'A';
    fs::write(&file.path, &changed).unwrap();
    assert_eq!(
        save_in_place(&source).unwrap_err(),
        ArchiveError::SourceChanged
    );
    assert_eq!(fs::read(&file.path).unwrap(), changed);
}

fn change_payload(bytes: &mut [u8]) {
    let payload = bytes
        .windows(b"kept payload".len())
        .position(|window| window == b"kept payload")
        .unwrap();
    bytes[payload] = b'K';
}

#[test]
fn a_payload_change_behind_unchanged_headers_is_found_and_named_as_a_change() {
    let mut changed = two_entries().bytes;
    let file = TempArchive::new(&changed);
    let source = file.open();
    // Two writes can share both timestamps on Windows. Give the second
    // write a distinct time so the reader has evidence of a change.
    let modified = fs::metadata(&file.path).unwrap().modified().unwrap();
    change_payload(&mut changed);
    fs::write(&file.path, &changed).unwrap();
    OpenOptions::new()
        .write(true)
        .open(&file.path)
        .unwrap()
        .set_modified(modified + Duration::from_secs(120))
        .unwrap();
    assert_ne!(
        fs::metadata(&file.path).unwrap().modified().unwrap(),
        modified
    );
    assert_eq!(
        save_in_place(&source).unwrap_err(),
        ArchiveError::SourceChanged
    );
    assert_eq!(fs::read(&file.path).unwrap(), changed);
    assert_eq!(
        directory_names(&file.directory),
        BTreeSet::from(["fixture.zip".to_owned()])
    );
}

#[test]
fn a_payload_already_damaged_at_open_still_fails_its_checksum_on_save() {
    let mut damaged = two_entries().bytes;
    change_payload(&mut damaged);
    let file = TempArchive::new(&damaged);
    let error = save_in_place(&file.open()).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::InvalidArchive(reason) if reason.contains("checksum")),
        "{error:?}"
    );
    assert_eq!(fs::read(&file.path).unwrap(), damaged);
    assert_eq!(
        directory_names(&file.directory),
        BTreeSet::from(["fixture.zip".to_owned()])
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_source_is_reported_as_it_is_not_as_a_change() {
    use std::os::unix::fs::PermissionsExt;
    let file = TempArchive::new(&two_entries().bytes);
    let source = file.open();
    fs::set_permissions(&file.path, fs::Permissions::from_mode(0o000)).unwrap();
    let readable = fs::File::open(&file.path).is_ok();
    let result = revalidate_archive(
        &source,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    );
    fs::set_permissions(&file.path, fs::Permissions::from_mode(0o644)).unwrap();
    if readable {
        // Running with privileges that ignore file modes; nothing to check.
        return;
    }
    assert!(
        matches!(result, Err(ArchiveError::Io(_))),
        "{:?}",
        result.err()
    );
}

#[test]
fn revalidating_a_deleted_source_is_a_change() {
    let file = TempArchive::new(&two_entries().bytes);
    let source = file.open();
    fs::remove_file(&file.path).unwrap();
    assert_eq!(
        revalidate_archive(
            &source,
            &ArchiveLimits::default(),
            &CancellationToken::new()
        )
        .err(),
        Some(ArchiveError::SourceChanged)
    );
}

/// A source replaced by the last file of a split ZIP is a change, as one
/// replaced by a damaged or unsupported file is: the document is not
/// reopened, and the set's missing files are not asked for.
#[test]
fn revalidating_a_source_replaced_by_a_split_zip_file_is_a_change() {
    let fixture = two_entries();
    let file = TempArchive::new(&fixture.bytes);
    let source = file.open();
    let mut split = fixture.bytes.clone();
    split[fixture.eocd_offset + 4..fixture.eocd_offset + 8].copy_from_slice(&[1, 0, 1, 0]);
    fs::write(&file.path, &split).unwrap();
    // The file now ends a set of two files, and asks for the first.
    assert!(matches!(
        open_with_limits(&file.path, &ArchiveLimits::default()),
        Err(ArchiveError::MissingSidecar { .. })
    ));
    assert_eq!(
        revalidate_archive(
            &source,
            &ArchiveLimits::default(),
            &CancellationToken::new()
        )
        .err(),
        Some(ArchiveError::SourceChanged)
    );
}

#[cfg(any(target_os = "macos", windows))]
fn save_over(source: &ArchiveSnapshot, target: &std::path::Path) -> SavedArchive {
    save_archive(
        source,
        ArchiveEdits {
            removed: &BTreeSet::from([1]),
            renamed: &Renames::new(),
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
            files: &crate::archive::NO_STAGED_FILES,
        },
        SaveTarget::ReplaceExisting(target),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn saving_over_another_file_carries_the_sources_download_mark() {
    let file = TempArchive::new(&two_entries().bytes);
    assert!(
        marks::set_download_mark(&file.path),
        "mark the fixture as downloaded"
    );
    let source = file.open();
    let other = file.directory.join("other.zip");
    fs::write(&other, two_entries().bytes).unwrap();
    assert_eq!(marks::download_mark(&other), None);
    let saved = save_over(&source, &other);
    assert_eq!(
        marks::download_mark(&other).as_deref(),
        Some(marks::MARK_VALUE)
    );
    assert!(saved.report.post_commit_warnings.is_empty());
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn saving_an_unmarked_source_over_a_marked_file_keeps_that_mark() {
    let file = TempArchive::new(&two_entries().bytes);
    let source = file.open();
    let other = file.directory.join("other.zip");
    fs::write(&other, two_entries().bytes).unwrap();
    assert!(marks::set_download_mark(&other), "mark the other file");
    save_over(&source, &other);
    assert_eq!(
        marks::download_mark(&other).as_deref(),
        Some(marks::MARK_VALUE)
    );
}

#[test]
fn save_copy_reports_success_when_the_link_exists_after_a_lost_reply() {
    let original = zip_fixture(&[EntryFixture::stored(b"source", b"data")], b"");
    let file = TempArchive::new(&original.bytes);
    let destination = file.directory.join("copy.zip");
    provider::lose_next_link_reply();
    let result = provider::save_with_publish_hook(
        &file.path,
        &BTreeSet::from([0]),
        &destination,
        &StreamLimits::default(),
        &CancellationToken::new(),
        || {},
    )
    .unwrap();
    assert_eq!(Path::new(&result.report.destination), destination);
    let published = open_archive(
        &destination,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(published.entries.is_empty());
    assert!(destination.is_file());
    assert_eq!(fs::read(file.path.as_path()).unwrap(), original.bytes);
}

/// A link that failed without saying whether it took effect, and did not,
/// keeps its error, and a file another program put under the name stays
/// as it is (#227).
#[test]
fn save_copy_keeps_the_error_of_a_link_that_did_not_take_effect() {
    let original = zip_fixture(&[EntryFixture::stored(b"source", b"data")], b"");
    for other in [None, Some(&b"another program's file"[..])] {
        let file = TempArchive::new(&original.bytes);
        let destination = file.directory.join("copy.zip");
        let before = directory_names(&file.directory);
        provider::fail_next_link(other);
        let error = provider::save_with_publish_hook(
            &file.path,
            &BTreeSet::from([0]),
            &destination,
            &StreamLimits::default(),
            &CancellationToken::new(),
            || {},
        )
        .unwrap_err();
        assert!(
            matches!(&error, ArchiveError::Io(text) if text.contains("injected link failure")
                && text.contains("an exclusive hard link")),
            "expected the injected exclusive hard-link failure"
        );
        match other {
            None => {
                assert!(!destination.exists());
                assert_eq!(directory_names(&file.directory), before);
            }
            Some(bytes) => assert_eq!(fs::read(&destination).unwrap(), bytes),
        }
        assert_eq!(fs::read(file.path.as_path()).unwrap(), original.bytes);
    }
}

#[cfg(unix)]
#[test]
fn a_fifo_claiming_the_save_name_does_not_block_publication() {
    use std::os::unix::fs::FileTypeExt;
    let original = zip_fixture(&[EntryFixture::stored(b"source", b"data")], b"");
    let file = TempArchive::new(&original.bytes);
    let destination = file.directory.join("pipe.zip");
    let (ready, finished) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let save = scope.spawn(|| {
            let result = provider::save_with_publish_hook(
                &file.path,
                &BTreeSet::from([0]),
                &destination,
                &StreamLimits::default(),
                &CancellationToken::new(),
                || {
                    let status = std::process::Command::new("mkfifo")
                        .arg(&destination)
                        .status()
                        .unwrap();
                    assert!(status.success());
                },
            );
            ready.send(()).unwrap();
            result
        });
        let completed = finished.recv_timeout(Duration::from_secs(5));
        // If a regression opens the FIFO for blocking reads, release its
        // waiter before joining the test thread and reporting the failure.
        let _wake = completed.is_err().then(|| {
            rustix::fs::open(
                &destination,
                rustix::fs::OFlags::RDWR | rustix::fs::OFlags::NONBLOCK,
                rustix::fs::Mode::empty(),
            )
        });
        let result = save.join().unwrap();
        assert!(
            completed.is_ok(),
            "ZIP publication waited for a FIFO writer"
        );
        assert!(matches!(result, Err(ArchiveError::DestinationExists(_))));
    });
    assert!(
        fs::symlink_metadata(&destination)
            .unwrap()
            .file_type()
            .is_fifo()
    );
    assert_eq!(fs::read(&file.path).unwrap(), original.bytes);
}
