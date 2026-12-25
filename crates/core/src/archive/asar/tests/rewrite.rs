//! Saves of edited archives, read back by the reader. What `@electron/asar`
//! and Electron make of them is checked outside the test run; `docs/asar.md`
//! records how.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::super::rewrite::{self, EDITING};
use super::{asar, fixture, integrity, message, open, target, top};
use crate::archive::members::test_support::{
    Change, Folder, changes_to, entry, names, opened, read, test,
};
use crate::archive::provider::{fail_next_replace, pause_after_next_publication_stamp};
use crate::archive::{
    ArchiveCapability, ArchiveError, ArchiveSnapshot, CancellationToken, FREE_SPACE_RESERVE,
    Publication, RenameTarget, SaveTarget, SavedArchive, StreamLimits, TestOutcome,
    WorkProgressSink, free_space, plan_move, plan_new_folder, plan_rename_with_edits,
    preview_archive_rewrite, save_archive_with_progress,
};

const BLOCK: usize = 4 * 1024 * 1024;

/// The list of an archive as it is stored, and the data after it.
fn stored(path: &Path) -> (String, Vec<u8>) {
    let bytes = fs::read(path).unwrap();
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    (
        String::from_utf8(bytes[16..16 + word(12)].to_vec()).unwrap(),
        bytes[8 + word(4)..].to_vec(),
    )
}

/// The contents of every file by its path.
fn files(snapshot: &ArchiveSnapshot) -> HashMap<String, Vec<u8>> {
    snapshot
        .entries
        .iter()
        .filter(|entry| entry.kind == crate::archive::EntryKind::File)
        .map(|entry| {
            (
                entry.name.display.clone(),
                read(snapshot, entry.id).unwrap(),
            )
        })
        .collect()
}

fn replace(change: &Change<'_>) -> Result<SavedArchive, ArchiveError> {
    change.save_with(SaveTarget::ReplaceSource, &CancellationToken::new())
}

/// The reason why a rename or a move of an entry is refused.
fn rename_refusal(snapshot: &ArchiveSnapshot, name: &str, basename: &str) -> String {
    let change = changes_to(snapshot);
    let id = entry(snapshot, name).id;
    message(
        &plan_rename_with_edits(
            snapshot,
            change.edits(),
            RenameTarget::Entry(id),
            basename,
            &CancellationToken::new(),
        )
        .unwrap_err(),
    )
}

/// A copy of the fixture with files beside it.
fn unpacked(folder: &Folder) -> PathBuf {
    let path = folder.write("app.asar", &fs::read(fixture("unpacked.asar")).unwrap());
    let native = path.with_file_name("app.asar.unpacked").join("native");
    fs::create_dir_all(&native).unwrap();
    for name in ["addon.node", "data.bin"] {
        fs::copy(
            fixture("unpacked.asar.unpacked/native").join(name),
            native.join(name),
        )
        .unwrap();
    }
    path
}

