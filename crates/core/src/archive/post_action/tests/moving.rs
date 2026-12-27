//! Moving into a folder, on one volume and to another.

use super::super::exclusive::Refusal;
use super::super::files::{Kept, Source};
use super::super::relocate::{Folder as MoveFolder, finish_copy, move_by};
use super::super::work::Work;
use super::*;
use crate::archive::inputs::InputStamp;

#[test]
fn inputs_move_into_the_folder_and_replace_nothing() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let sources = folder.inputs();
    let before = census(&folder.at("in"));
    let done = folder.at("done");
    fs::create_dir(&done).unwrap();
    folder.write("done/letter.txt", b"another letter");
    let plan = move_plan(&done);
    let mut actions = create(&folder, &host, &plan, &sources);
    let report = run(&mut actions, &host);
    let (reason, detail) = kept(&report, &sources[1]);
    assert_eq!(reason, KeptReason::Refused);
    assert!(detail.contains("exists already"), "{detail}");
    assert_eq!(fs::read(&sources[1]).unwrap(), b"a letter");
    assert_eq!(
        fs::read(done.join("letter.txt")).unwrap(),
        b"another letter"
    );
    assert_eq!(
        report.steps[0].sources[0].outcome,
        SourceOutcome::Moved {
            destination: done.join("Project"),
            copied: false
        }
    );
    // The way is free now, and the first source is left alone.
    fs::remove_file(done.join("letter.txt")).unwrap();
    let report = retry(&mut actions, PostActionStep::Sources, &host);
    assert!(report.succeeded(), "{report:?}");
    assert_eq!(census(&done), before);
    assert_eq!(host.trashed.get(), 0);
}

#[test]
fn another_folder_at_the_path_takes_nothing() {
    for what in ["replaced", "gone", "a file"] {
        let folder = Folder::new();
        let host = FakeHost::new(&folder);
        let sources = folder.inputs();
        let before = census(&folder.at("in"));
        let done = folder.at("done");
        fs::create_dir(&done).unwrap();
        let mut actions = create(&folder, &host, &move_plan(&done), &sources);
        // As when the volume that was mounted there is disconnected.
        fs::rename(&done, folder.at("elsewhere")).unwrap();
        match what {
            "replaced" => fs::create_dir(&done).unwrap(),
            "a file" => fs::write(&done, b"").unwrap(),
            _ => {}
        }
        let report = run(&mut actions, &host);
        for source in &sources {
            assert_eq!(kept(&report, source).0, KeptReason::Refused, "{what}");
        }
        assert_eq!(census(&folder.at("in")), before, "{what}");
        assert!(census(&folder.at("elsewhere")).is_empty());
    }
}

/// A rename between volumes, as the system refuses it.
fn other_volume(_: &Path, _: &Path, _: InputStamp) -> Result<(), Refusal> {
    Err(Refusal::OtherVolume)
}

/// The sources as the comparison with an archive leaves them.
fn compared(folder: &Folder, sources: &[PathBuf]) -> Vec<Source> {
    let inputs = plan_inputs(sources);
    let created = write_archive(
        &inputs,
        &folder.at("out/new.zip"),
        &CreateOptions::default(),
        None,
    );
    let mut archive = WrittenArchive::new(
        created.snapshot,
        ArchivedInputs::new(inputs.preview()).unwrap(),
    );
    let cancel = CancellationToken::new();
    sources
        .iter()
        .map(|source| {
            archive
                .compare(source, &mut Work::new(&cancel, &mut |_| {}))
                .unwrap()
        })
        .collect()
}

