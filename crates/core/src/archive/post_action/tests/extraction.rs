//! An extracted archive goes only after everything in it was written, and
//! then with every file of its set.

use super::*;
use crate::archive::rar::RarWriteOptions;
use crate::archive::tar::TarWriteOptions;
use crate::archive::{
    ConflictChoice, CreateFormat, ExtractionOptions, ExtractionReport, ExtractionSelection,
    Placement, WorkProgressSink, extract_archive_with, split_file,
};

/// A ZIP of [`Folder::inputs`] at `in/data.zip`, with the inputs gone.
fn archive(folder: &Folder) -> PathBuf {
    let sources = folder.inputs();
    let path = folder.at("in/data.zip");
    write_archive(
        &plan_inputs(&sources),
        &path,
        &CreateOptions::default(),
        None,
    );
    fs::remove_dir_all(&sources[0]).unwrap();
    fs::remove_file(&sources[1]).unwrap();
    path
}

fn extract(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    destination: &Path,
    options: &ExtractionOptions,
    cancel: &CancellationToken,
) -> ExtractionReport {
    extract_archive_with(
        snapshot,
        selection,
        destination,
        options,
        &extraction_limits(),
        cancel,
        &mut |_| {},
    )
    .unwrap()
}

/// Extract everything in `snapshot` under `plan`, up to the actions.
fn extracted(
    folder: &Folder,
    host: &FakeHost,
    plan: &PostActionPlan,
    snapshot: &ArchiveSnapshot,
) -> PostActions {
    let destination = folder.at("out/data");
    let prepared = PreparedPostActions::for_extraction(plan, snapshot, &destination, host).unwrap();
    let report = extract(
        snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionOptions::default(),
        &CancellationToken::new(),
    );
    prepared.after_extraction(snapshot, &report)
}

#[test]
fn an_archive_goes_to_the_trash_after_everything_was_extracted() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let path = archive(&folder);
    let before = census(&folder.at("in"));
    let plan = PostActionPlan {
        reveal: true,
        notify: true,
        ..trash_plan()
    };
    let mut actions = extracted(&folder, &host, &plan, &open(&path));
    assert_eq!(census(&folder.at("in")), before);
    let report = run(&mut actions, &host);
    assert!(report.succeeded(), "{report:?}");
    assert!(!path.exists());
    assert_eq!(census(&folder.at("trash")), before);
    assert_eq!(*host.revealed.borrow(), [folder.at("out/data")]);
    assert_eq!(
        host.notices.borrow()[0].body,
        "“data.zip” was extracted to “data”."
    );
}

#[test]
fn a_partial_extraction_keeps_the_archive() {
    for what in ["selection", "skipped", "folder left out"] {
        let folder = Folder::new();
        let host = FakeHost::new(&folder);
        let path = archive(&folder);
        let before = census(&folder.at("in"));
        let snapshot = open(&path);
        let destination = folder.at("out/data");
        let mut selection = ExtractionSelection::All;
        let mut options = ExtractionOptions::default();
        match what {
            "selection" => {
                let all: Vec<_> = snapshot.entries.iter().map(|entry| entry.id).collect();
                selection = ExtractionSelection::ExactEntries(all[..all.len() - 1].to_vec());
            }
            "skipped" => {
                folder.write("out/data/letter.txt", b"an older letter");
                options.placement = Placement::ExistingDirectory;
                options.files = ConflictChoice::Skip;
            }
            _ => {
                // An empty folder that was not selected counts too.
                let empty = "Project/Empty Folder/";
                selection = ExtractionSelection::ExactEntries(
                    snapshot
                        .entries
                        .iter()
                        .filter(|entry| entry.name.display != empty)
                        .map(|entry| entry.id)
                        .collect(),
                );
            }
        }
        let prepared = PreparedPostActions::for_extraction(
            &PostActionPlan {
                notify: true,
                ..trash_plan()
            },
            &snapshot,
            &destination,
            &host,
        )
        .unwrap();
        let cancel = CancellationToken::new();
        let extraction = extract(&snapshot, &selection, &destination, &options, &cancel);
        let mut actions = prepared.after_extraction(&snapshot, &extraction);
        let report = run(&mut actions, &host);
        let (reason, detail) = kept(&report, &path);
        assert_eq!(reason, KeptReason::Incomplete, "{what}: {detail}");
        assert_eq!(census(&folder.at("in")), before, "{what}");
        assert_eq!(host.trashed.get(), 0);
        // Another try cannot change what was extracted.
        assert_eq!(actions.retryable(), []);
        assert!(host.notices.borrow()[0].body.contains("but one action"));
    }
}

