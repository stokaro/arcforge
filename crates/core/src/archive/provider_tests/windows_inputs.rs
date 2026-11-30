use std::os::windows::fs::{FileTimesExt, OpenOptionsExt};

use super::add_files::no_edits;
use super::*;

#[test]
fn rejects_a_replacement_file_with_the_same_windows_timestamps() {
    check_replaced_input(false);
}

#[test]
fn rejects_a_replacement_directory_with_the_same_windows_timestamps() {
    check_replaced_input(true);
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
            },
            &limits,
            &cancel,
        )
    };
    for path in [junction.clone(), junction.join(""), junction.join(".")] {
        let creation =
            plan_new_archive_inputs(std::slice::from_ref(&path), &limits, &cancel).unwrap();
        let add = update(&path, UpdateMode::AddReplace).unwrap();
        for preview in [creation.preview(), &add] {
            assert_eq!(preview.summary().added, 0);
            assert!(matches!(
                preview.items[0].action,
                InputAction::Skip {
                    reason: InputSkip::Link,
                }
            ));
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
    );
    assert!(
        matches!(created, Err(ArchiveError::InputUnavailable { .. })),
        "Create must refuse a replacement that has the same timestamps"
    );
    assert!(!destination.exists());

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
