//! Moving entries and folders between folders.

use super::*;

fn edits<'a>(removed: &'a BTreeSet<EntryId>, renamed: &'a Renames) -> ArchiveEdits<'a> {
    static UTF8: Utf8Conversions = Utf8Conversions::new();
    ArchiveEdits {
        removed,
        renamed,
        utf8: &UTF8,
        archive_comment: None,
        new_folders: &crate::archive::editing::NO_NEW_FOLDERS,
        files: &crate::archive::NO_STAGED_FILES,
    }
}

fn plan(
    source: &ArchiveSnapshot,
    removed: &BTreeSet<EntryId>,
    targets: &[RenameTarget<'_>],
    destination: &str,
) -> Result<Renames, ArchiveError> {
    plan_move(
        source,
        edits(removed, &Renames::new()),
        targets,
        destination,
        &CancellationToken::new(),
    )
    .map(|plan| plan.renamed)
}

fn tree() -> ZipFixture {
    zip_fixture(
        &[
            EntryFixture::stored(b"docs/", b""),
            EntryFixture::stored(b"docs/guide.txt", b"guide"),
            EntryFixture::deflated(b"docs/img/logo.png", b"logo bytes"),
            EntryFixture::stored(b"notes.txt", b"notes"),
            EntryFixture::stored(b"archive/", b""),
            EntryFixture::stored(b"archive/old.txt", b"old"),
        ],
        b"",
    )
}

#[test]
fn a_file_and_a_folder_move_with_their_identity_and_payloads() {
    let fixture = tree();
    let archive = TempArchive::new(&fixture.bytes);
    let source = Arc::new(archive.open());
    let removed = BTreeSet::new();
    let renamed = plan(
        &source,
        &removed,
        &[
            RenameTarget::Folder("docs"),
            // Inside a selected folder: it moves with the folder.
            RenameTarget::Entry(1),
            RenameTarget::Entry(3),
        ],
        "archive/",
    )
    .unwrap();
    let names = renamed
        .iter()
        .map(|(id, name)| (*id, &**name))
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        [
            (0, "archive/docs/"),
            (1, "archive/docs/guide.txt"),
            (2, "archive/docs/img/logo.png"),
            (3, "archive/notes.txt"),
        ]
    );
    let projected = project_names(
        &source,
        edits(&removed, &renamed),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(projected.entries[2].id, 2);
    assert_eq!(
        projected.entries[2].name.display,
        "archive/docs/img/logo.png"
    );

    let destination = archive.directory.join("moved.zip");
    let saved = save_archive(
        &source,
        edits(&removed, &renamed),
        SaveTarget::NewFile(&destination),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let saved_names = saved
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        saved_names,
        [
            "archive/docs/",
            "archive/docs/guide.txt",
            "archive/docs/img/logo.png",
            "archive/notes.txt",
            "archive/",
            "archive/old.txt",
        ]
    );
    assert_eq!(preview(&saved.snapshot, 2).bytes, b"logo bytes");
    assert_eq!(preview(&saved.snapshot, 5).bytes, b"old");
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}

#[test]
fn moving_to_the_root_and_moving_in_place() {
    let fixture = tree();
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let removed = BTreeSet::new();
    let renamed = plan(&source, &removed, &[RenameTarget::Folder("docs/img")], "").unwrap();
    assert_eq!(renamed.get(&2).map(|name| &**name), Some("img/logo.png"));
    // Items already in the destination are unchanged.
    assert!(
        plan(&source, &removed, &[RenameTarget::Entry(3)], "")
            .unwrap()
            .is_empty()
    );
    assert!(
        plan(&source, &removed, &[RenameTarget::Entry(1)], "docs")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_folder_cannot_move_into_itself_or_a_missing_folder() {
    let fixture = tree();
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let removed = BTreeSet::new();
    for destination in ["docs", "docs/img", "docs/"] {
        assert!(
            matches!(
                plan(&source, &removed, &[RenameTarget::Folder("docs")], destination),
                Err(ArchiveError::Unsupported(reason)) if reason.contains("into itself")
            ),
            "{destination}"
        );
    }
    assert!(matches!(
        plan(&source, &removed, &[RenameTarget::Entry(0)], "docs/img"),
        Err(ArchiveError::Unsupported(reason)) if reason.contains("into itself")
    ));
    for destination in ["missing", "/docs", "docs//img", "notes.txt"] {
        assert!(
            matches!(
                plan(&source, &removed, &[RenameTarget::Entry(3)], destination),
                Err(ArchiveError::Unsupported(_))
            ),
            "{destination}"
        );
    }
    // A staged deletion removes the destination and the moved entry.
    let removed = BTreeSet::from([4, 5]);
    assert!(plan(&source, &removed, &[RenameTarget::Entry(3)], "archive").is_err());
    let removed = BTreeSet::from([3]);
    assert!(matches!(
        plan(&source, &removed, &[RenameTarget::Entry(3)], "docs"),
        Err(ArchiveError::EntryNotFound(3))
    ));
}

#[test]
fn collisions_are_refused_before_anything_is_staged() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"a/readme.txt", b"a"),
            EntryFixture::stored(b"b/README.TXT", b"b"),
            EntryFixture::stored(b"b/shared/x.txt", b"x"),
            EntryFixture::stored(b"shared/y.txt", b"y"),
        ],
        b"",
    );
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let removed = BTreeSet::new();
    // Portable case folding treats readme.txt and README.TXT as one path.
    assert!(matches!(
        plan(&source, &removed, &[RenameTarget::Entry(0)], "b"),
        Err(ArchiveError::PathCollision { .. })
    ));
    // A moved folder does not merge into an existing folder of that name.
    assert!(matches!(
        plan(&source, &removed, &[RenameTarget::Folder("shared")], "b"),
        Err(ArchiveError::PathCollision { .. })
    ));
    // Two selected items cannot land on one name.
    assert!(matches!(
        plan(
            &source,
            &removed,
            &[RenameTarget::Entry(0), RenameTarget::Entry(1)],
            ""
        ),
        Err(ArchiveError::PathCollision { .. })
    ));
    // Removing the existing entry frees the name.
    let removed = BTreeSet::from([1]);
    assert_eq!(
        plan(&source, &removed, &[RenameTarget::Entry(0)], "b")
            .unwrap()
            .get(&0)
            .map(|name| &**name),
        Some("b/readme.txt")
    );
}