#[test]
fn a_flat_extraction_needs_no_folders_and_renamed_outputs_count() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let path = archive(&folder);
    let snapshot = open(&path);
    let destination = folder.at("out/data");
    folder.write("out/data/letter.txt", b"an older letter");
    let options = ExtractionOptions {
        placement: Placement::ExistingDirectory,
        flatten: true,
        files: ConflictChoice::KeepBoth,
        ..ExtractionOptions::default()
    };
    let prepared =
        PreparedPostActions::for_extraction(&trash_plan(), &snapshot, &destination, &host).unwrap();
    let cancel = CancellationToken::new();
    let extraction = extract(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &options,
        &cancel,
    );
    let report = run(
        &mut prepared.after_extraction(&snapshot, &extraction),
        &host,
    );
    assert!(report.succeeded(), "{report:?}");
    assert!(folder.at("trash/data.zip").exists());
}

#[test]
fn a_damaged_file_or_a_cancel_keeps_the_archive() {
    for what in ["damaged", "cancelled"] {
        let folder = Folder::new();
        let host = FakeHost::new(&folder);
        let path = archive(&folder);
        if what == "damaged" {
            // In the data of the large file, behind every small entry.
            let mut bytes = fs::read(&path).unwrap();
            let middle = bytes.len() / 2;
            bytes[middle] ^= 0xff;
            fs::write(&path, bytes).unwrap();
        }
        let before = census(&folder.at("in"));
        let snapshot = open(&path);
        let destination = folder.at("out/data");
        let plan = PostActionPlan {
            reveal: true,
            notify: true,
            ..trash_plan()
        };
        let prepared =
            PreparedPostActions::for_extraction(&plan, &snapshot, &destination, &host).unwrap();
        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        let extraction = extract_archive_with(
            &snapshot,
            &ExtractionSelection::All,
            &destination,
            &ExtractionOptions::default(),
            &extraction_limits(),
            &cancel,
            &mut |progress| {
                if what == "cancelled" && progress.bytes_written > 0 {
                    stop.cancel();
                }
            },
        )
        .unwrap();
        let mut actions = prepared.after_extraction(&snapshot, &extraction);
        let report = run(&mut actions, &host);
        assert_eq!(census(&folder.at("in")), before, "{what}");
        if what == "damaged" {
            assert_eq!(extraction.unread(), 1);
            let (reason, detail) = kept(&report, &path);
            assert_eq!(reason, KeptReason::Incomplete);
            assert!(detail.contains("is damaged"), "{detail}");
            continue;
        }
        assert!(extraction.error.is_some());
        assert!(
            report
                .steps
                .iter()
                .all(|step| matches!(step.outcome, StepOutcome::NotRun { .. })),
            "{report:?}"
        );
        assert_eq!(actions.retryable(), []);
        assert!(host.revealed.borrow().is_empty() && host.notices.borrow().is_empty());
    }
}

#[cfg(unix)]
#[test]
fn an_unsafe_link_keeps_the_archive() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let path = folder.at("in/links.tar");
    fs::create_dir(folder.at("made")).unwrap();
    folder.write("made/file", b"data");
    std::os::unix::fs::symlink("../../outside", folder.at("made/link")).unwrap();
    let made = std::process::Command::new("tar")
        .args(["-cf"])
        .arg(&path)
        .arg("-C")
        .arg(folder.at("made"))
        .args(["file", "link"])
        .status()
        .unwrap();
    assert!(made.success());
    let before = census(&folder.at("in"));
    let mut actions = extracted(&folder, &host, &trash_plan(), &open(&path));
    let report = run(&mut actions, &host);
    let (reason, detail) = kept(&report, &path);
    assert_eq!(reason, KeptReason::Incomplete);
    assert!(detail.contains("“link” was skipped"), "{detail}");
    assert_eq!(census(&folder.at("in")), before);
}