#[test]
fn to_another_volume_the_source_goes_after_its_copy_was_compared() {
    let folder = Folder::new();
    let paths = folder.inputs();
    let notes = folder.at("in/Project/notes.txt");
    let modified = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
    fs::File::options()
        .write(true)
        .open(&notes)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&notes, fs::Permissions::from_mode(0o640)).unwrap();
        fs::set_permissions(
            folder.at("in/Project/Sources"),
            fs::Permissions::from_mode(0o750),
        )
        .unwrap();
    }
    let sources = compared(&folder, &paths);
    let before = census(&folder.at("in"));
    let done = folder.at("done");
    fs::create_dir(&done).unwrap();
    let target = MoveFolder::open(&done).unwrap();
    let cancel = CancellationToken::new();
    for source in sources {
        let destination = done.join(source.path.file_name().unwrap());
        let outcome = move_by(
            &[source],
            &target,
            &mut Work::new(&cancel, &mut |_| {}),
            other_volume,
        );
        assert_eq!(
            outcome,
            [SourceOutcome::Moved {
                destination,
                copied: true
            }]
        );
    }
    assert!(census(&folder.at("in")).is_empty());
    assert_eq!(census(&done), before);
    let copy = fs::metadata(done.join("Project/notes.txt")).unwrap();
    assert_eq!(copy.modified().unwrap(), modified);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(copy.permissions().mode() & 0o777, 0o640);
        let sources = fs::metadata(done.join("Project/Sources")).unwrap();
        assert_eq!(sources.permissions().mode() & 0o777, 0o750);
    }
}

/// Cancel, or change a source, at each event of a copy in turn. The sources
/// stay or the compared copy is complete, and no unfinished copy is left.
#[test]
fn a_copy_that_does_not_finish_leaves_every_source() {
    for how in ["cancel", "change"] {
        let mut stage = 1;
        loop {
            let folder = Folder::new();
            let paths = folder.inputs();
            let sources = compared(&folder, &paths);
            let before = census(&folder.at("in"));
            let done = folder.at("done");
            fs::create_dir(&done).unwrap();
            let target = MoveFolder::open(&done).unwrap();
            let cancel = CancellationToken::new();
            let mut seen = 0;
            let notes = folder.at("in/Project/notes.txt");
            let outcome = move_by(
                // Both together, as the volumes of a set are.
                &sources,
                &target,
                &mut Work::new(&cancel, &mut |_| {
                    seen += 1;
                    if seen == stage {
                        match how {
                            "cancel" => cancel.cancel(),
                            _ if notes.exists() => fs::write(&notes, b"new notes").unwrap(),
                            _ => {}
                        }
                    }
                }),
                other_volume,
            );
            if seen < stage {
                assert!(outcome.iter().all(|outcome| !outcome.kept()));
                assert_eq!(census(&done), before);
                break;
            }
            let mut expected = before.clone();
            if how == "change" && fs::read(&notes).is_ok_and(|text| text == b"new notes") {
                let project = folder.at("in/Project");
                expected.insert(
                    PathBuf::from("Project/notes.txt"),
                    census(&project)[Path::new("notes.txt")].clone(),
                );
            }
            for (path, outcome) in paths.iter().zip(&outcome) {
                let name = path.file_name().unwrap();
                let part = |all: &BTreeMap<PathBuf, String>| {
                    let mut all = all.clone();
                    all.retain(|path, _| path.starts_with(name));
                    all
                };
                let (at_source, at_copy) = (part(&census(&folder.at("in"))), part(&census(&done)));
                match outcome {
                    SourceOutcome::Moved { .. } => {
                        assert!(at_source.is_empty());
                        assert_eq!(at_copy, part(&before), "{how} {stage}");
                    }
                    SourceOutcome::Kept { copy, .. } => {
                        assert_eq!(at_source, part(&expected), "{how} {stage}");
                        if copy.is_some() {
                            assert_eq!(at_copy, part(&before), "{how} {stage}");
                        } else {
                            assert!(at_copy.is_empty(), "{how} {stage}: {at_copy:?}");
                        }
                    }
                    SourceOutcome::Trashed { .. } => unreachable!(),
                }
            }
            let hidden = |names: BTreeMap<PathBuf, String>| {
                names
                    .keys()
                    .filter(|path| path.to_string_lossy().contains(".arcforge-"))
                    .count()
            };
            assert_eq!(hidden(census(&done)) + hidden(census(&folder.at("in"))), 0);
            stage += 1;
        }
        assert!(stage > 10, "{how} {stage}");
    }
}

