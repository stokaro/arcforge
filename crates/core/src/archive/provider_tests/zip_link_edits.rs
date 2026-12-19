//! Saving a ZIP that holds symbolic links, as ArcForge creates one: a save
//! carries each link entry over as it is, renamed or not, and checks its
//! target when it reads the written archive back.

use std::os::unix::fs::symlink;

use super::add_files::{no_edits, write_file};
use super::created_links::{create, link_target, linked_tree, plan_of};
use super::methods::{data_range, id, open_with, password};
use super::*;

const LINKS: [(&str, &str); 3] = [
    ("root/links/file", "../data/file.txt"),
    ("root/links/folder", "../data/sub"),
    ("root/absolute", "/etc/hosts"),
];

/// A ZIP of the linked tree, with a link to an absolute path too, under
/// `secret` when given.
fn zip_with_links(archive: &TempArchive, secret: Option<&str>) -> PathBuf {
    let root = linked_tree(&archive.directory);
    symlink("/etc/hosts", root.join("absolute")).unwrap();
    let destination = archive.directory.join("links.zip");
    let plan = plan_of(&[root]);
    match secret {
        None => {
            create(&plan, &destination, &CreateOptions::default()).unwrap();
        }
        Some(secret) => {
            create_archive_encrypted(
                &plan,
                &destination,
                &CreateOptions::default(),
                Some(&NewArchiveEncryption {
                    password: password(secret),
                    encrypt_names: false,
                }),
                &StreamLimits::default(),
                &CancellationToken::new(),
                &mut |_| {},
            )
            .unwrap();
        }
    }
    destination
}

/// What a save must keep of the entry `name`: its record's fields and the
/// bytes of its data as the archive has them.
fn record(path: &Path, snapshot: &ArchiveSnapshot, name: &str) -> impl PartialEq + std::fmt::Debug {
    let bytes = fs::read(path).unwrap();
    let entry = &snapshot.entries[usize::try_from(id(snapshot, name)).unwrap()];
    (
        entry.kind,
        entry.unix_mode,
        entry.compression_method,
        entry.flags,
        entry.raw_extra_hex.clone(),
        entry.raw_local_extra_hex.clone(),
        entry.raw_comment_hex.clone(),
        entry.modified.clone(),
        bytes[data_range(&bytes, snapshot, entry.id)].to_vec(),
    )
}