/// A TAR of a file and a link, each after a `._` file with `attributes`, as
/// the `tar` of macOS writes one.
#[cfg(unix)]
fn macos_tar(folder: &Folder, attributes: &[(&str, &[u8])]) -> PathBuf {
    let path = folder.at("in/macos.tar");
    let member = crate::archive::apple_double::build([0; 32], attributes, b"");
    for (name, data) in [
        ("made/._file", member.as_slice()),
        ("made/file", b"data"),
        ("made/._link", &member),
    ] {
        fs::create_dir_all(folder.at("made")).unwrap();
        folder.write(name, data);
    }
    std::os::unix::fs::symlink("file", folder.at("made/link")).unwrap();
    let made = std::process::Command::new("tar")
        // The tar of macOS would add its own members.
        .env("COPYFILE_DISABLE", "1")
        .arg("-cf")
        .arg(&path)
        .arg("-C")
        .arg(folder.at("made"))
        .args(["._file", "file", "._link", "link"])
        .status()
        .unwrap();
    assert!(made.success());
    path
}

/// The `tar` of macOS stores `com.apple.provenance` for every file and link.
/// The system sets it itself, so nothing is lost without it.
#[cfg(unix)]
#[test]
fn metadata_that_only_the_system_sets_is_not_required() {
    for attributes in [
        [("com.apple.provenance", b"\x01\x02".as_slice())].as_slice(),
        &[("com.apple.provenance", b"\x01"), ("com.apple.macl", b"m")],
    ] {
        let folder = Folder::new();
        let host = FakeHost::new(&folder);
        let path = macos_tar(&folder, attributes);
        let mut actions = extracted(&folder, &host, &trash_plan(), &open(&path));
        let report = run(&mut actions, &host);
        assert!(report.succeeded(), "{report:?}");
        assert!(!path.exists());
        assert_eq!(fs::read(folder.at("out/data/file")).unwrap(), b"data");
    }
}

/// An attribute of the user on a link has no place in the extraction.
#[cfg(unix)]
#[test]
fn metadata_of_the_user_is_required() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let path = macos_tar(
        &folder,
        &[("com.apple.provenance", b"\x01"), ("com.example.a", b"a")],
    );
    let mut actions = extracted(&folder, &host, &trash_plan(), &open(&path));
    let report = run(&mut actions, &host);
    let (reason, detail) = kept(&report, &path);
    assert_eq!(reason, KeptReason::Incomplete);
    assert!(detail.contains("was not applied"), "{detail}");
    assert!(path.exists());
}

#[test]
fn a_file_with_other_data_or_a_cut_end_is_refused_before() {
    for what in [
        "program before",
        "data after",
        "data after the stream",
        "no end",
    ] {
        let folder = Folder::new();
        let host = FakeHost::new(&folder);
        let sources = folder.inputs();
        let path = folder.at("in/data");
        let format = match what {
            "program before" => CreateFormat::Zip,
            "data after the stream" => CreateFormat::Tar(TarWriteOptions::default()),
            _ => CreateFormat::Tar(TarWriteOptions {
                compression: None,
                ..TarWriteOptions::default()
            }),
        };
        let options = CreateOptions {
            format,
            ..CreateOptions::default()
        };
        write_archive(&plan_inputs(&sources), &path, &options, None);
        let mut bytes = fs::read(&path).unwrap();
        match what {
            "program before" => {
                bytes.splice(0..0, b"MZ a program".iter().copied());
            }
            "data after" | "data after the stream" => {
                bytes.extend_from_slice(&[b'x'; 4096]);
            }
            _ => {
                let end = bytes.iter().rposition(|&byte| byte != 0).unwrap();
                bytes.truncate(end / 512 * 512 + 512);
            }
        }
        fs::write(&path, bytes).unwrap();
        let refused = PreparedPostActions::for_extraction(
            &trash_plan(),
            &open(&path),
            &folder.at("out/data"),
            &host,
        );
        let Err(error) = refused else {
            panic!("{what} was accepted");
        };
        let error = error.to_string();
        assert!(error.contains("cannot be moved after"), "{what}: {error}");
    }
}