/// The list keeps its order and the fields that ArcForge does not know, and
/// only the places of the files change.
#[test]
fn a_save_changes_only_what_the_edits_say() {
    let folder = Folder::new();
    let path = folder.write(
        "app.asar",
        &asar(
            &format!(
                r#"{{ "made by":"a test", "files":{{"b.txt":{{"note":[1, 2.50, "\u0041}}"],"size":3,"offset":"0","integrity":{}}},"gone.txt":{{"size":4,"offset":"3"}},"dir":{{"color":"red","files":{{"in.txt":{{"offset":"7","size":2,"executable":true}},"old.txt":{{"size":2,"offset":"9","x":null}}}}}},"to.txt":{{"link":"dir/in.txt","y":1e400}}}}}}"#,
                integrity(b"bbb", BLOCK)
            ),
            b"bbbgoneinol",
        ),
    );
    let new = folder.write("new.txt", b"new!");
    let old = folder.write("old.txt", b"older");
    let snapshot = open(&path);
    let saved = replace(
        &changes_to(&snapshot)
            .remove("gone.txt")
            .rename("b.txt", "dir/c.txt")
            .folder("empty/")
            .add(&[new], "deep/er")
            .add(&[old], "dir"),
    )
    .unwrap();
    let (list, data) = stored(&path);
    assert_eq!(
        list,
        format!(
            r#"{{"made by":"a test","files":{{"dir":{{"color":"red","files":{{"in.txt":{{"offset":"3","size":2,"executable":true}},"old.txt":{{"size":5,"offset":"5","x":null,"integrity":{}}},"c.txt":{{"note":[1, 2.50, "\u0041}}"],"size":3,"offset":"0","integrity":{}}}}}}},"to.txt":{{"link":"dir/in.txt","y":1e400}},"deep":{{"files":{{"er":{{"files":{{"new.txt":{{"size":4,"offset":"10","integrity":{}}}}}}}}}}},"empty":{{"files":{{}}}}}}}}"#,
            integrity(b"older", BLOCK),
            integrity(b"bbb", BLOCK),
            integrity(b"new!", BLOCK),
        )
    );
    assert_eq!(data, b"bbbinoldernew!");
    let report = &saved.report;
    assert_eq!(report.entries_removed, 1);
    assert_eq!(report.entries_renamed, 1);
    assert_eq!(report.files_added, 1);
    assert_eq!(report.files_replaced, 1);
    // “deep”, “deep/er” and “empty”.
    assert_eq!(report.folders_created, 3);
    assert_eq!(report.bytes_written, fs::metadata(&path).unwrap().len());
    // One kept file has no SHA-256.
    assert_eq!(report.retained_unverified, 1);
    assert_eq!(report.post_commit_warnings, Vec::<String>::new());
    // The document that the save returns, and the file opened anew.
    for snapshot in [&saved.snapshot, &open(&path)] {
        assert_eq!(
            files(snapshot),
            HashMap::from([
                ("dir/in.txt".into(), b"in".to_vec()),
                ("dir/old.txt".into(), b"older".to_vec()),
                ("dir/c.txt".into(), b"bbb".to_vec()),
                ("deep/er/new.txt".into(), b"new!".to_vec()),
            ])
        );
        assert_eq!(target(snapshot, "to.txt"), "dir/in.txt");
        assert_eq!(entry(snapshot, "dir/in.txt").unix_mode, Some(0o100_755));
    }
    // It can be edited again.
    let again = replace(&changes_to(&saved.snapshot).remove("dir/")).unwrap();
    assert_eq!(
        names(&again.snapshot),
        ["to.txt", "deep/", "deep/er/", "deep/er/new.txt", "empty/"]
    );
    assert_eq!(stored(&path).1, b"new!");
}

/// The archives of three versions of the asar program keep every other file.
#[test]
fn edits_of_real_archives_keep_the_other_files() {
    for name in ["app.asar", "v3.2.asar", "v3.0.asar"] {
        let folder = Folder::new();
        let path = folder.write("app.asar", &fs::read(fixture(name)).unwrap());
        let snapshot = open(&path);
        let mut wanted = files(&snapshot);
        let first = snapshot
            .entries
            .iter()
            .find(|entry| wanted.contains_key(&entry.name.display) && entry.size > 0)
            .unwrap()
            .name
            .display
            .clone();
        let added = folder.write("Привет.txt", "Привет".as_bytes());
        let saved = replace(&changes_to(&snapshot).remove(&first).add(&[added], "")).unwrap();
        let data = "Привет".as_bytes().to_vec();
        wanted.remove(&first);
        wanted.insert("Привет.txt".into(), data.clone());
        assert_eq!(files(&saved.snapshot), wanted, "{name}");
        // JSON has to escape this name. No file on Windows can have such a
        // name, and a rename to it is refused there.
        let escaped = if cfg!(windows) {
            "Привет 1.txt"
        } else {
            "Привет \"1\".txt"
        };
        let saved = replace(&changes_to(&saved.snapshot).rename("Привет.txt", escaped)).unwrap();
        wanted.remove("Привет.txt");
        wanted.insert(escaped.into(), data);
        assert_eq!(files(&saved.snapshot), wanted, "{name}");
        assert_eq!(files(&open(&path)), wanted, "{name}");
        let links = |snapshot: &ArchiveSnapshot| -> Vec<_> {
            snapshot
                .entries
                .iter()
                .filter_map(|entry| Some((entry.name.display.clone(), entry.link.clone()?)))
                .collect()
        };
        assert_eq!(links(&saved.snapshot), links(&snapshot), "{name}");
        assert!(!links(&snapshot).is_empty());
    }
}

