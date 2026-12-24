//! Staged empty folders and their directory records.

use super::*;

fn edits<'a>(
    removed: &'a BTreeSet<EntryId>,
    renamed: &'a Renames,
    new_folders: &'a NewFolders,
) -> ArchiveEdits<'a> {
    static UTF8: Utf8Conversions = Utf8Conversions::new();
    ArchiveEdits {
        removed,
        renamed,
        utf8: &UTF8,
        archive_comment: None,
        new_folders,
        files: &crate::archive::NO_STAGED_FILES,
    }
}

fn tree() -> ZipFixture {
    zip_fixture(
        &[
            EntryFixture::stored(b"docs/", b""),
            EntryFixture::stored(b"docs/guide.txt", b"guide"),
            EntryFixture::deflated(b"docs/img/logo.png", b"logo bytes"),
            EntryFixture::stored(b"notes.txt", b"notes"),
        ],
        b"",
    )
}

fn folders(paths: &[&str]) -> NewFolders {
    paths.iter().map(|path| Arc::from(*path)).collect()
}

fn new_folder(
    source: &ArchiveSnapshot,
    new_folders: &NewFolders,
    parent: &str,
    name: &str,
) -> Result<Arc<str>, ArchiveError> {
    plan_new_folder(
        source,
        edits(&BTreeSet::new(), &Renames::new(), new_folders),
        parent,
        name,
        &CancellationToken::new(),
    )
}

#[test]
fn a_new_folder_is_saved_as_an_explicit_directory_record() {
    let fixture = tree();
    let archive = TempArchive::new(&fixture.bytes);
    let source = Arc::new(archive.open());
    let none = NewFolders::new();
    let folder = new_folder(&source, &none, "docs/", "Reports").unwrap();
    assert_eq!(&*folder, "docs/Reports/");
    let staged = NewFolders::from([folder, Arc::from("Empty/")]);

    let destination = archive.directory.join("folders.zip");
    let saved = save_archive(
        &source,
        edits(&BTreeSet::new(), &Renames::new(), &staged),
        SaveTarget::NewFile(&destination),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(saved.report.folders_created, 2);
    assert_eq!(saved.report.entries_retained, 4);
    let names = saved
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            "docs/",
            "docs/guide.txt",
            "docs/img/logo.png",
            "notes.txt",
            "Empty/",
            "docs/Reports/",
        ]
    );
    for entry in &saved.snapshot.entries[4..] {
        assert!(entry.is_directory, "{}", entry.name.display);
        assert_eq!(entry.name.state, NameState::Resolved);
        assert_eq!((entry.size, entry.compressed_size), (0, 0));
        assert_eq!(entry.compression_method, 0);
        assert_eq!(entry.flags & 0x0800, 0x0800, "UTF-8 name flag");
        assert_eq!(entry.unix_mode, Some(0o40755));
        assert!(entry.modified.is_some());
        // Only the modification time, in the extended timestamp field.
        assert!(entry.raw_extra_hex.starts_with("5554050001"));
        assert_eq!(entry.raw_extra_hex, entry.raw_local_extra_hex);
    }
    assert_eq!(preview(&saved.snapshot, 2).bytes, b"logo bytes");
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}

#[test]
fn a_new_folder_name_follows_the_portable_name_rules() {
    let fixture = tree();
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let none = NewFolders::new();
    for (parent, name) in [
        ("", ""),
        ("", "a/b"),
        ("", ".."),
        ("", "con"),
        ("", "trailing."),
        // Already a folder, or the same name in another case or form.
        ("", "docs"),
        ("", "DOCS"),
        ("docs", "IMG"),
        // A file has that name.
        ("", "Notes.txt"),
        // No such parent.
        ("missing", "child"),
        ("/docs", "child"),
    ] {
        assert!(
            matches!(
                new_folder(&source, &none, parent, name),
                Err(ArchiveError::Unsupported(_))
            ),
            "{parent:?} / {name:?}"
        );
    }
    let staged = folders(&["docs/Reports/"]);
    for (parent, name) in [("docs", "Reports"), ("docs", "reports")] {
        assert!(
            new_folder(&source, &staged, parent, name).is_err(),
            "{parent:?} / {name:?}"
        );
    }
    // A staged new folder can hold another one.
    assert_eq!(
        &*new_folder(&source, &staged, "docs/Reports", "2026").unwrap(),
        "docs/Reports/2026/"
    );
    // A deleted folder is gone, so its name is free again.
    let removed = BTreeSet::from([0, 1, 2]);
    assert_eq!(
        &*plan_new_folder(
            &source,
            edits(&removed, &Renames::new(), &none),
            "",
            "docs",
            &CancellationToken::new(),
        )
        .unwrap(),
        "docs/"
    );
}

