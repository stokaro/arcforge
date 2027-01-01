//! Saves that may use the archive and not its folder, as in the App Sandbox
//! of macOS: what they write, what they leave, and what the next start
//! makes of one that ended.
//!
//! The App Sandbox needs a signed application, so each case runs in a child
//! of this test program under `sandbox-exec`, with a profile that refuses
//! the same things of one folder: reading it, and every file in it except
//! the ones named. docs/mac-app-store-capabilities.md has the runs of the
//! real application.

use std::process::{Command, Output};

use super::*;
use crate::archive::folder;

const CASE: &str = "ARCFORGE_FILE_GRANTS_CASE";
const PLACE: &str = "ARCFORGE_FILE_GRANTS_PLACE";

/// Run `case` of [`helper_with_file_grants`] with only `granted` of the
/// folder of archives: files, and folders with all in them.
fn in_sandbox(place: &Place, granted: &[&Path], case: &str) -> Output {
    let quoted = |path: &Path| format!("{:?}", path.to_str().unwrap());
    let files: String = granted
        .iter()
        .map(|path| format!("(subpath {})", quoted(path)))
        .collect();
    let profile = format!(
        "(version 1)(allow default)\
         (deny file-read-data file-write* file-link (subpath {}))\
         (allow file-read-data file-write* file-link {files})",
        quoted(&place.archives())
    );
    Command::new("/usr/bin/sandbox-exec")
        .args(["-p", &profile])
        .arg(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "archive::provider_tests::interrupted_saves::file_grants::helper_with_file_grants",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CASE, case)
        .env(PLACE, &place.0)
        .output()
        .unwrap()
}