/// The asar program stores the data of equal files once.
#[test]
fn files_that_share_data_keep_theirs_when_one_changes() {
    let folder = Folder::new();
    let list = format!(
        r#""a.txt":{{"size":4,"offset":"0","integrity":{0}}},"b.txt":{{"size":4,"offset":"0","integrity":{0}}},"part.txt":{{"size":2,"offset":"1","integrity":{1}}},"c.txt":{{"size":2,"offset":"4"}},"empty":{{"size":0,"offset":"2"}}"#,
        integrity(b"same", BLOCK),
        integrity(b"am", BLOCK)
    );
    let path = folder.write("app.asar", &top(&list, b"samecc"));
    let new = folder.write("a.txt", b"other");
    let snapshot = open(&path);
    let saved = replace(&changes_to(&snapshot).add(&[new], "")).unwrap();
    let mut wanted = HashMap::from([
        ("a.txt".to_owned(), b"other".to_vec()),
        ("b.txt".to_owned(), b"same".to_vec()),
        ("part.txt".to_owned(), b"am".to_vec()),
        ("c.txt".to_owned(), b"cc".to_vec()),
        ("empty".to_owned(), Vec::new()),
    ]);
    assert_eq!(files(&saved.snapshot), wanted);
    assert_eq!(stored(&path).1, b"sameccother");
    // The part that the last file needs stays.
    let saved = replace(&changes_to(&saved.snapshot).remove("b.txt")).unwrap();
    wanted.remove("b.txt");
    assert_eq!(files(&saved.snapshot), wanted);
    assert_eq!(stored(&path).1, b"amccother");
    let saved = replace(
        &changes_to(&saved.snapshot)
            .remove("part.txt")
            .remove("c.txt")
            .remove("a.txt"),
    )
    .unwrap();
    assert_eq!(names(&saved.snapshot), ["empty"]);
    assert_eq!(stored(&path).1, b"");
}

/// Nothing says what bytes are for that no file has, so a save keeps them.
#[test]
fn data_that_no_file_has_stays() {
    let folder = Folder::new();
    let path = folder.write(
        "app.asar",
        &top(
            r#""a":{"size":2,"offset":"3"},"b":{"size":2,"offset":"5"}"#,
            b"???aabb!",
        ),
    );
    let snapshot = open(&path);
    assert_eq!(snapshot.warnings.len(), 1, "{:?}", snapshot.warnings);
    let saved = replace(&changes_to(&snapshot).remove("a")).unwrap();
    assert_eq!(stored(&path).1, b"???bb!");
    assert_eq!(files(&saved.snapshot)["b"], b"bb");
}

/// A file gets the SHA-256 of each of its blocks, as the asar program
/// writes them.
#[test]
fn a_new_file_gets_the_checksums_of_its_blocks() {
    let folder = Folder::new();
    let path = folder.write("app.asar", &top("", b""));
    let snapshot = open(&path);
    let sizes = [0, 1, BLOCK - 1, BLOCK, BLOCK + 1, 2 * BLOCK];
    let mut inputs = Vec::new();
    for size in sizes {
        let data: Vec<u8> = (0..size).map(|at| (at / 7) as u8).collect();
        inputs.push(folder.write(&format!("{size}.bin"), &data));
    }
    let saved = replace(&changes_to(&snapshot).add(&inputs, "")).unwrap();
    let list: serde_json::Value = serde_json::from_str(&stored(&path).0).unwrap();
    for (size, input) in sizes.into_iter().zip(&inputs) {
        let data = fs::read(input).unwrap();
        let wanted: serde_json::Value = serde_json::from_str(&integrity(&data, BLOCK)).unwrap();
        assert_eq!(list["files"][format!("{size}.bin")]["integrity"], wanted);
    }
    assert_eq!(test(&saved.snapshot).outcome, TestOutcome::Verified);
    assert!(saved.report.retained_crc32_verified);
}