#[test]
fn new_folders_follow_the_folder_that_moves_or_is_renamed() {
    let fixture = tree();
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let removed = BTreeSet::new();
    let none = Renames::new();
    let cancel = CancellationToken::new();
    let staged = folders(&["docs/Reports/", "Empty/"]);

    let moved = plan_move(
        &source,
        edits(&removed, &none, &staged),
        &[RenameTarget::Folder("docs")],
        "Empty",
        &cancel,
    )
    .unwrap();
    assert_eq!(moved.renamed[&1].as_ref(), "Empty/docs/guide.txt");
    assert_eq!(
        moved.new_folders,
        folders(&["Empty/", "Empty/docs/Reports/"])
    );

    let renamed = plan_rename_with_edits(
        &source,
        edits(&removed, &none, &staged),
        RenameTarget::Folder("docs"),
        "manuals",
        &cancel,
    )
    .unwrap();
    assert_eq!(
        renamed.new_folders,
        folders(&["Empty/", "manuals/Reports/"])
    );

    // A new folder alone can be moved and renamed; no entry changes.
    let moved = plan_move(
        &source,
        edits(&removed, &none, &staged),
        &[RenameTarget::Folder("docs/Reports/")],
        "",
        &cancel,
    )
    .unwrap();
    assert!(moved.renamed.is_empty());
    assert_eq!(moved.new_folders, folders(&["Empty/", "Reports/"]));
    let renamed = plan_rename_with_edits(
        &source,
        edits(&removed, &none, &staged),
        RenameTarget::Folder("Empty"),
        "Drafts",
        &cancel,
    )
    .unwrap();
    assert!(renamed.renamed.is_empty());
    assert_eq!(renamed.new_folders, folders(&["Drafts/", "docs/Reports/"]));
}

#[test]
fn files_move_into_a_new_folder_and_save_with_its_record() {
    let fixture = tree();
    let archive = TempArchive::new(&fixture.bytes);
    let source = Arc::new(archive.open());
    let removed = BTreeSet::new();
    let staged = folders(&["docs/Reports/"]);
    let plan = plan_move(
        &source,
        edits(&removed, &Renames::new(), &staged),
        &[RenameTarget::Entry(3)],
        "docs/Reports",
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(plan.renamed[&3].as_ref(), "docs/Reports/notes.txt");
    assert_eq!(plan.new_folders, staged);
    let destination = archive.directory.join("filed.zip");
    let saved = save_archive(
        &source,
        edits(&removed, &plan.renamed, &plan.new_folders),
        SaveTarget::NewFile(&destination),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let names = saved
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            "docs/",
            "docs/guide.txt",
            "docs/img/logo.png",
            "docs/Reports/notes.txt",
            "docs/Reports/",
        ]
    );
    assert_eq!(preview(&saved.snapshot, 3).bytes, b"notes");
}

#[test]
fn a_rename_or_move_never_merges_with_a_new_folder() {
    let fixture = tree();
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let removed = BTreeSet::new();
    let none = Renames::new();
    let cancel = CancellationToken::new();
    let staged = folders(&["img/", "Reports/"]);
    // docs/img would merge with the new root folder img.
    assert!(
        plan_move(
            &source,
            edits(&removed, &none, &staged),
            &[RenameTarget::Folder("docs/img")],
            "",
            &cancel,
        )
        .is_err()
    );
    // A file cannot take a new folder's name, in any case.
    for name in ["Reports", "reports"] {
        assert!(
            plan_rename_with_edits(
                &source,
                edits(&removed, &none, &staged),
                RenameTarget::Entry(3),
                name,
                &cancel,
            )
            .is_err(),
            "{name}"
        );
    }
    // Nor can a folder be renamed onto one, even a folder without a
    // directory record whose children would otherwise just join it.
    assert!(
        plan_rename_with_edits(
            &source,
            edits(&removed, &none, &staged),
            RenameTarget::Folder("docs"),
            "IMG",
            &cancel,
        )
        .is_err()
    );
    let sibling = folders(&["docs/pics/"]);
    assert!(
        plan_rename_with_edits(
            &source,
            edits(&removed, &none, &sibling),
            RenameTarget::Folder("docs/img"),
            "pics",
            &cancel,
        )
        .is_err()
    );
}

