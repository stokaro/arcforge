//! A file that ArcForge writes never takes the place of one that the archive
//! is read from (#1043).
use super::*;
use crate::archive::editing::{NO_NEW_FOLDERS, Renames};
use crate::archive::outlook::tests::fixture;
use crate::archive::{
    ArchiveEdits, ChosenFile, ConflictChoice, ExtractionLimits, ExtractionOptions,
    ExtractionSelection, NO_STAGED_FILES, Placement, SaveTarget, Utf8Conversions,
    extract_archive_with, message_files, save_archive, write_apple_double_value,
};

const STORE: &str = "export.pst";
const MESSAGE: &str = "Inbox/0001 Bcc";
const REFUSED: &str = "the archive is read from this file";

/// Export a message as the app does after its save panel gave `path`.
fn export(snapshot: &ArchiveSnapshot, path: &Path) -> Result<(), ArchiveError> {
    let go = CancellationToken::new();
    let message = ExtractionSelection::Entries(vec![entry(snapshot, MESSAGE)]);
    message_files(snapshot, &message, &go)?.write_one(
        ChosenFile::after_panel(path.to_owned())?,
        &StreamLimits::default(),
        &go,
        &mut |_| {},
    )?;
    Ok(())
}

fn refused(result: Result<(), ArchiveError>, name: &str) {
    match result {
        Err(ArchiveError::InvalidDestination(reason)) => {
            assert!(reason.contains(REFUSED), "{name}: {reason}");
        }
        other => panic!("{name}: {other:?}"),
    }
}

fn names(folder: &Folder) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(&folder.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn a_message_does_not_replace_the_store_it_is_from() {
    let store = fs::read(fixture(STORE)).unwrap();
    let folder = Folder::new();
    let path = folder.write(STORE, &store);
    let other = folder.write("other.eml", b"old");
    let twin = folder.0.join("twin.eml");
    fs::hard_link(&path, &twin).unwrap();
    let snapshot = open(&path, &budget(), None).unwrap();
    refused(export(&snapshot, &path), "the store");
    refused(export(&snapshot, &twin), "another name");
    refused(
        write_apple_double_value(&snapshot, &path, b"value"),
        "a value",
    );
    #[cfg(unix)]
    {
        let (link, plain) = (folder.0.join("link.eml"), folder.0.join("plain.eml"));
        std::os::unix::fs::symlink(&path, &link).unwrap();
        std::os::unix::fs::symlink(&other, &plain).unwrap();
        refused(export(&snapshot, &link), "a link");
        refused(
            write_apple_double_value(&snapshot, &link, b"value"),
            "a value",
        );
        // A link to something else is no file to replace either.
        let error = export(&snapshot, &plain).unwrap_err().to_string();
        assert!(error.contains("only a regular file"), "{error}");
        fs::remove_file(link).unwrap();
        fs::remove_file(plain).unwrap();
    }
    assert_eq!(fs::read(&path).unwrap(), store);
    assert_eq!(fs::read(&twin).unwrap(), store);
    // Nothing else in the folder is protected.
    export(&snapshot, &other).unwrap();
    assert!(fs::read(&other).unwrap().starts_with(b"Received: "));
    write_apple_double_value(&snapshot, &other, b"value").unwrap();
    assert_eq!(names(&folder), [STORE, "other.eml", "twin.eml"]);
}

/// The store is in a ZIP that is split into parts: each of them is needed.
#[test]
fn a_message_does_not_replace_a_part_of_the_archive_around_its_store() {
    let folder = Folder::new();
    let store = fs::read(fixture(STORE)).unwrap();
    let outer = zip(&[(STORE, &store), ("mail.zip.002", b"not the second part")]);
    let (one, two) = outer.split_at(outer.len().div_ceil(2));
    let first = folder.write("mail.zip.001", one);
    let second = folder.write("mail.zip.002", two);
    let other = folder.write("other.eml", b"old");
    let traversal = budget();
    let parent = open(&first, &traversal, None).unwrap();
    let doc = nested(&parent, entry(&parent, STORE), &traversal, None).unwrap();
    for part in [&first, &second] {
        let name = part.display().to_string();
        refused(export(&doc, part), &name);
        refused(write_apple_double_value(&doc, part, b"value"), &name);
        refused(write_apple_double_value(&parent, part, b"value"), &name);
    }
    export(&doc, &other).unwrap();

    // An extraction that may replace files does not take the part either.
    let result = extract_archive_with(
        &parent,
        &ExtractionSelection::Entries(vec![entry(&parent, "mail.zip.002")]),
        &folder.0,
        &ExtractionOptions {
            placement: Placement::ExistingDirectory,
            files: ConflictChoice::Replace,
            ..ExtractionOptions::default()
        },
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    );
    assert!(
        matches!(&result, Err(ArchiveError::OutputConflicts { .. })),
        "{result:?}"
    );
    assert_eq!(fs::read(&first).unwrap(), one);
    assert_eq!(fs::read(&second).unwrap(), two);
}

/// Save As can replace the archive, but not a file beside it that the archive
/// needs.
#[test]
fn a_save_does_not_replace_a_file_beside_the_archive() {
    let folder = Folder::new();
    let from = fixture("../asar");
    let addon = fs::read(from.join("unpacked.asar.unpacked/native/addon.node")).unwrap();
    let path = folder.write("app.asar", &fs::read(from.join("unpacked.asar")).unwrap());
    let native = folder.0.join("app.asar.unpacked/native");
    fs::create_dir_all(&native).unwrap();
    let beside = native.join("addon.node");
    fs::write(&beside, &addon).unwrap();
    let snapshot = open(&path, &budget(), None).unwrap();
    let error = save_archive(
        &snapshot,
        ArchiveEdits {
            removed: &std::collections::BTreeSet::from([entry(&snapshot, "main.js")]),
            renamed: &Renames::new(),
            utf8: &Utf8Conversions::new(),
            archive_comment: None,
            new_folders: &NO_NEW_FOLDERS,
            files: &NO_STAGED_FILES,
        },
        SaveTarget::ReplaceExisting(&beside),
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .map(|_| ())
    .unwrap_err();
    refused(Err(error), "addon.node");
    assert_eq!(fs::read(&beside).unwrap(), addon);
}