fn save(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    destination: &Path,
) -> Result<SavedArchive, ArchiveError> {
    save_archive(
        snapshot,
        edits,
        SaveTarget::NewFile(destination),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
}

fn renamed(snapshot: &ArchiveSnapshot, name: &str, basename: &str) -> Renames {
    plan_rename(
        snapshot,
        &BTreeSet::new(),
        RenameTarget::Entry(id(snapshot, name)),
        basename,
        &CancellationToken::new(),
    )
    .unwrap()
}

fn open(path: &Path) -> ArchiveSnapshot {
    open_archive(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
}

/// Rename one file and delete another: each link entry is the same bytes
/// in the copy, and the source is untouched.
#[test]
fn renaming_and_deleting_other_entries_keeps_each_link_as_it_is() {
    let archive = TempArchive::new(&[]);
    let path = zip_with_links(&archive, None);
    let original = fs::read(&path).unwrap();
    let source = open(&path);
    // What the archive offers, a save has to do.
    for capability in [
        ArchiveCapability::Rename,
        ArchiveCapability::Delete,
        ArchiveCapability::AddFiles,
        ArchiveCapability::CopyEntries,
        ArchiveCapability::ChangePassword,
        ArchiveCapability::SaveCopy,
        ArchiveCapability::ReplaceArchive,
    ] {
        assert!(source.capabilities().supports(capability), "{capability:?}");
    }
    let renames = renamed(&source, "root/data/sub/inner.txt", "renamed.txt");
    let removed = BTreeSet::from([id(&source, "root/data/file.txt")]);
    let destination = archive.directory.join("saved.zip");
    save(
        &source,
        ArchiveEdits {
            renamed: &renames,
            ..no_edits(&removed, &NO_STAGED_FILES)
        },
        &destination,
    )
    .unwrap();
    assert_eq!(fs::read(&path).unwrap(), original);
    let saved = open(&destination);
    for (name, target) in LINKS {
        assert_eq!(link_target(&saved, name).as_deref(), Some(target), "{name}");
        assert_eq!(
            record(&destination, &saved, name),
            record(&path, &source, name),
            "{name}"
        );
    }
    assert!(
        saved
            .entries
            .iter()
            .any(|entry| entry.name.display == "root/data/sub/renamed.txt")
    );
    assert!(
        !saved
            .entries
            .iter()
            .any(|entry| entry.name.display == "root/data/file.txt")
    );
    assert!(test_archive_entries(&saved));
}

/// A renamed link keeps its target text as it is, even where that text
/// now leads elsewhere.
#[test]
fn a_renamed_link_keeps_its_target_text() {
    let archive = TempArchive::new(&[]);
    let path = zip_with_links(&archive, None);
    let source = open(&path);
    let renames = renamed(&source, "root/links/file", "latest");
    let destination = archive.directory.join("saved.zip");
    save(
        &source,
        ArchiveEdits {
            renamed: &renames,
            ..no_edits(&BTreeSet::new(), &NO_STAGED_FILES)
        },
        &destination,
    )
    .unwrap();
    let saved = open(&destination);
    assert_eq!(
        link_target(&saved, "root/links/latest").as_deref(),
        Some("../data/file.txt")
    );
    let entry = &saved.entries[usize::try_from(id(&saved, "root/links/latest")).unwrap()];
    assert_eq!(entry.kind, EntryKind::Symlink);
    let bytes = fs::read(&destination).unwrap();
    let before = fs::read(&path).unwrap();
    assert_eq!(
        bytes[data_range(&bytes, &saved, entry.id)],
        before[data_range(&before, &source, id(&source, "root/links/file"))]
    );
}

/// Adding a file beside the links, and a copy of a link, keep the links.
#[test]
fn adding_a_file_and_copying_a_link_keep_the_links() {
    let archive = TempArchive::new(&[]);
    let path = zip_with_links(&archive, None);
    let source = open(&path);
    let input = archive.directory.join("new.txt");
    write_file(&input, b"new file", Some(1_700_000_000));
    let mut files = StagedFiles::new();
    files.added.insert(
        "root/new.txt".into(),
        StagedInput::new_for_test(input.clone()),
    );
    files
        .copied
        .insert("root/links/copy".into(), id(&source, "root/links/file"));
    let destination = archive.directory.join("saved.zip");
    save(&source, no_edits(&BTreeSet::new(), &files), &destination).unwrap();
    let saved = open(&destination);
    for (name, target) in LINKS {
        assert_eq!(link_target(&saved, name).as_deref(), Some(target), "{name}");
    }
    assert_eq!(
        link_target(&saved, "root/links/copy").as_deref(),
        Some("../data/file.txt")
    );
    assert!(test_archive_entries(&saved));
}

/// A new password encrypts each link's target again; the targets and the
/// link type stay.
#[test]
fn a_new_password_keeps_the_links_of_an_encrypted_zip() {
    let archive = TempArchive::new(&[]);
    let path = zip_with_links(&archive, Some("first"));
    let source = open_with(&path, "first").unwrap();
    let files = StagedFiles {
        password: Some(PasswordChange::Set(password("second"))),
        ..StagedFiles::new()
    };
    let destination = archive.directory.join("saved.zip");
    save(&source, no_edits(&BTreeSet::new(), &files), &destination).unwrap();
    let saved = open_with(&destination, "second").unwrap();
    for (name, target) in LINKS {
        let entry = &saved.entries[usize::try_from(id(&saved, name)).unwrap()];
        assert_eq!(entry.kind, EntryKind::Symlink, "{name}");
        assert!(entry.encrypted, "{name}");
        assert_eq!(
            super::methods::read(&saved, entry.id).unwrap(),
            target.as_bytes(),
            "{name}"
        );
    }
    assert!(
        open_with(&destination, "first").is_err() || {
            let old = open_with(&destination, "first").unwrap();
            super::methods::read(&old, id(&old, "root/absolute")).is_err()
        }
    );
}

/// A save that fails leaves the source as it was and writes nothing.
#[test]
fn a_failed_save_of_a_zip_with_links_leaves_the_source() {
    let archive = TempArchive::new(&[]);
    let path = zip_with_links(&archive, None);
    let original = fs::read(&path).unwrap();
    let source = open(&path);
    let removed = BTreeSet::from([id(&source, "root/data/file.txt")]);
    let limits = StreamLimits {
        max_total_bytes: 4,
        ..StreamLimits::default()
    };
    let result = save_archive(
        &source,
        no_edits(&removed, &NO_STAGED_FILES),
        SaveTarget::ReplaceSource,
        &limits,
        &CancellationToken::new(),
    );
    assert!(
        matches!(result, Err(ArchiveError::LimitExceeded(_))),
        "{result:?}"
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    let names: Vec<_> = fs::read_dir(&archive.directory)
        .unwrap()
        .map(|item| item.unwrap().file_name().to_string_lossy().into_owned())
        // The fixture's own empty file stays beside it.
        .filter(|name| name != "fixture.zip" && (name.ends_with(".zip") || name.starts_with('.')))
        .collect();
    assert_eq!(names, ["links.zip"]);
}

/// Every entry of `snapshot` passes Test.
fn test_archive_entries(snapshot: &ArchiveSnapshot) -> bool {
    super::methods::test(snapshot)
        .iter()
        .all(|verdict| matches!(verdict, EntryVerdict::Verified { .. }))
}