#[test]
fn a_move_after_a_staged_rename_uses_the_effective_names() {
    let fixture = tree();
    let archive = TempArchive::new(&fixture.bytes);
    let source = Arc::new(archive.open());
    let removed = BTreeSet::new();
    let cancel = CancellationToken::new();
    let renamed = plan_rename(
        &source,
        &removed,
        RenameTarget::Entry(3),
        "todo.txt",
        &cancel,
    )
    .unwrap();
    let projected = project_names(&source, edits(&removed, &renamed), &cancel).unwrap();
    let moved = plan_move(
        &projected,
        edits(&removed, &renamed),
        &[RenameTarget::Entry(3)],
        "docs",
        &cancel,
    )
    .unwrap()
    .renamed;
    assert_eq!(moved.get(&3).map(|name| &**name), Some("docs/todo.txt"));
}

#[test]
fn moved_folders_never_merge_with_each_other_or_with_earlier_edits() {
    let fixture = zip_fixture(
        &[
            EntryFixture::stored(b"x/foo/a.txt", b"a"),
            EntryFixture::stored(b"x/bar/d.txt", b"d"),
            EntryFixture::stored(b"y/shared/b.txt", b"b"),
            EntryFixture::stored(b"z/Shared/c.txt", b"c"),
        ],
        b"",
    );
    let archive = TempArchive::new(&fixture.bytes);
    let source = Arc::new(archive.open());
    let removed = BTreeSet::new();
    let cancel = CancellationToken::new();
    // Two selected folders whose names match under portable case folding.
    assert!(matches!(
        plan(
            &source,
            &removed,
            &[
                RenameTarget::Folder("y/shared"),
                RenameTarget::Folder("z/Shared")
            ],
            ""
        ),
        Err(ArchiveError::PathCollision { .. })
    ));
    // A staged rename already made x/shared. Neither a moved folder nor a
    // renamed one may join it.
    let renamed = plan_rename(
        &source,
        &removed,
        RenameTarget::Folder("x/foo"),
        "shared",
        &cancel,
    )
    .unwrap();
    let projected = project_names(&source, edits(&removed, &renamed), &cancel).unwrap();
    assert!(matches!(
        plan_move(
            &projected,
            edits(&removed, &renamed),
            &[RenameTarget::Folder("y/shared")],
            "x",
            &cancel,
        ),
        Err(ArchiveError::PathCollision { .. })
    ));
    assert!(matches!(
        plan_rename_with_edits(
            &projected,
            edits(&removed, &renamed),
            RenameTarget::Folder("x/bar"),
            "shared",
            &cancel,
        ),
        Err(ArchiveError::PathCollision { .. })
    ));
    // Moving the renamed folder itself is fine.
    let moved = plan_move(
        &projected,
        edits(&removed, &renamed),
        &[RenameTarget::Folder("x/shared")],
        "",
        &cancel,
    )
    .unwrap()
    .renamed;
    assert_eq!(moved.get(&0).map(|name| &**name), Some("shared/a.txt"));
}

#[test]
fn a_large_selection_is_planned_in_one_pass() {
    const FOLDERS: usize = 20_000;
    let names = (0..FOLDERS)
        .map(|index| format!("src/f{index:05}/file.txt").into_bytes())
        .collect::<Vec<_>>();
    let mut entries = names
        .iter()
        .map(|name| EntryFixture::stored(name, b""))
        .collect::<Vec<_>>();
    entries.push(EntryFixture::stored(b"dest/", b""));
    let fixture = zip_fixture(&entries, b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let folders = (0..FOLDERS)
        .map(|index| format!("src/f{index:05}"))
        .collect::<Vec<_>>();
    let targets = folders
        .iter()
        .map(|folder| RenameTarget::Folder(folder))
        .collect::<Vec<_>>();
    let started = std::time::Instant::now();
    let renamed = plan(&source, &BTreeSet::new(), &targets, "dest").unwrap();
    // The quadratic planner took minutes for this selection in a debug build.
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(renamed.len(), FOLDERS);
    assert_eq!(
        renamed.get(&7).map(|name| &**name),
        Some("dest/f00007/file.txt")
    );
}