#[test]
fn a_source_replaced_after_its_copy_is_not_removed() {
    let folder = Folder::new();
    let letter = folder.write("in/letter.txt", b"a letter");
    let source = compared(&folder, std::slice::from_ref(&letter)).remove(0);
    let copy = folder.write("done/letter.txt", b"a letter");
    let cancel = CancellationToken::new();
    let at = letter.clone();
    let mut replaced = false;
    let outcome = finish_copy(
        &source,
        copy.clone(),
        &mut Work::new(&cancel, &mut |_| {
            if !replaced {
                replaced = true;
                replace(&at);
            }
        }),
    );
    let SourceOutcome::Kept {
        reason, copy: left, ..
    } = outcome
    else {
        panic!("{outcome:?}");
    };
    assert_eq!((reason, left), (KeptReason::Changed, Some(copy)));
    assert_eq!(fs::read(&letter).unwrap(), b"a letter");
}

#[test]
fn a_copy_that_changed_since_keeps_the_source() {
    let folder = Folder::new();
    let paths = folder.inputs();
    let sources = compared(&folder, &paths);
    let before = census(&folder.at("in"));
    let copy = folder.write("done/letter.txt", b"other bytes");
    let cancel = CancellationToken::new();
    let mut quiet = |_| {};
    let mut work = Work::new(&cancel, &mut quiet);
    let outcome = finish_copy(&sources[1], copy.clone(), &mut work);
    assert!(matches!(
        outcome,
        SourceOutcome::Kept {
            reason: KeptReason::Refused,
            ..
        }
    ));
    fs::write(&copy, b"a letter").unwrap();
    assert_eq!(census(&folder.at("in")), before);
    let outcome = finish_copy(&sources[1], copy.clone(), &mut work);
    assert_eq!(
        outcome,
        SourceOutcome::Moved {
            destination: copy,
            copied: true
        }
    );
    assert!(!paths[1].exists());
}

/// Take `sources` together the way between volumes, and call `at` for each
/// event.
fn copy_over(
    folder: &Folder,
    sources: &[Source],
    cancel: &CancellationToken,
    at: &mut dyn FnMut(PostActionWork),
) -> Vec<SourceOutcome> {
    let done = folder.at("done");
    if !done.exists() {
        fs::create_dir(&done).unwrap();
    }
    move_by(
        sources,
        &MoveFolder::open(&done).unwrap(),
        &mut Work::new(cancel, at),
        other_volume,
    )
}

/// The only item in `done`, which has a hidden name until it is complete.
fn unfinished_copy(folder: &Folder) -> Option<PathBuf> {
    let entry = fs::read_dir(folder.at("done")).ok()?.next()?;
    Some(entry.unwrap().path())
}

/// The removal of a folder starts with a check of all of it. A file that
/// changes after its own check, while another one is compared, must stay.
#[cfg(unix)]
#[test]
fn a_file_that_changes_after_its_check_is_not_removed() {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new();
    let first = folder.write("in/Project/a.txt", b"compared last");
    let last = folder.write("in/Project/z.log", b"one line\n");
    let sources = compared(&folder, &[folder.at("in/Project")]);
    // New permissions alone: the file is compared again by its content.
    fs::set_permissions(&first, fs::Permissions::from_mode(0o600)).unwrap();
    let mut log = fs::File::options().append(true).open(&last).unwrap();
    let mut added = false;
    let outcome = copy_over(&folder, &sources, &CancellationToken::new(), &mut |work| {
        if let PostActionWork::Comparing { path, .. } = work
            && path.to_string_lossy().contains(".arcforge-removing-")
            && !added
        {
            added = true;
            log.write_all(b"another line\n").unwrap();
        }
    });
    assert!(added);
    let SourceOutcome::Kept {
        reason,
        detail,
        copy: Some(_),
        unfinished_copy: None,
    } = &outcome[0]
    else {
        panic!("{outcome:?}");
    };
    assert_eq!(*reason, KeptReason::Changed, "{detail}");
    assert!(detail.contains("z.log” has changed"), "{detail}");
    assert_eq!(fs::read(&last).unwrap(), b"one line\nanother line\n");
    assert_eq!(fs::read(&first).unwrap(), b"compared last");
}