/// The data archive as a byte split, or a RAR volume set, in `in`.
fn volumes(folder: &Folder, rar: bool) -> Vec<PathBuf> {
    if rar {
        let sources = folder.inputs();
        let options = CreateOptions {
            format: CreateFormat::Rar(RarWriteOptions {
                volume_size: Some(100_000),
                ..RarWriteOptions::default()
            }),
            ..CreateOptions::default()
        };
        let first = folder.at("in/data.part1.rar");
        let created = write_archive(&plan_inputs(&sources), &first, &options, None);
        fs::remove_dir_all(&sources[0]).unwrap();
        fs::remove_file(&sources[1]).unwrap();
        created.report.volumes
    } else {
        let whole = archive(folder);
        let split = split_file(
            &whole,
            &folder.at("in/data.zip"),
            100_000,
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        )
        .unwrap();
        fs::remove_file(whole).unwrap();
        split.written
    }
}

#[test]
fn every_volume_of_a_set_goes_or_none() {
    for rar in [false, true] {
        for what in ["all", "replaced", "gone", "refused", "refused unseen"] {
            let folder = Folder::new();
            let host = FakeHost::new(&folder);
            let files = volumes(&folder, rar);
            assert!(files.len() > 2, "{files:?}");
            let before = census(&folder.at("in"));
            // Opened from the last one; the order is still the set's.
            let snapshot = open(if rar {
                &files[0]
            } else {
                files.last().unwrap()
            });
            assert_eq!(snapshot.source_files(), files);
            let mut actions = extracted(&folder, &host, &trash_plan(), &snapshot);
            match what {
                "replaced" => replace(&files[1]),
                "gone" => fs::rename(&files[1], folder.at("trash/away")).unwrap(),
                "refused" => host.refuse_after.set(Some(2)),
                "refused unseen" => {
                    host.refuse_after.set(Some(2));
                    host.says_where.set(false);
                }
                _ => {}
            }
            let report = run(&mut actions, &host);
            let mut found = census(&folder.at("in"));
            match what {
                "all" => {
                    assert!(report.succeeded(), "{report:?}");
                    assert!(found.is_empty());
                    assert_eq!(census(&folder.at("trash")), before);
                }
                "gone" => {
                    assert_eq!(report.kept_sources().count(), files.len());
                    assert_eq!(found.len(), files.len() - 1);
                    assert_eq!(host.trashed.get(), 0);
                }
                "refused unseen" => {
                    // The system does not say where the first two are, so
                    // they stay in the Trash, and the report says so.
                    assert_eq!(report.kept_sources().count(), files.len() - 2);
                    found.extend(census(&folder.at("trash")));
                    assert_eq!(found, before);
                    host.refuse_after.set(None);
                    let report = retry(&mut actions, PostActionStep::Sources, &host);
                    assert!(report.succeeded(), "{report:?}");
                    assert_eq!(census(&folder.at("trash")), before);
                }
                _ => {
                    assert_eq!(report.kept_sources().count(), files.len(), "{what}");
                    assert_eq!(found, before, "{what}");
                    assert!(census(&folder.at("trash")).is_empty());
                }
            }
        }
    }
}

#[test]
fn an_archive_replaced_after_its_extraction_is_kept() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let path = archive(&folder);
    let mut actions = extracted(&folder, &host, &trash_plan(), &open(&path));
    replace(&path);
    let before = census(&folder.at("in"));
    let report = run(&mut actions, &host);
    assert_eq!(kept(&report, &path).0, KeptReason::Changed);
    assert_eq!(census(&folder.at("in")), before);
    assert_eq!(actions.retryable(), [PostActionStep::Sources]);
}