fn passes(output: &Output) {
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && text.contains("CASE DONE"),
        "{text}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// An archive of each format this test writes.
fn archives(place: &Place) -> Vec<(PathBuf, CreateFormat)> {
    [
        ("report.zip", zip()),
        ("report.tar", tar()),
        ("report.tar.gz", tar_gz()),
        ("report.7z", sevenz()),
        ("report.rar", rar(None)),
    ]
    .map(|(name, format)| (place.archives().join(name), format))
    .into()
}

/// `path` with `prefix` before its name.
fn named(path: &Path, prefix: &str) -> PathBuf {
    path.with_file_name(format!(
        "{prefix}-{}",
        path.file_name().unwrap().to_string_lossy()
    ))
}

/// Run by the tests below in a sandbox, and does nothing otherwise.
#[test]
fn helper_with_file_grants() {
    let (Some(case), Some(root)) = (std::env::var_os(CASE), std::env::var_os(PLACE)) else {
        return;
    };
    // The test that started this one removes the place.
    let place = std::mem::ManuallyDrop::new(Place(root.into()));
    // The sandbox refuses what it has to.
    let refused = fs::read_dir(place.archives()).unwrap_err();
    assert_eq!(refused.raw_os_error(), Some(1));
    assert!(fs::read(place.archives().join("beside.txt")).is_err());
    let _files_only = folder::files_only();
    match case.to_str().unwrap() {
        "save" => save_everywhere(&place),
        "steps" => stop_at_each_step(&place),
        "list" => export_and_rename(&place),
        "retain" => keep_what_could_not_be_published(&place),
        "extract" => extract_into_the_folder(&place),
        other => panic!("{other}"),
    }
    let made = folder::MADE.take();
    if case != "extract" {
        assert!(!made.is_empty(), "the saves staged elsewhere");
    }
    let left: Vec<_> = made
        .iter()
        .filter(|path| path.exists())
        .map(|path| (path, fs::read_dir(path).map(Iterator::collect::<Vec<_>>)))
        .collect();
    assert!(left.is_empty(), "{left:?}");
    println!("CASE DONE");
}

/// Create an archive, and save it in place, under a new name and over
/// another file.
fn save_everywhere(place: &Place) {
    for (path, format) in archives(place) {
        let case = path.display().to_string();
        create(&place.inputs(), &path, format).unwrap_or_else(|error| panic!("{case}: {error}"));
        let snapshot = open_path(&path);
        if !snapshot.capabilities.supports(ArchiveCapability::SaveCopy) {
            assert_eq!(entry_names(&snapshot).len(), 4, "{case}");
            continue;
        }
        let (removed, expected) = without_noise(&snapshot);
        let (copy, taken) = (named(&path, "copy"), named(&path, "taken"));
        for target in [
            SaveTarget::NewFile(&copy),
            SaveTarget::ReplaceExisting(&taken),
            SaveTarget::ReplaceSource,
        ] {
            save(&snapshot, &removed, target).unwrap_or_else(|error| panic!("{case}: {error}"));
        }
        for saved in [&path, &copy, &taken] {
            assert_eq!(entry_names(&open_path(saved)), expected, "{case}");
        }
        // A name that is taken is refused.
        let saved = open_path(&path);
        let last = BTreeSet::from([saved.entries[0].id]);
        let refused = save(&saved, &last, SaveTarget::NewFile(&copy)).unwrap_err();
        assert!(
            matches!(refused, ArchiveError::DestinationExists(_)),
            "{case}: {refused:?}"
        );
        // So is a file the user did not choose, with the folder to ask for.
        for target in ["beside.txt", "absent.zip"].map(|name| path.with_file_name(name)) {
            let target = match target.exists() {
                true => SaveTarget::ReplaceExisting(&target),
                false => SaveTarget::NewFile(&target),
            };
            match save(&saved, &last, target) {
                Err(ArchiveError::FolderNotGranted { native, .. }) => {
                    assert_eq!(*native, place.archives(), "{case}");
                }
                other => panic!("{case}: {:?}", other.map(|_| ())),
            }
        }
        assert!(!path.with_file_name("absent.zip").exists(), "{case}");
    }
}

/// Write the listing of an archive and a value to new files, and rename
/// the archive.
fn export_and_rename(place: &Place) {
    let source = place.archives().join("report.zip");
    let listing = place.archives().join("report.csv");
    let snapshot = open_path(&source);
    let export = || {
        export_listing(
            &snapshot,
            &ListingRequest::all(&snapshot),
            ListingFormat::Csv,
            &listing,
            &ListingLimits::user_started(),
            &CancellationToken::new(),
        )
    };
    export().unwrap();
    let text = fs::read_to_string(&listing).unwrap();
    assert!(text.contains("noise.bin"), "{text}");
    assert!(matches!(export(), Err(ArchiveError::DestinationExists(_))));
    assert_eq!(fs::read_to_string(&listing).unwrap(), text);
    for value in [b"first".as_slice(), b"second"] {
        let exported = place.archives().join("value.bin");
        crate::archive::apple_double_inspect::write_value(&snapshot, &exported, value).unwrap();
        assert_eq!(fs::read(&exported).unwrap(), value);
    }
    // A temporary copy that the user keeps on another volume.
    let kept = place.0.join("kept.txt");
    fs::write(&kept, b"edited").unwrap();
    let exported = place.archives().join("value.bin");
    crate::archive::temporary::copy_into_place(&kept, &exported).unwrap();
    assert_eq!(fs::read(&exported).unwrap(), b"edited");
    assert!(!kept.exists());
    let bytes = fs::read(&source).unwrap();
    let renamed = place.archives().join("renamed.zip");
    let moved = crate::archive::move_file(&source, &renamed, false, &CancellationToken::new());
    assert!(!moved.unwrap().copied);
    assert!(!source.exists());
    assert_eq!(fs::read(&renamed).unwrap(), bytes);
    let beside = place.archives().join("not-chosen.zip");
    let refused = crate::archive::move_file(&renamed, &beside, false, &CancellationToken::new());
    assert!(
        matches!(&refused, Err(ArchiveError::FolderNotGranted { native, .. })
            if **native == place.archives()),
        "{refused:?}"
    );
    assert_eq!(fs::read(&renamed).unwrap(), bytes);
}

/// End a save in place and one to a new name at every step, and look at
/// what the next start, which has the folder no more than this one, makes
/// of it.
fn stop_at_each_step(place: &Place) {
    let source = place.archives().join("report.zip");
    let snapshot = open_path(&source);
    let (removed, expected) = without_noise(&snapshot);
    let original = fs::read(&source).unwrap();
    for step in [Step::Written, Step::Verified, Step::Placed, Step::Finished] {
        let case = format!("new file, {step:?}");
        let copy = named(&source, "copy");
        assert!(interrupted(&place.root(), step, || save(
            &snapshot,
            &removed,
            SaveTarget::NewFile(&copy)
        )));
        after_restart(place, &copy, None, &expected, step, &case);
        if copy.exists() {
            fs::remove_file(&copy).unwrap();
        }
    }
    for step in [Step::Written, Step::Verified, Step::Placed, Step::Finished] {
        let case = format!("in place, {step:?}");
        // A save rewrites the archive, so each begins with the original.
        fs::write(&source, &original).unwrap();
        let snapshot = open_path(&source);
        assert!(interrupted(&place.root(), step, || save(
            &snapshot,
            &removed,
            SaveTarget::ReplaceSource
        )));
        after_restart(place, &source, Some(&original), &expected, step, &case);
    }
}

fn after_restart(
    place: &Place,
    target: &Path,
    original: Option<&[u8]>,
    expected: &[String],
    step: Step,
    case: &str,
) {
    let (_session, mut scan) = next_start(&place.root());
    assert!(scan.problems.is_empty(), "{case}: {:?}", scan.problems);
    let published = matches!(step, Step::Placed | Step::Finished);
    if published {
        assert_eq!(entry_names(&open_path(target)), expected, "{case}");
    } else {
        assert_eq!(fs::read(target).ok().as_deref(), original, "{case}");
    }
    if step != Step::Verified {
        // Nothing to keep: partial output, or the stage of a finished save.
        assert!(scan.sessions.is_empty(), "{case}: {scan:?}");
        assert_eq!(scan.cleared, 1, "{case}");
        return;
    }
    let session = scan.sessions.pop().expect("the checked archive is offered");
    let [found] = session.saves.as_slice() else {
        panic!("{case}: {session:?}");
    };
    assert_eq!(found.target, target, "{case}");
    assert_eq!(found.target_present, original.is_some(), "{case}");
    let recovered = session.recover_into(&place.rescued());
    assert!(
        recovered.removed && recovered.failed.is_empty(),
        "{case}: {recovered:?}"
    );
    let [moved] = recovered.moved.as_slice() else {
        panic!("{case}: {recovered:?}");
    };
    assert_eq!(entry_names(&open_path(moved)), expected, "{case}");
    fs::remove_file(moved).unwrap();
}

/// A checked archive that could not be published stays, and the next start
/// offers it.
fn keep_what_could_not_be_published(place: &Place) {
    let source = place.archives().join("report.zip");
    let original = fs::read(&source).unwrap();
    let snapshot = open_path(&source);
    let (removed, expected) = without_noise(&snapshot);
    let kept = {
        let session = Session::start(&place.root()).unwrap();
        let _journal = journal_into(&session);
        provider::fail_next_replace(std::io::ErrorKind::PermissionDenied);
        let kept = match save(&snapshot, &removed, SaveTarget::ReplaceSource) {
            Err(ArchiveError::SaveNotPublished { recovery_path, .. }) => recovery_path,
            other => panic!("{:?}", other.map(|_| ())),
        };
        drop(_journal);
        end_session(session);
        kept
    };
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(entry_names(&open_path(Path::new(&kept))), expected);
    after_restart(
        place,
        &source,
        Some(&original),
        &expected,
        Step::Verified,
        "kept",
    );
    assert!(!Path::new(&kept).exists());
}

/// Extract into a folder the user chose, over what is there and into a new
/// folder in it. The folder around it is not granted.
fn extract_into_the_folder(place: &Place) {
    let chosen = place.archives().join("chosen");
    for (path, _) in archives(place) {
        let case = path.display().to_string();
        let snapshot = open_path(&path);
        let extract = |folder: &Path, placement, files| {
            let report = crate::archive::extract_archive_with(
                &snapshot,
                &ExtractionSelection::All,
                folder,
                &crate::archive::ExtractionOptions {
                    placement,
                    files,
                    preserve_metadata: true,
                    ..Default::default()
                },
                &crate::archive::ExtractionLimits::default(),
                &CancellationToken::new(),
                &mut |_| {},
            )
            .unwrap_or_else(|error| panic!("{case}: {error}"));
            assert_eq!(
                report.status,
                crate::archive::ExtractionStatus::Completed,
                "{case}: {report:?}"
            );
        };
        extract(
            &chosen,
            Placement::ExistingDirectory,
            ConflictChoice::Replace,
        );
        let new = chosen.join(path.extension().unwrap());
        extract(&new, Placement::NewDirectory, ConflictChoice::Stop);
        for folder in [&chosen, &new] {
            for name in entry_names(&snapshot) {
                assert!(folder.join(&name).exists(), "{case}: {name}");
            }
        }
    }
}

fn place_with(setup: impl FnOnce(&Place)) -> Place {
    let place = Place::new();
    place.inputs();
    fs::write(place.archives().join("beside.txt"), b"not granted").unwrap();
    setup(&place);
    place
}

#[test]
fn a_save_needs_only_the_files_the_user_chose() {
    let place = place_with(|place| {
        for (path, _) in archives(place) {
            fs::write(named(&path, "taken"), b"another archive").unwrap();
        }
    });
    let granted: Vec<PathBuf> = archives(&place)
        .into_iter()
        .flat_map(|(path, _)| [named(&path, "copy"), named(&path, "taken"), path])
        .collect();
    let files: Vec<&Path> = granted.iter().map(PathBuf::as_path).collect();
    passes(&in_sandbox(&place, &files, "save"));
    // Nothing else appeared beside the archives.
    let mut expected: Vec<String> = granted
        .iter()
        .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
        .chain(["beside.txt".into()])
        .collect();
    expected.sort();
    assert_eq!(listed(&place.archives()), expected);
    assert_eq!(
        fs::read(place.archives().join("beside.txt")).unwrap(),
        b"not granted"
    );
}

#[test]
fn a_save_that_ended_without_its_folder_is_found_by_the_next_start() {
    let place = place_with(|place| {
        create(&place.inputs(), &place.archives().join("report.zip"), zip()).unwrap();
    });
    let source = place.archives().join("report.zip");
    let files = [source.as_path(), &named(&source, "copy")];
    passes(&in_sandbox(&place, &files, "steps"));
}

#[test]
fn an_export_and_a_rename_need_only_the_files_the_user_named() {
    let place = place_with(|place| {
        create(&place.inputs(), &place.archives().join("report.zip"), zip()).unwrap();
    });
    let files = ["report.zip", "report.csv", "value.bin", "renamed.zip"]
        .map(|name| place.archives().join(name));
    let files: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    passes(&in_sandbox(&place, &files, "list"));
    assert_eq!(
        listed(&place.archives()),
        ["beside.txt", "renamed.zip", "report.csv", "value.bin"]
    );
}

#[test]
fn a_save_without_its_folder_keeps_an_archive_it_could_not_publish() {
    let place = place_with(|place| {
        create(&place.inputs(), &place.archives().join("report.zip"), zip()).unwrap();
    });
    let source = place.archives().join("report.zip");
    passes(&in_sandbox(&place, &[&source], "retain"));
}

#[test]
fn an_extraction_needs_only_the_folder_it_writes_to() {
    let place = place_with(|place| {
        for (path, format) in archives(place) {
            create(&place.inputs(), &path, format).unwrap();
        }
        fs::create_dir(place.archives().join("chosen")).unwrap();
    });
    let before = listed(&place.archives());
    let files: Vec<PathBuf> = archives(&place)
        .into_iter()
        .map(|(path, _)| path)
        .chain([place.archives().join("chosen")])
        .collect();
    let files: Vec<&Path> = files.iter().map(PathBuf::as_path).collect();
    passes(&in_sandbox(&place, &files, "extract"));
    assert_eq!(listed(&place.archives()), before);
    // Nothing of the work stays in the folder either.
    let left = fs::read_dir(place.archives().join("chosen")).unwrap();
    let left: Vec<_> = left.map(|entry| entry.unwrap().file_name()).collect();
    assert!(
        left.iter()
            .all(|name| !name.to_string_lossy().starts_with(".arcforge")),
        "{left:?}"
    );
}