/// Something of another program in the unfinished copy stays, and then the
/// report says where the copy is.
#[test]
fn an_unfinished_copy_that_cannot_be_removed_is_reported() {
    let folder = Folder::new();
    let paths = folder.inputs();
    let sources = compared(&folder, &paths[..1]);
    let before = census(&folder.at("in"));
    let cancel = CancellationToken::new();
    let mut copy = None;
    let outcome = copy_over(&folder, &sources, &cancel, &mut |work| {
        if copy.is_none() && matches!(work, PostActionWork::Copying { .. }) {
            copy = unfinished_copy(&folder);
            fs::write(copy.as_ref().unwrap().join("foreign"), b"not ours").unwrap();
            cancel.cancel();
        }
    });
    let copy = copy.unwrap();
    assert!(copy.join("foreign").exists());
    let SourceOutcome::Kept {
        reason,
        copy: complete,
        unfinished_copy,
        ..
    } = &outcome[0]
    else {
        panic!("{outcome:?}");
    };
    assert_eq!(*reason, KeptReason::Cancelled);
    assert_eq!((complete, unfinished_copy), (&None, &Some(copy)));
    assert_eq!(census(&folder.at("in")), before);
}

#[cfg(target_os = "macos")]
fn set_locked(path: &Path, locked: bool) {
    let flag = if locked { "uchg" } else { "nouchg" };
    let set = std::process::Command::new("/usr/bin/chflags")
        .arg(flag)
        .arg(path)
        .status()
        .unwrap();
    assert!(set.success());
}

/// A locked file can be copied but neither removed nor, as its copy is
/// locked too, taken back.
#[cfg(target_os = "macos")]
#[test]
fn a_locked_file_stays_and_leaves_no_copy() {
    for name in ["in/letter.txt", "in/Project/notes.txt", "in/Project"] {
        let folder = Folder::new();
        let paths = folder.inputs();
        let at = usize::from(name == "in/letter.txt");
        let sources = compared(&folder, &paths[at..=at]);
        let before = census(&folder.at("in"));
        set_locked(&folder.at(name), true);
        let outcome = copy_over(&folder, &sources, &CancellationToken::new(), &mut |_| {});
        set_locked(&folder.at(name), false);
        let left = census(&folder.at("done"));
        for path in left.keys() {
            set_locked(&folder.at("done").join(path), false);
        }
        let SourceOutcome::Kept {
            detail, copy: None, ..
        } = &outcome[0]
        else {
            panic!("{outcome:?}");
        };
        assert!(detail.contains("is locked"), "{detail}");
        assert!(left.is_empty(), "{left:?}");
        assert_eq!(census(&folder.at("in")), before);
    }
}

/// The lock comes while the file is copied, so the copy gets it too.
#[cfg(target_os = "macos")]
#[test]
fn a_copy_that_got_a_lock_is_removed() {
    let folder = Folder::new();
    let paths = folder.inputs();
    let sources = compared(&folder, &paths[1..]);
    let before = census(&folder.at("in"));
    let cancel = CancellationToken::new();
    let outcome = copy_over(&folder, &sources, &cancel, &mut |work| {
        if matches!(work, PostActionWork::Comparing { .. })
            && let Some(copy) = unfinished_copy(&folder)
        {
            set_locked(&copy, true);
            cancel.cancel();
        }
    });
    let left = census(&folder.at("done"));
    for path in left.keys() {
        set_locked(&folder.at("done").join(path), false);
    }
    assert!(
        matches!(
            &outcome[0],
            SourceOutcome::Kept {
                reason: KeptReason::Cancelled,
                ..
            }
        ),
        "{outcome:?}"
    );
    assert!(left.is_empty(), "{left:?}");
    assert_eq!(census(&folder.at("in")), before);
}