/// On FAT under Linux the archive has another inode number after the system
/// forgot it. It still goes to the Trash, and another file with its length
/// and time does not.
#[cfg(unix)]
#[test]
fn an_archive_that_got_another_identity_goes_unless_it_changed() {
    use crate::archive::stamp::Forgetting;
    let _volume = Forgetting::start();
    for change in [false, true] {
        let folder = Folder::new();
        let host = FakeHost::new(&folder);
        let path = archive(&folder);
        let mut actions = extracted(&folder, &host, &trash_plan(), &open(&path));
        if change {
            change_silently(&path);
        }
        let before = census(&folder.at("in"));
        Forgetting::forget();
        let report = run(&mut actions, &host);
        if change {
            assert_eq!(kept(&report, &path).0, KeptReason::Changed);
            assert_eq!(census(&folder.at("in")), before);
        } else {
            assert!(report.succeeded(), "{report:?}");
            assert_eq!(census(&folder.at("trash")), before);
        }
    }
}

/// The file at the archive's path is another one, or none, before the
/// extraction starts. What is extracted is not what would be moved.
#[test]
fn an_archive_gone_or_replaced_before_its_extraction_is_not_moved() {
    for (name, format) in every_format() {
        for gone in [true, false] {
            let folder = Folder::new();
            let host = FakeHost::new(&folder);
            let sources = inputs_of(&folder, &format);
            let path = folder.at("out").join(&name);
            let options = CreateOptions {
                format,
                ..CreateOptions::default()
            };
            write_archive(&plan_inputs(&sources), &path, &options, None);
            let snapshot = open(&path);
            if gone {
                fs::remove_file(&path).unwrap();
            } else {
                fs::write(&path, b"another file").unwrap();
                replace(&path);
            }
            let destination = folder.at("out/data");
            let prepared =
                PreparedPostActions::for_extraction(&trash_plan(), &snapshot, &destination, &host);
            let extraction = extract_archive_with(
                &snapshot,
                &ExtractionSelection::All,
                &destination,
                &ExtractionOptions::default(),
                &extraction_limits(),
                &CancellationToken::new(),
                &mut |_| {},
            );
            if let (Ok(prepared), Ok(extraction)) = (prepared, extraction) {
                let report = run(
                    &mut prepared.after_extraction(&snapshot, &extraction),
                    &host,
                );
                assert!(!report.succeeded(), "{name} gone: {gone}");
            }
            assert_eq!(host.trashed.get(), 0, "{name} gone: {gone}");
            assert_eq!(path.exists(), !gone);
        }
    }
}

/// The program that runs first, or anybody else, takes away or changes what
/// was extracted. The archive is the only whole copy then.
#[test]
fn an_archive_stays_when_what_was_extracted_is_gone_or_changed() {
    type Change = fn(&Path);
    let changes: [(&str, Change); 5] = [
        ("all gone", |out| fs::remove_dir_all(out).unwrap()),
        ("file gone", |out| {
            fs::remove_file(out.join("Project/notes.txt")).unwrap();
        }),
        ("folder gone", |out| {
            fs::remove_dir(out.join("Project/Empty Folder")).unwrap();
        }),
        ("shorter", |out| {
            fs::write(out.join("Project/big.bin"), b"cut").unwrap();
        }),
        ("a folder now", |out| {
            let file = out.join("letter.txt");
            fs::remove_file(&file).unwrap();
            fs::create_dir(&file).unwrap();
        }),
    ];
    for (what, change) in changes {
        let folder = Folder::new();
        let host = FakeHost::new(&folder);
        let path = archive(&folder);
        let before = census(&folder.at("in"));
        let mut actions = extracted(&folder, &host, &trash_plan(), &open(&path));
        // As a program that runs before, or between a refusal and a retry.
        host.refuse_after.set(Some(0));
        let report = run(&mut actions, &host);
        assert_eq!(kept(&report, &path).0, KeptReason::Refused);
        host.refuse_after.set(None);
        change(&folder.at("out/data"));
        let report = retry(&mut actions, PostActionStep::Sources, &host);
        let (reason, detail) = kept(&report, &path);
        assert_eq!(reason, KeptReason::NotVerified, "{what}: {detail}");
        assert_eq!(census(&folder.at("in")), before, "{what}");
        assert_eq!(host.trashed.get(), 0, "{what}");
    }
}

