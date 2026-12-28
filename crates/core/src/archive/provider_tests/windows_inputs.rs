use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};

use super::add_files::no_edits;
use super::*;

#[test]
fn create_reports_and_save_rejects_a_replacement_file_with_the_same_windows_timestamps() {
    check_replaced_input(false);
}

#[test]
fn create_reports_and_save_rejects_a_replacement_directory_with_the_same_windows_timestamps() {
    check_replaced_input(true);
}

#[test]
fn create_holds_the_windows_input_against_writes_during_streaming() {
    let archive = TempArchive::new(&[]);
    let input = archive.directory.join("input.txt");
    let original = vec![b'a'; 128 * 1024];
    fs::write(&input, &original).unwrap();
    let cancel = CancellationToken::new();
    let plan = plan_new_archive_inputs(
        std::slice::from_ref(&input),
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    let output = archive.directory.join("output.zip");
    let mut attempted = false;
    let result = create_archive(
        &plan,
        &output,
        &CreateOptions {
            compression: CreateCompression::Stored,
            ..CreateOptions::default()
        },
        &StreamLimits::default(),
        &cancel,
        &mut |progress| {
            if progress.phase == CreatePhase::Writing && progress.bytes_done > 0 && !attempted {
                let error = OpenOptions::new()
                    .write(true)
                    .open(&input)
                    .expect_err("a competing writer cannot open the payload during creation");
                assert_eq!(error.raw_os_error(), Some(32)); // ERROR_SHARING_VIOLATION
                attempted = true;
            }
        },
    )
    .unwrap();
    assert!(attempted);
    assert_eq!(preview(&result.snapshot, 0).bytes, original);
    assert_eq!(fs::read(&input).unwrap(), original);
    assert!(OpenOptions::new().write(true).open(&input).is_ok());
}

#[test]
fn create_reads_beside_an_existing_writer_but_save_still_refuses() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"input.txt", b"before")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let input = archive.directory.join("input.txt");
    fs::write(&input, b"replacement").unwrap();
    let cancel = CancellationToken::new();
    let plan = plan_new_archive_inputs(
        std::slice::from_ref(&input),
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    let mut files = StagedFiles::new();
    files
        .replaced
        .insert(0, StagedInput::new_for_test(input.clone()));
    let output = archive.directory.join("output.zip");
    let destination = archive.directory.join("existing.zip");
    fs::write(&destination, b"keep existing contents").unwrap();
    let writer = OpenOptions::new().write(true).open(&input).unwrap();
    let created = create_archive(
        &plan,
        &output,
        &CreateOptions::default(),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    // An open writer alone does not mean the bytes changed.
    assert!(created.report.is_complete());
    assert_eq!(preview(&created.snapshot, 0).bytes, b"replacement");
    for target in [
        SaveTarget::ReplaceSource,
        SaveTarget::ReplaceExisting(&destination),
    ] {
        let error = save_archive(
            &source,
            no_edits(&BTreeSet::new(), &files),
            target,
            &StreamLimits::default(),
            &cancel,
        )
        .unwrap_err();
        assert!(
            matches!(error, ArchiveError::InputUnavailable { .. }),
            "{error}"
        );
    }
    drop(writer);
    assert_eq!(fs::read(&input).unwrap(), b"replacement");
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
    assert_eq!(fs::read(&destination).unwrap(), b"keep existing contents");
}

#[test]
fn a_windows_junction_cannot_supply_an_input_identity() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"retained.txt", b"original")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let target = archive.directory.join("target");
    let junction = archive.directory.join("reviewed");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("notes.txt"), b"synthetic").unwrap();
    let result = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&junction)
        .arg(&target)
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");

    let handle = arcforge_platform_fs::open_input_metadata(&junction).unwrap();
    let error = arcforge_platform_fs::input_file_identity(&handle).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::Unsupported);
    assert!(error.to_string().contains("reparse"));
    drop(handle);

    let cancel = CancellationToken::new();
    let limits = InputLimits::default();
    let source = archive.open();
    let update = |input: &PathBuf, mode| {
        plan_inputs(
            &source,
            no_edits(&BTreeSet::new(), &StagedFiles::new()),
            &InputRequest {
                sources: std::slice::from_ref(input),
                destination: "",
                mode,
                filter: None,
            },
            &limits,
            &cancel,
        )
    };
    for path in [junction.clone(), junction.join(""), junction.join(".")] {
        let creation =
            plan_new_archive_inputs(std::slice::from_ref(&path), &limits, &cancel).unwrap();
        let add = update(&path, UpdateMode::AddReplace).unwrap();
        // A new archive stores symbolic links, not junctions; an edit
        // leaves out every link.
        for (preview, reason) in [
            (creation.preview(), InputSkip::ReparsePoint),
            (&add, InputSkip::Link),
        ] {
            assert_eq!(preview.summary().added, 0);
            assert_eq!(preview.summary().problems, 0);
            assert_eq!(preview.items[0].action, InputAction::Skip { reason });
        }
        assert!(matches!(
            update(&path, UpdateMode::Synchronize),
            Err(ArchiveError::Unsupported(_))
        ));
    }

    for path in [target.clone(), target.join(""), target.join(".")] {
        assert_eq!(
            update(&path, UpdateMode::AddReplace)
                .unwrap()
                .summary()
                .added,
            2
        );
        assert_eq!(
            update(&path, UpdateMode::Synchronize)
                .unwrap()
                .summary()
                .added,
            1
        );
    }
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}