/// The tags and comments that Linux desktops keep are values of the user.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn tags_and_comments_move_to_another_volume_too() {
    use rustix::fs::{XattrFlags, getxattr, setxattr};
    let folder = Folder::new();
    let paths = folder.inputs();
    let names = ["user.xdg.tags", "user.xdg.comment", "user.xdg.origin.url"];
    for path in [&folder.at("in/Project"), &folder.at("in/letter.txt")] {
        for name in names {
            match setxattr(path, name, name.as_bytes(), XattrFlags::empty()) {
                Ok(()) => {}
                Err(rustix::io::Errno::NOTSUP) => return,
                Err(error) => panic!("{error}"),
            }
        }
    }
    let sources = compared(&folder, &paths);
    let outcome = copy_over(&folder, &sources, &CancellationToken::new(), &mut |_| {});
    assert!(outcome.iter().all(|outcome| !outcome.kept()), "{outcome:?}");
    for item in ["done/Project", "done/letter.txt"] {
        for name in names {
            let mut value = [0; 64];
            let length = getxattr(folder.at(item), name, &mut value);
            assert_eq!(length, Ok(name.len()), "{item} {name}");
            assert_eq!(&value[..name.len()], name.as_bytes());
        }
    }
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn the_creation_time_moves_too() {
    #[cfg(target_os = "macos")]
    use std::os::macos::fs::FileTimesExt;
    #[cfg(windows)]
    use std::os::windows::fs::FileTimesExt;
    use std::time::{Duration, SystemTime};
    let folder = Folder::new();
    folder.write("in/old/note.txt", b"from another year");
    let created = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    let modified = created + Duration::from_secs(60);
    for name in ["in/old/note.txt", "in/old"] {
        let mut options = fs::File::options();
        #[cfg(target_os = "macos")]
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_WRITE_ATTRIBUTES, and the flag that opens a folder.
            options.access_mode(0x0100).custom_flags(0x0200_0000);
        }
        let times = fs::FileTimes::new()
            .set_modified(modified)
            .set_created(created);
        let item = options.open(folder.at(name)).unwrap();
        item.set_times(times).unwrap();
    }
    let outcome = copy_over(
        &folder,
        &compared(&folder, &[folder.at("in/old")]),
        &CancellationToken::new(),
        &mut |_| {},
    );
    assert!(!outcome[0].kept(), "{outcome:?}");
    for name in ["done/old/note.txt", "done/old"] {
        let copy = fs::metadata(folder.at(name)).unwrap();
        assert_eq!(copy.created().unwrap(), created, "{name}");
        assert_eq!(copy.modified().unwrap(), modified, "{name}");
    }
}

/// Windows removes a read-only file only when it is asked to.
#[cfg(windows)]
#[test]
fn a_read_only_file_moves_to_another_volume() {
    let folder = Folder::new();
    let paths = folder.inputs();
    let before = census(&folder.at("in"));
    for name in ["in/letter.txt", "in/Project/notes.txt", "in/Project"] {
        let mut permissions = fs::metadata(folder.at(name)).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(folder.at(name), permissions).unwrap();
    }
    let sources = compared(&folder, &paths);
    let outcome = copy_over(&folder, &sources, &CancellationToken::new(), &mut |_| {});
    let kept: Vec<_> = outcome.iter().filter(|outcome| outcome.kept()).collect();
    assert!(kept.is_empty(), "{kept:?}");
    assert!(census(&folder.at("in")).is_empty());
    assert_eq!(census(&folder.at("done")), before);
    for name in ["letter.txt", "Project/notes.txt", "Project"] {
        let copy = folder.at("done").join(name);
        let mut permissions = fs::metadata(&copy).unwrap().permissions();
        assert!(permissions.readonly(), "{name}");
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(&copy, permissions).unwrap();
    }
}

/// The same for a copy that did not get complete.
#[cfg(windows)]
#[test]
fn a_stopped_copy_of_a_read_only_file_is_removed() {
    let folder = Folder::new();
    let paths = folder.inputs();
    let mut permissions = fs::metadata(&paths[1]).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&paths[1], permissions).unwrap();
    let sources = compared(&folder, &paths[1..]);
    let cancel = CancellationToken::new();
    let outcome = copy_over(&folder, &sources, &cancel, &mut |work| {
        if matches!(work, PostActionWork::Comparing { .. }) {
            cancel.cancel();
        }
    });
    assert!(outcome[0].kept(), "{outcome:?}");
    assert!(census(&folder.at("done")).is_empty());
    assert!(paths[1].exists());
}