#[cfg(unix)]
#[test]
fn a_new_program_is_marked_and_a_replaced_one_keeps_its_mark() {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = Folder::new();
    let path = folder.write(
        "app.asar",
        &top(
            r#""old":{"size":1,"offset":"0","executable":true},"text":{"size":1,"offset":"1"}"#,
            b"ot",
        ),
    );
    let snapshot = open(&path);
    let inputs: Vec<PathBuf> = [
        ("old", 0o644),
        ("text", 0o755),
        ("new", 0o755),
        ("plain", 0o644),
    ]
    .into_iter()
    .map(|(name, mode)| {
        let input = folder.write(name, name.as_bytes());
        fs::set_permissions(&input, fs::Permissions::from_mode(mode)).unwrap();
        input
    })
    .collect();
    let saved = replace(&changes_to(&snapshot).add(&inputs, "")).unwrap();
    for (name, program) in [
        ("old", true),
        ("text", false),
        ("new", true),
        ("plain", false),
    ] {
        let mode = entry(&saved.snapshot, name).unix_mode;
        assert_eq!(mode.is_some(), program, "{name}: {mode:?}");
    }
}

/// A link stays as it is when what it leads to is gone, and a link that is
/// moved still leads to the same place.
#[test]
fn a_link_keeps_its_target() {
    let folder = Folder::new();
    let path = folder.write(
        "app.asar",
        &top(
            r#""lib":{"files":{"a.js":{"size":1,"offset":"0"}}},"a":{"link":"lib/a.js"},"old":{"link":"lib","files":{"a.js":{"size":1,"offset":"0"}}}"#,
            b"a",
        ),
    );
    let snapshot = open(&path);
    let change = changes_to(&snapshot).rename("a", "bin/a");
    // What the window shows before the save is what the save makes of it.
    let shown = crate::archive::project_names(
        &Arc::new(snapshot.clone()),
        change.edits(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(target(&shown, "bin/a"), "../lib/a.js");
    let saved = replace(&change).unwrap();
    assert_eq!(target(&saved.snapshot, "bin/a"), "../lib/a.js");
    let saved = replace(&changes_to(&saved.snapshot).remove("lib/")).unwrap();
    assert_eq!(target(&saved.snapshot, "bin/a"), "../lib/a.js");
    assert_eq!(target(&saved.snapshot, "old"), "lib");
    assert_eq!(saved.snapshot.warnings, Vec::<String>::new());
    assert_eq!(saved.snapshot.session.damage(), None);
    // What the list has below a link stays with it.
    assert!(
        stored(&path)
            .0
            .contains(r#""old":{"link":"lib","files":{"a.js":{"size":1,"offset":"0"}}}"#)
    );
}

/// The files beside the archive stay, and what would need a change there is
/// refused with the reason.
#[test]
fn what_is_beside_the_archive_is_not_changed() {
    let folder = Folder::new();
    let path = unpacked(&folder);
    let snapshot = open(&path);
    assert!(
        snapshot.direct_mode().available,
        "{:?}",
        snapshot.direct_mode()
    );
    let native = path.with_file_name("app.asar.unpacked").join("native");
    let beside = |name: &str| fs::read(native.join(name)).unwrap();
    let before = (beside("addon.node"), beside("data.bin"));

    for (name, new) in [("native/addon.node", "other.node"), ("native/", "other")] {
        let reason = rename_refusal(&snapshot, name, new);
        assert!(
            reason.contains("in the folder “app.asar.unpacked” beside it"),
            "{reason}"
        );
        let id = entry(&snapshot, name).id;
        let reason = message(&snapshot.check_deletion([&id]).unwrap_err());
        assert!(
            reason.contains("ArcForge changes only the archive"),
            "{reason}"
        );
        let change = changes_to(&snapshot);
        plan_move(
            &snapshot,
            change.edits(),
            &[RenameTarget::Entry(id)],
            "",
            &CancellationToken::new(),
        )
        .map_or_else(
            |error| Some(message(&error)),
            |plan| {
                // The folder is at the top already.
                assert!(plan.renamed.is_empty());
                None
            },
        );
        // The save checks it again.
        let error = replace(&changes_to(&snapshot).remove(name)).unwrap_err();
        assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
    }
    let input = folder.write("addon.node", b"new");
    let change = changes_to(&snapshot);
    for destination in ["native", "native/deeper"] {
        let error = crate::archive::plan_inputs(
            &snapshot,
            change.edits(),
            &crate::archive::InputRequest {
                sources: std::slice::from_ref(&input),
                destination,
                mode: crate::archive::UpdateMode::AddReplace,
                filter: None,
            },
            &crate::archive::InputLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap_err();
        assert!(
            message(&error).contains("nothing can be added there"),
            "{error}"
        );
    }
    let error = plan_new_folder(
        &snapshot,
        change.edits(),
        "native",
        "new",
        &CancellationToken::new(),
    )
    .unwrap_err();
    assert!(
        message(&error).contains("nothing can be added there"),
        "{error}"
    );
    let error = replace(&changes_to(&snapshot).folder("native/new/")).unwrap_err();
    assert!(
        message(&error).contains("nothing can be added there"),
        "{error}"
    );
    let other = names(&snapshot)
        .into_iter()
        .find(|name| !name.starts_with("native") && !name.ends_with('/'))
        .unwrap();
    let error = replace(&changes_to(&snapshot).rename(&other, "native/in.txt")).unwrap_err();
    assert!(
        message(&error).contains("nothing can be added there"),
        "{error}"
    );

    // The rest of the archive can change.
    let mut wanted = files(&snapshot);
    let saved = replace(&changes_to(&snapshot).rename(&other, "renamed.txt")).unwrap();
    let data = wanted.remove(&other).unwrap();
    wanted.insert("renamed.txt".into(), data);
    assert_eq!(saved.report.post_commit_warnings, Vec::<String>::new());
    for snapshot in [&saved.snapshot, &open(&path)] {
        assert_eq!(files(snapshot), wanted);
        assert_eq!(snapshot.warnings, Vec::<String>::new());
    }
    assert_eq!(before, (beside("addon.node"), beside("data.bin")));

    // A copy elsewhere does not have them, and the report says so.
    let copy = folder.write("elsewhere", b"");
    fs::remove_file(&copy).unwrap();
    fs::create_dir(&copy).unwrap();
    let copy = copy.join("new.asar");
    let saved = changes_to(&saved.snapshot)
        .rename("renamed.txt", "again.txt")
        .save(&copy);
    assert_eq!(
        saved.report.post_commit_warnings,
        [
            "2 files of the archive are in the folder “app.asar.unpacked” beside the original, which a save does not copy. Put a copy of that folder beside the new archive with the name “new.asar.unpacked”."
        ]
    );
}

#[test]
fn names_that_a_list_cannot_hold_are_refused() {
    let (_folder, snapshot) = opened(&top(r#""a":{"size":0,"offset":"0"},"d":{"files":{}}"#, b""));
    let change = changes_to(&snapshot);
    let cancel = CancellationToken::new();
    for name in ["__proto__", "", ".", "..", "a/b", "a\\b"] {
        rename_refusal(&snapshot, "a", name);
        plan_new_folder(&snapshot, change.edits(), "d", name, &cancel).unwrap_err();
    }
    assert!(rename_refusal(&snapshot, "a", "__proto__").contains("JavaScript"));
    // A folder on the way counts as well, and the save checks the names again.
    let folder = Folder::new();
    let input = folder.write("__proto__", b"x");
    for change in [
        changes_to(&snapshot).rename("a", "d/__proto__"),
        changes_to(&snapshot).rename("a", "__proto__/a"),
        changes_to(&snapshot).folder("d/__proto__/"),
    ] {
        let error = replace(&change).unwrap_err();
        assert!(message(&error).contains("__proto__"), "{error}");
    }
    // The plan of an addition leaves the file out and says why.
    let change = changes_to(&snapshot).add(&[input], "");
    assert!(change.files.is_empty());
}

#[test]
fn folders_too_deep_for_the_list_are_refused_before_anything_is_written() {
    let (folder, snapshot) = opened(&top(r#""a":{"size":0,"offset":"0"}"#, b""));
    let deep = "d/".repeat(63);
    let error = replace(&changes_to(&snapshot).folder(&deep)).unwrap_err();
    assert!(
        message(&error).contains("ArcForge could not read the archive after this change"),
        "{error}"
    );
    drop(folder);
}

fn listed(folder: &Path) -> Vec<String> {
    let mut found: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .collect();
    found.sort();
    found
}

#[test]
fn a_stopped_or_failed_save_leaves_the_source_and_no_stage() {
    let folder = Folder::new();
    let source = folder.write("app.asar", &fs::read(fixture("app.asar")).unwrap());
    let place = source.parent().unwrap().to_owned();
    let before = fs::read(&source).unwrap();
    let snapshot = open(&source);
    let change = changes_to(&snapshot).remove("lib/");
    let destination = place.join("edited.asar");
    for replace in [false, true] {
        let target = || {
            if replace {
                SaveTarget::ReplaceSource
            } else {
                SaveTarget::NewFile(&destination)
            }
        };
        let check = |what: &str| {
            assert_eq!(listed(&place), ["app.asar"], "{what}, {replace}");
            assert_eq!(fs::read(&source).unwrap(), before, "{what}, {replace}");
        };
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert_eq!(
            change.save_with(target(), &cancel).unwrap_err(),
            ArchiveError::Cancelled
        );
        check("canceled before");

        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        rewrite::before_next_publish(move || stop.cancel());
        assert_eq!(
            change.save_with(target(), &cancel).unwrap_err(),
            ArchiveError::Cancelled
        );
        check("canceled before publication");

        let space = free_space::test_space::set(FREE_SPACE_RESERVE);
        let error = change
            .save_with(target(), &CancellationToken::new())
            .unwrap_err();
        drop(space);
        assert!(
            matches!(error, ArchiveError::InsufficientSpace { .. }),
            "{error:?}"
        );
        check("a full volume");
    }

    // Canceled while the data is copied and while it is read back.
    for phase in ["Writing", "Checking"] {
        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        let progress = WorkProgressSink::new(move |progress| {
            if format!("{:?}", progress.phase) == phase {
                stop.cancel();
            }
        });
        let error = save_archive_with_progress(
            &snapshot,
            change.edits(),
            SaveTarget::ReplaceSource,
            &StreamLimits::user_started(),
            &cancel,
            &progress,
        )
        .unwrap_err();
        assert_eq!(error, ArchiveError::Cancelled, "{phase}");
        assert_eq!(listed(&place), ["app.asar"]);
        assert_eq!(fs::read(&source).unwrap(), before);
    }

    // The source changes after the stage was checked: it keeps the change.
    let changed = source.clone();
    rewrite::before_next_publish(move || {
        let mut bytes = fs::read(&changed).unwrap();
        bytes.push(0);
        fs::write(&changed, bytes).unwrap();
    });
    let error = replace(&change).unwrap_err();
    assert!(
        matches!(
            error,
            ArchiveError::SourceChanged | ArchiveError::DestinationChanged
        ),
        "{error:?}"
    );
    assert_eq!(fs::read(&source).unwrap().len(), before.len() + 1);
    assert_eq!(listed(&place), ["app.asar"]);
}

#[test]
fn a_save_that_cannot_replace_the_source_reports_its_verified_copy() {
    let folder = Folder::new();
    let source = folder.write("app.asar", &fs::read(fixture("app.asar")).unwrap());
    let before = fs::read(&source).unwrap();
    let snapshot = open(&source);
    let change = changes_to(&snapshot).remove("lib/");
    fail_next_replace(std::io::ErrorKind::PermissionDenied);
    let error = replace(&change).unwrap_err();
    let ArchiveError::SaveNotPublished { recovery_path, .. } = error else {
        panic!("expected the path of the copy, got {error:?}");
    };
    assert_eq!(fs::read(&source).unwrap(), before);
    let recovered = open(Path::new(&recovery_path));
    assert!(
        !names(&recovered)
            .iter()
            .any(|name| name.starts_with("lib/"))
    );
}

#[test]
fn a_published_archive_is_stamped_after_the_stage_name_is_gone() {
    let folder = Folder::new();
    let source = folder.write("app.asar", &fs::read(fixture("app.asar")).unwrap());
    let snapshot = open(&source);
    let mut wanted = files(&snapshot);
    pause_after_next_publication_stamp(Duration::from_millis(50));
    let saved = replace(&changes_to(&snapshot).remove("lib/")).unwrap();
    wanted.retain(|name, _| !name.starts_with("lib/"));
    assert_eq!(files(&saved.snapshot), wanted);
}

/// Data that does not match its SHA-256 before the save is copied as it is,
/// and the report says that it was not checked.
#[test]
fn a_kept_file_that_was_damaged_before_is_copied_as_it_is() {
    let folder = Folder::new();
    let list = format!(
        r#""bad":{{"size":3,"offset":"0","integrity":{}}},"good":{{"size":4,"offset":"3","integrity":{}}},"x":{{"size":1,"offset":"7"}}"#,
        integrity(b"bbb", BLOCK),
        integrity(b"good", BLOCK)
    );
    let path = folder.write("app.asar", &top(&list, b"badgoodx"));
    let snapshot = open(&path);
    let saved = replace(&changes_to(&snapshot).remove("x")).unwrap();
    assert_eq!(stored(&path).1, b"badgood");
    assert_eq!(saved.report.retained_unverified, 0);
    assert!(!saved.report.retained_crc32_verified);
    assert_eq!(
        saved.report.post_commit_warnings,
        ["“bad” did not match its SHA-256 before the change. It was copied as it is."]
    );
    assert_eq!(test(&saved.snapshot).outcome, TestOutcome::Damaged);
}

#[test]
fn archives_that_a_save_could_not_keep_say_why_they_are_not_edited() {
    for (bytes, reason) in [
        (
            top(r#""a":{"size":9,"offset":"0"}"#, b"a"),
            "part of its data is missing",
        ),
        (
            top(r#""a/b":{"size":1,"offset":"0"}"#, b"a"),
            "a folder separator",
        ),
        (top(r#""":{"size":1,"offset":"0"}"#, b"a"), "is empty"),
        (top(r#""a":{}"#, b""), "an entry of its list is damaged"),
        (
            top(r#""a":{"files":{}},"a":{"files":{}}"#, b""),
            "a name more than once in the same folder",
        ),
        (
            top(r#""\ud800":{"files":{}}"#, b""),
            "text that is not Unicode",
        ),
    ] {
        let (_folder, snapshot) = opened(&bytes);
        for capability in EDITING {
            assert!(!snapshot.capabilities().supports(capability));
            let told = snapshot.session.disabled_reason(capability).unwrap();
            assert!(told.contains(reason), "{told}");
        }
        assert!(snapshot.capabilities().supports(ArchiveCapability::Extract));
        assert!(!snapshot.direct_mode().available);
    }
}

#[test]
fn limits_that_a_script_sets_stop_a_save() {
    let folder = Folder::new();
    let source = folder.write("app.asar", &fs::read(fixture("app.asar")).unwrap());
    let before = fs::read(&source).unwrap();
    let snapshot = open(&source);
    let change = changes_to(&snapshot).remove("lib/");
    for limits in [
        StreamLimits {
            max_entries: 1,
            ..StreamLimits::user_started()
        },
        StreamLimits {
            max_read_bytes: 100,
            ..StreamLimits::user_started()
        },
        StreamLimits {
            operation_timeout: Duration::ZERO,
            ..StreamLimits::user_started()
        },
    ] {
        let error = save_archive_with_progress(
            &snapshot,
            change.edits(),
            SaveTarget::ReplaceSource,
            &limits,
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        )
        .unwrap_err();
        assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
        assert_eq!(fs::read(&source).unwrap(), before);
    }
}

/// The words come from the issue, and the app and `afc` share them.
#[test]
fn the_warning_names_the_archive() {
    let folder = Folder::new();
    let path = folder.write("app.asar", &fs::read(fixture("app.asar")).unwrap());
    let warning = open(&path).change_warning().unwrap();
    assert_eq!(warning.question, "The app might not open after this change");
    assert_eq!(
        warning.detail,
        "“app.asar” belongs to an app. The app or the system can compare it with a stored checksum or signature, and ArcForge cannot update those. Keep a copy of the original file, so that you can put it back."
    );
    assert_eq!(
        warning.replaced,
        "“app.asar” belongs to an app. The app or the system can compare it with a stored checksum or signature, and ArcForge cannot update those. The app might not open after this change."
    );
    assert_eq!(
        warning.copied,
        "“app.asar” belongs to an app. The app or the system can compare it with a stored checksum or signature, so the changed copy may not work in place of the original."
    );
    for (publication, before, after) in [
        (Publication::NewFile, &warning.copied, &warning.copied),
        (
            Publication::ReplaceExisting,
            &warning.copied,
            &warning.copied,
        ),
        (
            Publication::ReplaceSource,
            &warning.detail,
            &warning.replaced,
        ),
    ] {
        assert_eq!(warning.before(publication), before);
        assert_eq!(warning.after(publication), after);
    }
}

/// An entry that got a new name and was deleted after that is only deleted.
#[test]
fn a_new_name_of_a_deleted_entry_does_not_count() {
    let (_folder, snapshot) = opened(&top(
        r#""a":{"size":1,"offset":"0"},"b":{"size":1,"offset":"1"}"#,
        b"ab",
    ));
    let change = changes_to(&snapshot).rename("a", "c").remove("a");
    let saved = replace(&change).unwrap();
    assert_eq!(names(&saved.snapshot), ["b"]);
    assert_eq!(saved.report.entries_removed, 1);
    assert_eq!(saved.report.entries_renamed, 0);
}

/// Electron reads the size as an `int`. Such a file is not refused, and the
/// review of the save says so before anything is written.
#[test]
fn a_file_that_electron_would_not_find_is_named_before_the_save() {
    let folder = Folder::new();
    let source = folder.write("app.asar", &fs::read(fixture("app.asar")).unwrap());
    let input = folder.write("main.js", b"");
    let resize = |size: u64| {
        let file = fs::File::options().write(true).open(&input).unwrap();
        file.set_len(size).unwrap();
    };
    let snapshot = open(&source);
    let told = |folders: &[&str]| {
        let mut change = changes_to(&snapshot);
        for folder in folders {
            change = change.add(std::slice::from_ref(&input), folder);
        }
        let preview = preview_archive_rewrite(
            &snapshot,
            change.edits(),
            SaveTarget::NewFile(&source.with_file_name("new.asar")),
            &StreamLimits::user_started(),
            &CancellationToken::new(),
        )
        .unwrap();
        let told = snapshot.input_warnings(change.edits());
        assert_eq!(preview.input_warnings, told);
        assert_eq!(preview.needs_confirmation(), !told.is_empty());
        told
    };
    resize((1 << 31) - 1);
    assert_eq!(told(&["lib/", ""]), Vec::<String>::new());
    resize(1 << 31);
    assert_eq!(
        told(&["lib/"]),
        [
            "“main.js” is 2 GiB or larger. An Electron app will probably not find a file of this size in an ASAR archive."
        ]
    );
    // One takes the place of a file, and two are new.
    assert_eq!(
        told(&["", "lib/", "bin/"]),
        [
            "“main.js” and 2 more files are 2 GiB or larger. An Electron app will probably not find files of this size in an ASAR archive."
        ]
    );
}