fn check_replaced_input(directory: bool) {
    let fixture = zip_fixture(&[EntryFixture::stored(b"retained.txt", b"original")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let source = archive.open();
    let input = archive.directory.join("reviewed");
    make_input(&input, directory, b"old");
    let expected = fs::metadata(&input).unwrap();
    let cancel = CancellationToken::new();
    let sources = std::slice::from_ref(&input);
    let limits = InputLimits::default();
    let creation = plan_new_archive_inputs(sources, &limits, &cancel).unwrap();
    let update = plan_inputs(
        &source,
        no_edits(&BTreeSet::new(), &StagedFiles::new()),
        &InputRequest {
            sources,
            destination: "",
            mode: UpdateMode::AddReplace,
            filter: None,
        },
        &limits,
        &cancel,
    )
    .unwrap();
    assert_eq!(creation.preview().summary().added, 1);
    assert_eq!(update.summary().added, 1);

    // Keep the original object alive under another name throughout the test.
    fs::rename(&input, archive.directory.join("original-input")).unwrap();
    make_input(&input, directory, b"new");
    // FILE_WRITE_ATTRIBUTES / FILE_FLAG_BACKUP_SEMANTICS. The latter also
    // permits opening a directory for its metadata.
    File::options()
        .access_mode(0x0100)
        .custom_flags(0x0200_0000)
        .open(&input)
        .unwrap()
        .set_times(
            FileTimes::new()
                .set_created(expected.created().unwrap())
                .set_modified(expected.modified().unwrap()),
        )
        .unwrap();
    let replacement = fs::metadata(&input).unwrap();
    assert_eq!(replacement.created().unwrap(), expected.created().unwrap());
    assert_eq!(
        replacement.modified().unwrap(),
        expected.modified().unwrap()
    );
    assert_eq!(replacement.len(), expected.len());
    assert_eq!(
        replacement.permissions().readonly(),
        expected.permissions().readonly()
    );

    let destination = archive.directory.join("new.zip");
    let created = create_archive(
        &creation,
        &destination,
        &CreateOptions::default(),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let path = if directory { "reviewed/" } else { "reviewed" };
    assert_eq!(created.report.changed().collect::<Vec<_>>(), [path]);
    assert!(!created.report.is_complete());
    assert!(created.report.left_out.is_empty());
    assert_eq!(created.snapshot.entries.len(), 1);
    assert_eq!(created.snapshot.entries[0].is_directory, directory);
    if !directory {
        assert_eq!(preview(&created.snapshot, 0).bytes, b"new");
    }

    let mut removed = BTreeSet::new();
    let mut files = StagedFiles::new();
    let mut new_folders = NewFolders::new();
    update.stage(&mut removed, &mut files, &mut new_folders);
    let saved = save_archive(
        &source,
        ArchiveEdits {
            new_folders: &new_folders,
            ..no_edits(&removed, &files)
        },
        SaveTarget::ReplaceSource,
        &StreamLimits::default(),
        &cancel,
    );
    assert!(
        matches!(saved, Err(ArchiveError::InputUnavailable { .. })),
        "Save must refuse a replacement that has the same timestamps"
    );
    assert_eq!(fs::read(&archive.path).unwrap(), fixture.bytes);
}

fn make_input(path: &Path, directory: bool, bytes: &[u8]) {
    if directory {
        fs::create_dir(path).unwrap();
    } else {
        fs::write(path, bytes).unwrap();
    }
}

/// The target of the link entry `name`, as the archive stores it.
fn stored_link(snapshot: &ArchiveSnapshot, name: &str) -> String {
    let entry = snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == name)
        .unwrap_or_else(|| panic!("{name} is not in the archive"));
    assert_eq!(entry.kind, EntryKind::Symlink, "{name}");
    match &entry.link {
        Some(EntryLink::Symbolic {
            target: Some(target),
            ..
        }) => target.clone(),
        Some(EntryLink::Symbolic { target: None, .. }) => {
            String::from_utf8(preview(snapshot, entry.id).bytes).unwrap()
        }
        other => panic!("{name}: {other:?}"),
    }
}

/// A new ZIP or TAR stores a Windows symbolic link with `/` between the
/// parts of its target; a junction stays out. Creating a symbolic link
/// needs Developer Mode or the privilege, so the test says when it cannot.
#[test]
fn a_new_archive_stores_windows_symbolic_links_with_forward_slashes() {
    use std::os::windows::fs::{symlink_dir, symlink_file};
    let archive = TempArchive::new(&[]);
    let root = archive.directory.join("root");
    fs::create_dir_all(root.join("data").join("sub")).unwrap();
    fs::write(root.join("data").join("file.txt"), b"file").unwrap();
    if let Err(error) = symlink_file(r"data\file.txt", root.join("file-link")) {
        eprintln!("skipped: this account cannot create symbolic links: {error}");
        return;
    }
    symlink_dir(r"data\sub", root.join("folder-link")).unwrap();
    symlink_file(r"C:\Windows\win.ini", root.join("absolute")).unwrap();
    // A relative link whose first folder is named UNC, inside the archive,
    // and an absolute one to a volume path: the reparse data's flag, not
    // the text, says which is which.
    fs::create_dir(root.join("UNC")).unwrap();
    fs::write(root.join("UNC").join("notes.txt"), b"notes").unwrap();
    symlink_file(r"UNC\notes.txt", root.join("rel")).unwrap();
    let volume = r"\\?\Volume{00000000-1111-2222-3333-444444444444}\Windows\win.ini";
    symlink_file(volume, root.join("vol")).unwrap();
    let result = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(root.join("junction"))
        .arg(root.join("data"))
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");

    let cancel = CancellationToken::new();
    let plan = plan_new_archive_inputs(
        std::slice::from_ref(&root),
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    let item = |path: &str| {
        plan.preview()
            .items
            .iter()
            .find(|item| item.path == path)
            .unwrap_or_else(|| panic!("{path}"))
            .clone()
    };
    let link = |target: &str, warning| {
        Some(PlannedLink {
            target: target.into(),
            warning,
        })
    };
    assert_eq!(item("root/file-link").link, link("data/file.txt", None));
    assert_eq!(item("root/folder-link").link, link("data/sub", None));
    assert_eq!(
        item("root/absolute").link,
        link("C:/Windows/win.ini", Some(LinkWarning::Absolute))
    );
    assert_eq!(item("root/rel").link, link("UNC/notes.txt", None));
    let volume_target = "//?/Volume{00000000-1111-2222-3333-444444444444}/Windows/win.ini";
    assert_eq!(
        item("root/vol").link,
        link(volume_target, Some(LinkWarning::Absolute))
    );
    assert_eq!(
        item("root/junction").action,
        InputAction::Skip {
            reason: InputSkip::ReparsePoint,
        }
    );
    assert_eq!(plan.preview().summary().problems, 0);
    assert!(
        !plan
            .preview()
            .items
            .iter()
            .any(|item| item.path.starts_with("root/folder-link/")
                || item.path.starts_with("root/junction/"))
    );

    let tar = CreateOptions {
        format: CreateFormat::Tar(crate::archive::tar::TarWriteOptions::default()),
        ..CreateOptions::default()
    };
    for (name, options) in [("links.zip", CreateOptions::default()), ("links.tar", tar)] {
        let created = create_archive(
            &plan,
            &archive.directory.join(name),
            &options,
            &StreamLimits::default(),
            &cancel,
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        let snapshot = &created.snapshot;
        assert_eq!(stored_link(snapshot, "root/file-link"), "data/file.txt");
        assert_eq!(stored_link(snapshot, "root/folder-link"), "data/sub");
        assert_eq!(stored_link(snapshot, "root/absolute"), "C:/Windows/win.ini");
        assert_eq!(stored_link(snapshot, "root/rel"), "UNC/notes.txt");
        assert_eq!(stored_link(snapshot, "root/vol"), volume_target);
    }

    // A link made again after the review is another link.
    // Keep the old link alive so the filesystem cannot reuse its ID.
    fs::rename(root.join("file-link"), archive.directory.join("old-link")).unwrap();
    symlink_file(r"data\file.txt", root.join("file-link")).unwrap();
    let output = archive.directory.join("again.zip");
    let created = create_archive(
        &plan,
        &output,
        &CreateOptions::default(),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(
        created.report.changed().collect::<Vec<_>>(),
        ["root/file-link"]
    );
    assert_eq!(
        stored_link(&created.snapshot, "root/file-link"),
        "data/file.txt"
    );
}