#[cfg(unix)]
#[test]
fn a_source_that_cannot_be_removed_is_not_copied() {
    use std::os::unix::fs::PermissionsExt;
    if rustix::process::geteuid().is_root() {
        return;
    }
    for locked in ["in", "in/Project/Sources"] {
        let folder = Folder::new();
        let paths = folder.inputs();
        let sources = compared(&folder, &paths[..1]);
        let before = census(&folder.at("in"));
        let done = folder.at("done");
        fs::create_dir(&done).unwrap();
        let target = MoveFolder::open(&done).unwrap();
        fs::set_permissions(folder.at(locked), fs::Permissions::from_mode(0o500)).unwrap();
        let cancel = CancellationToken::new();
        let outcome = move_by(
            &sources,
            &target,
            &mut Work::new(&cancel, &mut |_| {}),
            other_volume,
        );
        assert!(
            matches!(
                &outcome[0],
                SourceOutcome::Kept { reason: KeptReason::Refused, copy: None, unfinished_copy: None, detail }
                    if detail.contains("nothing can be moved out of")
            ),
            "{outcome:?}"
        );
        assert!(census(&done).is_empty());
        assert_eq!(census(&folder.at("in")), before);
    }
}

/// The folder loses its permission between the copy and the removal: the
/// report names the complete copy, and a retry finishes the move.
#[cfg(unix)]
#[test]
fn a_retry_finishes_a_move_whose_source_could_not_be_removed() {
    use std::os::unix::fs::PermissionsExt;
    if rustix::process::geteuid().is_root() {
        return;
    }
    let folder = Folder::new();
    let paths = folder.inputs();
    let sources = compared(&folder, &paths[..1]);
    let before = census(&folder.at("in/Project"));
    let done = folder.at("done");
    fs::create_dir(&done).unwrap();
    let target = MoveFolder::open(&done).unwrap();
    let cancel = CancellationToken::new();
    let parent = folder.at("in");
    let outcome = move_by(
        &sources,
        &target,
        &mut Work::new(&cancel, &mut |work| {
            if matches!(work, PostActionWork::Comparing { .. }) {
                fs::set_permissions(&parent, fs::Permissions::from_mode(0o500)).unwrap();
            }
        }),
        other_volume,
    );
    let SourceOutcome::Kept {
        reason: KeptReason::Refused,
        copy: Some(copy),
        ..
    } = &outcome[0]
    else {
        panic!("{outcome:?}");
    };
    assert_eq!(*copy, done.join("Project"));
    assert_eq!(census(&paths[0]), before);
    assert_eq!(census(copy), before);
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o700)).unwrap();
    let outcome = finish_copy(
        &sources[0],
        copy.clone(),
        &mut Work::new(&cancel, &mut |_| {}),
    );
    assert!(
        matches!(outcome, SourceOutcome::Moved { copied: true, .. }),
        "{outcome:?}"
    );
    assert!(!paths[0].exists());
}

/// Between two real file systems, where the test computer has two.
#[cfg(target_os = "linux")]
#[test]
fn a_folder_moves_to_another_file_system() {
    use std::os::unix::fs::MetadataExt;
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let shared = Path::new("/dev/shm");
    let other = |path: &Path| fs::metadata(path).map(|metadata| metadata.dev()).ok();
    if other(shared).is_none() || other(shared) == other(&folder.0) {
        return;
    }
    let sources = folder.inputs();
    let noted = rustix::fs::setxattr(
        &sources[1],
        "user.arcforge",
        b"note",
        rustix::fs::XattrFlags::empty(),
    )
    .is_ok();
    // Linux takes no attribute for a file that is read-only already.
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&sources[1], fs::Permissions::from_mode(0o440)).unwrap();
    }
    let before = census(&folder.at("in"));
    let done = shared.join(folder.0.file_name().unwrap());
    fs::create_dir(&done).unwrap();
    let report = run(
        &mut create(&folder, &host, &move_plan(&done), &sources),
        &host,
    );
    let (moved, left) = (census(&done), census(&folder.at("in")));
    let mut note = [0; 8];
    let kept_note = rustix::fs::getxattr(done.join("letter.txt"), "user.arcforge", &mut note);
    let mode = fs::metadata(done.join("letter.txt")).map_or(0, |file| file.mode() & 0o777);
    fs::remove_dir_all(&done).unwrap();
    assert!(
        matches!(
            report.steps[0].sources[0].outcome,
            SourceOutcome::Moved { copied: true, .. }
        ),
        "{report:?}"
    );
    let mut found = moved;
    found.extend(left);
    assert_eq!(found, before);
    if noted {
        // The note is there, or the source was kept because of it.
        let letter = &report.steps[0].sources[1].outcome;
        match letter {
            SourceOutcome::Moved { .. } => {
                assert_eq!(kept_note, Ok(4));
                assert_eq!(mode, 0o440);
            }
            SourceOutcome::Kept { detail, .. } => {
                assert!(detail.contains("cannot keep the attribute"), "{detail}");
            }
            SourceOutcome::Trashed { .. } => unreachable!(),
        }
    }
}