/// New names the extraction chose are the ones that are looked at.
#[test]
fn a_renamed_output_is_looked_at_under_its_new_name() {
    for gone in [false, true] {
        let folder = Folder::new();
        let host = FakeHost::new(&folder);
        let path = archive(&folder);
        let snapshot = open(&path);
        let destination = folder.at("out/data");
        folder.write("out/data/letter.txt", b"an older letter");
        let options = ExtractionOptions {
            placement: Placement::ExistingDirectory,
            files: ConflictChoice::KeepBoth,
            ..ExtractionOptions::default()
        };
        let plan = trash_plan();
        let prepared =
            PreparedPostActions::for_extraction(&plan, &snapshot, &destination, &host).unwrap();
        let extraction = extract(
            &snapshot,
            &ExtractionSelection::All,
            &destination,
            &options,
            &CancellationToken::new(),
        );
        let mut actions = prepared.after_extraction(&snapshot, &extraction);
        // The older file is not of the archive, and its end means nothing.
        fs::remove_file(destination.join("letter.txt")).unwrap();
        if gone {
            fs::remove_file(destination.join(&extraction.kept_both[0].written)).unwrap();
        }
        let report = run(&mut actions, &host);
        assert_eq!(report.succeeded(), !gone, "{report:?}");
        assert_eq!(path.exists(), gone);
    }
}

#[test]
fn shared_installer_media_is_protected_but_never_moved_or_trashed() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let installer = folder.write(
        "in/sample.msi",
        include_bytes!("../../../../../../tests/fixtures/compound/external.msi"),
    );
    let cab = folder.write(
        "in/notes.cab",
        include_bytes!("../../../../../../tests/fixtures/compound/notes.cab"),
    );
    let snapshot = open(&installer);
    assert_eq!(snapshot.source_files(), [installer.clone(), cab.clone()]);
    let destination = folder.at("out/data");
    for plan in [trash_plan(), move_plan(&folder.at("out"))] {
        let result = PreparedPostActions::for_extraction(&plan, &snapshot, &destination, &host);
        let reason = result.map(drop).unwrap_err().to_string();
        assert!(reason.contains("shared"), "{reason}");
    }
    assert!(installer.exists() && cab.exists());
}

#[cfg(unix)]
#[test]
fn an_archive_opened_through_a_link_is_not_moved() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let path = archive(&folder);
    let link = folder.at("link.zip");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    let refused = PreparedPostActions::for_extraction(
        &trash_plan(),
        &open(&link),
        &folder.at("out/data"),
        &host,
    );
    let error = refused.map(drop).unwrap_err().to_string();
    assert!(error.contains("is a link"), "{error}");
}

#[test]
fn view_exports_cannot_move_or_trash_the_program_or_object() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let path = folder.write(
        "in/sample.dll",
        include_bytes!("../../../../../../tests/fixtures/object-views/library64.bin"),
    );
    let doc = open(&path);
    let destination = folder.at("out/exported");
    PreparedPostActions::for_extraction(&PostActionPlan::default(), &doc, &destination, &host)
        .unwrap();
    for plan in [move_plan(&folder.at("out")), trash_plan()] {
        let Err(error) = PreparedPostActions::for_extraction(&plan, &doc, &destination, &host)
        else {
            panic!("extracting the program's resources would remove the original")
        };
        assert!(
            error.to_string().contains("cannot be moved after"),
            "{error}"
        );
    }
}