#[test]
fn saving_rechecks_new_folders_against_the_entries() {
    let fixture = tree();
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let destination = archive.directory.join("count.zip");
    let long = format!("{}/", "x".repeat(4_100));
    for staged in [
        folders(&["notes.txt/"]),
        folders(&["docs/"]),
        folders(&["Docs/new/"]),
        folders(&["a/", "A/"]),
        // Paths that never come from New Folder are refused all the same.
        folders(&["../escape/"]),
        folders(&["C:/new/"]),
        #[cfg(windows)]
        folders(&["con/"]),
        #[cfg(windows)]
        folders(&["x\\y/"]),
        #[cfg(windows)]
        folders(&["trailing./"]),
        folders(&["a//b/"]),
        folders(&["/root/"]),
        folders(&["no-slash"]),
        folders(&[long.as_str()]),
    ] {
        assert!(
            save_archive(
                &source,
                edits(&BTreeSet::new(), &Renames::new(), &staged),
                SaveTarget::NewFile(&destination),
                &StreamLimits::default(),
                &CancellationToken::new(),
            )
            .is_err(),
            "{staged:?}"
        );
        assert!(!destination.exists());
    }
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}

#[test]
fn a_moved_new_folder_path_is_checked_again() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"aux/", b""),
            EntryFixture::stored(b"deep/", b""),
        ],
        b"",
    );
    let archive = TempArchive::new(&fixture.bytes);
    let source = Arc::new(archive.open());
    let none = Renames::new();
    let removed = BTreeSet::new();
    let cancel = CancellationToken::new();
    // Windows refuses a reserved device name for a moved file, so also for a
    // moved new folder. Elsewhere the folder `aux` is like any other.
    let staged = folders(&["Reports/"]);
    let moved = plan_move(
        &source,
        edits(&removed, &none, &staged),
        &[RenameTarget::Folder("Reports/")],
        "aux",
        &cancel,
    );
    if cfg!(windows) {
        let error = moved.unwrap_err();
        assert!(
            error
                .to_string()
                .contains("does not allow the name \"aux\""),
            "{error}"
        );
    } else {
        assert_eq!(moved.unwrap().new_folders, folders(&["aux/Reports/"]));
    }
    // A path of 4,094 bytes fits the limit until the move adds "deep/".
    let top = "a".repeat(250);
    let path = format!("{}{}", format!("{top}/").repeat(16), "b".repeat(78));
    assert_eq!(path.len(), 4_094);
    let staged = NewFolders::from([Arc::from(format!("{path}/"))]);
    let error = plan_move(
        &source,
        edits(&removed, &none, &staged),
        &[RenameTarget::Folder(&top)],
        "deep",
        &cancel,
    )
    .unwrap_err();
    assert!(error.to_string().contains("length limit"), "{error}");
}

#[test]
fn a_folder_spelled_two_ways_in_the_archive_still_takes_new_folders() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"Docs/a.txt", b"a"),
            EntryFixture::stored(b"docs/b.txt", b"b"),
        ],
        b"",
    );
    let archive = TempArchive::new(&fixture.bytes);
    let source = Arc::new(archive.open());
    let none = NewFolders::new();
    for parent in ["Docs", "docs"] {
        let folder = new_folder(&source, &none, parent, "Reports").unwrap();
        assert_eq!(&*folder, format!("{parent}/Reports/"));
    }
    // A third spelling would add another folder that differs only in case.
    let error = new_folder(&source, &none, "DOCS", "Reports").unwrap_err();
    assert!(
        error.to_string().contains("already exists")
            || error.to_string().contains("does not exist"),
        "{error}"
    );
}

#[test]
fn a_new_folder_promotes_the_count_to_zip64_within_the_operation_limit() {
    // 65,534 entries plus one folder reach the classic ZIP maximum of 65,535,
    // which the end record reserves for ZIP64.
    let names: Vec<_> = (0..65_534).map(|index| format!("{index:05}")).collect();
    let entries: Vec<_> = names
        .iter()
        .map(|name| EntryFixture::stored(name.as_bytes(), b""))
        .collect();
    let fixture = zip_fixture(&entries, b"");
    let archive = TempArchive::new(&fixture.bytes);
    // The user opens the archive and saves it, so neither open has the
    // background budget's 15 seconds, which a loaded machine can exceed.
    let source = open_with_limits(&archive.path, &ArchiveLimits::user_started()).unwrap();
    let destination = archive.directory.join("count.zip");
    let staged = folders(&["Reports/"]);
    let error = save_archive(
        &source,
        edits(&BTreeSet::new(), &Renames::new(), &staged),
        SaveTarget::NewFile(&destination),
        &StreamLimits {
            max_entries: 65_534,
            ..StreamLimits::default()
        },
        &CancellationToken::new(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("entry count"), "{error}");
    assert!(!destination.exists());
    let saved = save_archive(
        &source,
        edits(&BTreeSet::new(), &Renames::new(), &staged),
        SaveTarget::NewFile(&destination),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let reopened = open_with_limits(&destination, &ArchiveLimits::user_started()).unwrap();
    assert_eq!(saved.snapshot.capabilities(), reopened.capabilities());
    assert_eq!(reopened.capabilities().format.id, "zip64");
    assert_eq!(reopened.entries.len(), 65_535);
    assert_eq!(reopened.entries.last().unwrap().name.display, "Reports/");
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}