#[cfg(unix)]
#[test]
fn a_file_system_without_an_exclusive_rename_still_replaces_nothing() {
    use super::super::exclusive::rename_over_placeholder;
    let folder = Folder::new();
    let sources = folder.inputs();
    for source in compared(&folder, &sources) {
        let name = source.path.file_name().unwrap().to_owned();
        let to = folder.at("out").join(&name);
        rename_over_placeholder(&source.path, &to, source.stamp()).unwrap();
        assert!(!source.path.exists() && to.exists());
        // Something has the old name now.
        fs::write(&source.path, b"taken").unwrap();
        assert!(matches!(
            rename_over_placeholder(&to, &source.path, source.stamp()),
            Err(Refusal::Taken)
        ));
        assert_eq!(fs::read(&source.path).unwrap(), b"taken");
        assert!(to.exists());
        // A rename that fails leaves no placeholder.
        let free = folder.at("out/free");
        let missing = folder.at("in/missing");
        assert!(rename_over_placeholder(&missing, &free, source.stamp()).is_err());
        assert!(!free.exists());
    }
}

#[test]
fn a_kept_source_says_why_without_control_characters() {
    let kept = Kept::changed(Path::new("a\nb"), "has changed");
    assert_eq!(kept.detail, "“a\\nb” has changed");
}

/// Linux gives a file on FAT another inode number once it forgot the file.
/// The sources are still known, and what was written since is found out.
#[test]
fn sources_that_got_another_identity_are_moved_unless_they_changed() {
    use crate::archive::stamp::{Forgetting, Identities};
    for (change, identities) in [
        (false, Identities::MadeUp),
        (true, Identities::MadeUp),
        // Each rename moves the change time.
        (false, Identities::Unsure),
        (true, Identities::Unsure),
    ] {
        let _volume = Forgetting::on(identities);
        for trash in [false, true] {
            let folder = Folder::new();
            let host = FakeHost::new(&folder);
            let sources = folder.inputs();
            let place = folder.at("moved");
            fs::create_dir(&place).unwrap();
            let plan = if trash {
                trash_plan()
            } else {
                move_plan(&place)
            };
            let mut actions = create(&folder, &host, &plan, &sources);
            if change {
                change_silently(&folder.at("in/Project/big.bin"));
            }
            let before = census(&folder.at("in"));
            Forgetting::forget();
            let report = actions
                .run(&host, &CancellationToken::new(), &mut |_| {
                    Forgetting::forget()
                })
                .clone();
            if change {
                // The change time tells it before the contents do, where the
                // system says it.
                let reason = match identities {
                    Identities::Unsure if cfg!(unix) => KeptReason::Changed,
                    _ => KeptReason::NotVerified,
                };
                assert_eq!(kept(&report, &sources[0]).0, reason);
                assert!(before.iter().all(|(path, digest)| {
                    !path.starts_with("Project")
                        || census(&folder.at("in")).get(path) == Some(digest)
                }));
            } else {
                assert!(census(&folder.at("in")).is_empty(), "{report:?}");
                let there = census(&folder.at(if trash { "trash" } else { "moved" }));
                assert_eq!(there, before);
            }
        }
    }
}
