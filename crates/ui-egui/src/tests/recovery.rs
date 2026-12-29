//! Archive > Rebuild Volumes and Archive > Repair Archive, and the same steps in
//! the alert about a RAR that did not open (#83): the work runs on the
//! worker, every answer is a native alert, a file is never replaced, and
//! the files read stay as they were.

use super::open_failure::{Shown, recovery_sets};
use super::*;
use crate::open_failure::{FailureAction, Pending};
use crate::recovery::RecoveryAction;

fn left_in(folder: &Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (
                entry.file_name().to_string_lossy().into_owned(),
                fs::read(entry.path()).unwrap_or_default(),
            )
        })
        .collect();
    files.sort();
    files
}

/// The twelve files of the rev3 and rev5 sets in a new folder `set`.
fn set_folder(fixture: &Fixture) -> PathBuf {
    let folder = fixture.directory.join("set");
    fs::create_dir(&folder).unwrap();
    recovery_sets(&folder);
    folder
}

fn workspace_with_desktop() -> (ArchiveWorkspace, Arc<Shown>) {
    let mut workspace = ArchiveWorkspace::default();
    let shown = Arc::new(Shown::default());
    workspace.set_desktop(shown.clone());
    (workspace, shown)
}

fn recovery_alert(workspace: &ArchiveWorkspace) -> NativeAlert {
    workspace
        .recovery_alert()
        .unwrap_or_else(|| panic!("a recovery alert; status: {}", workspace.status))
}

fn action_labels(alert: &NativeAlert) -> Vec<String> {
    alert
        .actions
        .iter()
        .map(|action| action.label.to_string())
        .collect()
}

fn archive_item(workspace: &ArchiveWorkspace, title: &str) -> (bool, WorkspaceCommand) {
    workspace
        .desktop_menus()
        .into_iter()
        .find_map(|menu| match menu {
            MenuEntry::Submenu { title, entries, .. } if title == "Archive" => Some(entries),
            _ => None,
        })
        .expect("Archive menu")
        .into_iter()
        .find_map(|item| match item {
            MenuEntry::Item {
                title: label,
                enabled,
                command: MenuCommand::Workspace(command),
                ..
            } if label == title => Some((enabled, command)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing Archive menu item: {title}"))
}

#[test]
fn the_archive_menu_offers_repair_and_rebuild_only_where_recovery_data_can_help() {
    let fixture = Fixture::new(b"entry.txt");
    let folder = set_folder(&fixture);
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let state = workspace.toolbar_state();
    assert!(
        !state.can_repair && !state.can_rebuild_volumes,
        "a ZIP has no recovery data"
    );
    assert_eq!(
        archive_item(
            &workspace,
            &crate::new_archive::platform_case("Repair Archive…")
        ),
        (false, WorkspaceCommand::RepairArchive)
    );

    // A RAR without a recovery record that is not a volume set has
    // nothing either step could use.
    let plain = fixture.directory.join("plain.rar");
    fs::write(
        &plain,
        include_bytes!("../../../../tests/fixtures/rars/rar50/multifile.rar"),
    )
    .unwrap();
    workspace.open(plain, &context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_some(), "{:?}", workspace.error);
    let state = workspace.toolbar_state();
    assert!(!state.can_repair && !state.can_rebuild_volumes);
    let document = workspace.document.as_ref().unwrap();
    assert!(
        !document
            .snapshot
            .capabilities()
            .supports(arcforge_core::archive::ArchiveCapability::Repair)
    );

    // A recovery record repairs; one archive has no volumes to rebuild.
    let (with_record, _, _) = damaged_rar(&fixture);
    workspace.open(with_record, &context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_some(), "{:?}", workspace.error);
    let state = workspace.toolbar_state();
    assert!(state.can_repair && !state.can_rebuild_volumes);

    // A set with recovery volumes and no recovery record rebuilds only.
    workspace.open(folder.join("rev5.part1.rar"), &context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_some(), "{:?}", workspace.error);
    let state = workspace.toolbar_state();
    assert!(!state.can_repair && state.can_rebuild_volumes);
    assert_eq!(
        archive_item(
            &workspace,
            &crate::new_archive::platform_case("Repair Archive…")
        ),
        (false, WorkspaceCommand::RepairArchive)
    );
    assert_eq!(
        archive_item(
            &workspace,
            &crate::new_archive::platform_case("Rebuild Volumes…")
        ),
        (true, WorkspaceCommand::RebuildVolumes)
    );

    // An intact set has nothing to rebuild, and the check says so.
    let before = left_in(&folder);
    workspace.dispatch_command(WorkspaceCommand::RebuildVolumes, &context);
    assert!(
        !workspace.toolbar_state().can_rebuild_volumes,
        "one at a time"
    );
    assert!(workspace.toolbar_state().can_cancel);
    assert!(
        workspace
            .status
            .starts_with("Checking the volumes of “rev5.part1.rar”")
    );
    finish_job(&mut workspace);
    let alert = recovery_alert(&workspace);
    assert_eq!(
        alert.question,
        "Nothing in the set of “rev5.part1.rar” needs rebuilding."
    );
    assert_eq!(
        alert.detail,
        "All 4 volumes are intact; 2 of 2 recovery volumes usable."
    );
    assert_eq!(alert.dismiss, Dismiss::Ok);
    assert!(alert.actions.is_empty());
    assert!(
        !workspace.toolbar_state().can_rebuild_volumes,
        "the alert is answered first"
    );
    workspace.answer_recovery_alert(NativeAlertAnswer::Cancel, &context);
    assert!(workspace.toolbar_state().can_rebuild_volumes);
    assert_eq!(left_in(&folder), before, "a check writes nothing");
}

/// A set missing a volume asks for it, and Rebuild Volumes… in that alert
/// checks the set, asks, rebuilds the volume beside the set exactly as it
/// was, and opens the set: for RAR 5 and RAR 3 recovery volumes.
#[test]
fn a_missing_volume_is_rebuilt_beside_the_set_from_the_failed_open() {
    for set in ["rev5", "rev3"] {
        let fixture = Fixture::new(b"entry.txt");
        let folder = set_folder(&fixture);
        let context = egui::Context::default();
        let (mut workspace, _) = workspace_with_desktop();
        let second = folder.join(format!("{set}.part2.rar"));
        let original = fs::read(&second).unwrap();
        fs::remove_file(&second).unwrap();
        let first = folder.join(format!("{set}.part1.rar"));
        workspace.open(first.clone(), &context);
        finish_job(&mut workspace);
        let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
            panic!("the missing volume is reported: {}", workspace.status);
        };
        assert!(
            failed
                .actions(true, false)
                .contains(&FailureAction::RebuildVolumes),
            "{set}"
        );
        workspace.answer_open_failure(&failed, Some(FailureAction::RebuildVolumes), &context);
        finish_job(&mut workspace);

        let alert = recovery_alert(&workspace);
        assert_eq!(
            alert.question,
            format!("Rebuild the missing volume of “{set}.part1.rar”?")
        );
        assert!(
            alert
                .detail
                .starts_with(&format!("Missing: “{set}.part2.rar”.")),
            "{}",
            alert.detail
        );
        assert_eq!(alert.dismiss, Dismiss::Cancel);
        assert_eq!(alert.default_action(), Some(0), "Rebuild is the default");
        let into = if cfg!(windows) {
            "Rebuild into folder…"
        } else {
            "Rebuild into Folder…"
        };
        assert_eq!(action_labels(&alert), ["Rebuild", into]);
        assert!(!second.exists(), "nothing is written before the answer");

        workspace.answer_recovery_alert(NativeAlertAnswer::Action(0), &context);
        assert!(workspace.status.starts_with("Rebuilding the volumes of"));
        finish_job(&mut workspace);
        let alert = recovery_alert(&workspace);
        assert_eq!(
            alert.question,
            format!("Rebuilt 1 volume of “{set}.part1.rar”.")
        );
        assert!(
            alert
                .detail
                .contains(&format!("wrote “{set}.part2.rar” into “set”")),
            "{}",
            alert.detail
        );
        let open = if cfg!(windows) {
            "Open archive"
        } else {
            "Open Archive"
        };
        assert_eq!(action_labels(&alert), [open, FailureAction::Reveal.label()]);
        assert_eq!(alert.dismiss, Dismiss::Ok);
        assert_eq!(fs::read(&second).unwrap(), original, "{set}");

        // Open Archive opens the set from its first volume.
        assert_eq!(
            workspace.recovery_actions()[0],
            RecoveryAction::Open {
                path: first.clone(),
                sidecars: Vec::new()
            }
        );
        workspace.answer_recovery_alert(NativeAlertAnswer::Action(0), &context);
        finish_job(&mut workspace);
        let document = workspace.document.as_ref().expect("the set opens");
        assert_eq!(document.snapshot.path(), first);
    }
}

/// A damaged volume stays in the set's folder, so it is rebuilt only into
/// another folder; the set's own folder is refused with the reason, and
/// the set's files are unchanged. Open Archive opens the set with the
/// rebuilt volume in place of the damaged one, and it tests intact.
#[test]
fn a_damaged_volume_is_rebuilt_into_another_folder_only() {
    let fixture = Fixture::new(b"entry.txt");
    let folder = set_folder(&fixture);
    let elsewhere = fixture.directory.join("rebuilt");
    fs::create_dir(&elsewhere).unwrap();
    let third = folder.join("rev5.part3.rar");
    let original = fs::read(&third).unwrap();
    let mut damaged = original.clone();
    let middle = damaged.len() / 2;
    damaged[middle] ^= 0x55;
    fs::write(&third, &damaged).unwrap();
    let before = left_in(&folder);
    let context = egui::Context::default();
    let (mut workspace, _) = workspace_with_desktop();

    // On Mac, the previous document keeps its own inputs while the
    // replacement waits for the rebuilt volume from the other folder.
    #[cfg(target_os = "macos")]
    {
        workspace.open(fixture.path.clone(), &context);
        finish_job(&mut workspace);
        assert!(workspace.document.is_some());
    }
    // From the recovery volume, which does not open.
    workspace.open(folder.join("rev5.part1.rev"), &context);
    finish_job(&mut workspace);
    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        panic!("the recovery volume is reported");
    };
    workspace.answer_open_failure(&failed, Some(FailureAction::RebuildVolumes), &context);
    finish_job(&mut workspace);
    let alert = recovery_alert(&workspace);
    assert_eq!(
        alert.question,
        "Rebuild the damaged volume of “rev5.part1.rar”?"
    );
    assert!(
        alert.detail.starts_with("Damaged: “rev5.part3.rar”."),
        "{}",
        alert.detail
    );
    assert!(alert.detail.contains("never replaces a file"));
    assert_eq!(alert.actions.len(), 1, "only another folder");
    assert_eq!(
        workspace.recovery_actions(),
        [RecoveryAction::RebuildIntoFolder {
            path: folder.join("rev5.part1.rev")
        }]
    );

    // The set's own folder is refused, and says why.
    workspace.answer_recovery_alert(NativeAlertAnswer::Action(0), &context);
    assert_eq!(
        workspace.native_picker_request.take(),
        Some(NativePickerPurpose::RebuildFolder)
    );
    workspace.rebuild_folder_chosen(Some(folder.clone()), &context);
    finish_job(&mut workspace);
    let alert = recovery_alert(&workspace);
    assert_eq!(
        alert.question,
        "The volumes of “rev5.part1.rev” were not rebuilt."
    );
    assert!(
        alert
            .detail
            .starts_with("“rev5.part3.rar” is already in “set”. ArcForge never replaces a file"),
        "{}",
        alert.detail
    );
    assert_eq!(alert.kind, AlertKind::Error);
    assert_eq!(left_in(&folder), before, "the set is unchanged");

    // Rebuild into Folder… again, into another folder.
    workspace.answer_recovery_alert(NativeAlertAnswer::Action(0), &context);
    assert_eq!(
        workspace.native_picker_request.take(),
        Some(NativePickerPurpose::RebuildFolder)
    );
    workspace.rebuild_folder_chosen(Some(elsewhere.clone()), &context);
    finish_job(&mut workspace);
    let alert = recovery_alert(&workspace);
    assert_eq!(alert.question, "Rebuilt 1 volume of “rev5.part1.rar”.");
    assert!(
        alert
            .detail
            .contains("The damaged volume in “set” was not replaced"),
        "{}",
        alert.detail
    );
    assert_eq!(
        fs::read(elsewhere.join("rev5.part3.rar")).unwrap(),
        original
    );
    assert_eq!(left_in(&folder), before, "the set is unchanged");

    // Open Archive uses the rebuilt volume in place of the damaged one;
    // Show in Finder shows the rebuilt volume.
    assert_eq!(
        workspace.recovery_actions(),
        [
            RecoveryAction::Open {
                path: folder.join("rev5.part1.rar"),
                sidecars: vec![("rev5.part3.rar".into(), elsewhere.join("rev5.part3.rar"))],
            },
            RecoveryAction::Reveal(elsewhere.join("rev5.part3.rar")),
        ]
    );
    workspace.answer_recovery_alert(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_some(), "{:?}", workspace.error);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    assert!(
        workspace.status.contains("intact"),
        "the rebuilt volume was used: {}",
        workspace.status
    );
    assert!(
        !workspace.status.contains("damaged"),
        "{}",
        workspace.status
    );
    assert_eq!(left_in(&folder), before);
}

/// Cancel stops a rebuild before anything appears: no volume and no stage
/// is left in the folder.
#[test]
fn a_canceled_rebuild_leaves_nothing_behind() {
    let fixture = Fixture::new(b"entry.txt");
    let folder = set_folder(&fixture);
    fs::remove_file(folder.join("rev5.part2.rar")).unwrap();
    let before = left_in(&folder);
    let context = egui::Context::default();
    let (mut workspace, _) = workspace_with_desktop();
    workspace.start_rebuild(folder.join("rev5.part1.rev"), &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.recovery_actions()[0],
        RecoveryAction::Rebuild {
            path: folder.join("rev5.part1.rev"),
            folder: folder.clone()
        }
    );

    let (worker, requests, replies) = Worker::test_channels();
    workspace.worker = Some(worker);
    workspace.answer_recovery_alert(NativeAlertAnswer::Action(0), &context);
    let request = requests.try_recv().expect("the rebuild request");
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    assert!(request.cancel.is_cancelled());
    assert!(
        !workspace.toolbar_state().can_cancel,
        "cancellation was requested"
    );
    assert!(workspace.status.starts_with("Cancellation requested"));
    let Task::Recovery(task) = &request.task else {
        panic!("a recovery task");
    };
    // The task itself sees the cancellation.
    let result = task
        .execute(
            &request.cancel,
            &(Arc::new(|_| {}) as crate::jobs::ReportProgress),
        )
        .map(Completed::Recovery);
    assert!(matches!(result, Err(ArchiveError::Cancelled)));
    replies
        .send(Reply {
            ticket: request.ticket,
            result,
        })
        .unwrap();
    workspace.poll();
    assert_eq!(
        workspace.status,
        "The rebuild was canceled; nothing was written."
    );
    assert!(workspace.recovery_alert().is_none());
    assert_eq!(left_in(&folder), before);
    assert!(workspace.workspace_idle());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_rebuild_requires_another_review_when_the_checked_volume_set_changes() {
    for choose_folder in [false, true] {
        let fixture = Fixture::new(b"entry.txt");
        let folder = set_folder(&fixture);
        let destination = fixture.directory.join("rebuilt");
        fs::create_dir(&destination).unwrap();
        fs::remove_file(folder.join("rev5.part2.rar")).unwrap();
        let context = egui::Context::default();
        let (mut workspace, _) = workspace_with_desktop();
        workspace.start_rebuild(folder.join("rev5.part1.rar"), &context);
        finish_job(&mut workspace);
        assert!(recovery_alert(&workspace).detail.contains("rev5.part2.rar"));
        if choose_folder {
            workspace.answer_recovery_alert(NativeAlertAnswer::Action(1), &context);
            assert_eq!(
                workspace.native_picker_request.take(),
                Some(NativePickerPurpose::RebuildFolder)
            );
        }
        fs::remove_file(folder.join("rev5.part3.rar")).unwrap();
        let before = left_in(&folder);
        if choose_folder {
            workspace.rebuild_folder_chosen(Some(destination.clone()), &context);
        } else {
            workspace.answer_recovery_alert(NativeAlertAnswer::Action(0), &context);
        }
        finish_job(&mut workspace);
        assert_eq!(left_in(&folder).len(), before.len());
        assert_eq!(left_in(&folder), before);
        assert!(left_in(&destination).is_empty());
        let revised = recovery_alert(&workspace);
        assert!(
            revised.question.contains("2 missing volumes"),
            "{}",
            revised.question
        );
        assert!(revised.detail.contains("changed"));
        assert!(revised.detail.contains("rev5.part3.rar"));
        assert_eq!(
            revised.default_action(),
            None,
            "a changed set needs explicit consent"
        );
        workspace.answer_recovery_alert(NativeAlertAnswer::Action(0), &context);
        finish_job(&mut workspace);
        assert!(folder.join("rev5.part2.rar").exists());
        assert!(folder.join("rev5.part3.rar").exists());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_rebuild_requires_another_review_when_a_part_was_replaced_in_kind() {
    let fixture = Fixture::new(b"entry.txt");
    let folder = set_folder(&fixture);
    fs::remove_file(folder.join("rev5.part2.rar")).unwrap();
    let context = egui::Context::default();
    let (mut workspace, _) = workspace_with_desktop();
    workspace.start_rebuild(folder.join("rev5.part1.rar"), &context);
    finish_job(&mut workspace);
    let active = folder.join("rev5.part3.rar");
    let other = fixture.directory.join("different.rar");
    fs::copy(&active, &other).unwrap();
    fs::rename(&other, active).unwrap();
    workspace.answer_recovery_alert(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert!(!folder.join("rev5.part2.rar").exists());
    assert!(recovery_alert(&workspace).detail.contains("changed"));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_repair_refuses_a_replacement_while_the_destination_sheet_is_open() {
    let fixture = Fixture::new(b"entry.txt");
    let (path, original, _) = damaged_rar(&fixture);
    let context = egui::Context::default();
    let (mut workspace, _) = workspace_with_desktop();
    workspace.open(path.clone(), &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::RepairArchive, &context);
    assert_eq!(
        workspace.native_picker_request.take(),
        Some(NativePickerPurpose::RepairDestination)
    );
    let other = fixture.directory.join("incoming.rar");
    fs::write(&other, original).unwrap();
    fs::rename(&other, &path).unwrap();
    let before = left_in(&fixture.directory);
    let destination = fixture.directory.join("Notes repaired.rar");
    workspace.repair_destination_chosen(Some(destination.clone()), &context);
    finish_job(&mut workspace);
    assert!(!destination.exists());
    assert_eq!(left_in(&fixture.directory), before);
    assert!(recovery_alert(&workspace).detail.contains("changed"));
}

/// RAR 3.00 wrote one compressed file and a recovery record; its packed
/// data runs from byte 67 to byte 9819, so byte 5000 is in it.
fn damaged_rar(fixture: &Fixture) -> (PathBuf, Vec<u8>, Vec<u8>) {
    let original =
        include_bytes!("../../../../tests/fixtures/rars/rar15_40/rar300/with_recovery_rar300.rar");
    let path = fixture.directory.join("Notes.rar");
    let mut damaged = original.to_vec();
    damaged[5_000] ^= 0x55;
    fs::write(&path, &damaged).unwrap();
    (path, original.to_vec(), damaged)
}

#[cfg(target_os = "macos")]
#[test]
fn macos_repair_sheet_names_the_new_copy_and_explains_verification_before_writing() {
    let fixture = Fixture::new(b"entry.txt");
    let (path, _, _) = damaged_rar(&fixture);
    let FilePickerMode::SaveCopy {
        name,
        prompt,
        message,
    } = crate::recovery::repair_destination_mode(&path)
    else {
        panic!("expected a verified copy sheet");
    };
    assert_eq!(name, "Notes repaired.rar");
    assert_eq!(prompt, "Repair Copy");
    assert!(message.contains("verify the repaired copy"));
    assert!(message.contains("original will stay unchanged"));
}

/// Archive > Repair Archive asks for the copy's name in the save panel, next
/// to the archive, writes the repaired copy byte for byte as RAR wrote the
/// archive, says what it did and opens it; the damaged archive stays.
#[test]
fn repair_writes_a_repaired_copy_and_opens_it() {
    let fixture = Fixture::new(b"entry.txt");
    let (path, original, damaged) = damaged_rar(&fixture);
    let context = egui::Context::default();
    let (mut workspace, shown) = workspace_with_desktop();
    workspace.open(path.clone(), &context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_some(), "{:?}", workspace.error);

    workspace.dispatch_command(WorkspaceCommand::RepairArchive, &context);
    assert_eq!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::RepairDestination)
    );
    let (title, folder) = workspace.recovery_panel(&NativePickerPurpose::RepairDestination);
    assert_eq!(title, "Save Repaired Copy of “Notes.rar”");
    assert_eq!(folder.as_deref(), Some(fixture.directory.as_path()));
    assert_eq!(crate::recovery::repaired_name(&path), "Notes repaired.rar");
    workspace.native_picker_request = None;

    let copy = fixture.directory.join("Notes repaired.rar");
    workspace.repair_destination_chosen(Some(copy.clone()), &context);
    assert!(workspace.status.starts_with("Repairing “Notes.rar”"));
    assert!(!workspace.toolbar_state().can_repair, "one at a time");
    finish_job(&mut workspace);
    let alert = recovery_alert(&workspace);
    assert_eq!(alert.question, "Repaired “Notes.rar”.");
    assert!(
        alert.detail.starts_with("Repaired damaged data"),
        "{}",
        alert.detail
    );
    assert!(
        alert
            .detail
            .contains("The copy is “Notes repaired.rar” in “"),
        "{}",
        alert.detail
    );
    assert!(alert.detail.ends_with("“Notes.rar” was not changed."));
    let open = if cfg!(windows) {
        "Open repaired archive"
    } else {
        "Open Repaired Archive"
    };
    assert_eq!(action_labels(&alert), [open, FailureAction::Reveal.label()]);
    assert_eq!(fs::read(&copy).unwrap(), original);
    assert_eq!(fs::read(&path).unwrap(), damaged);

    // Show in Finder shows the copy.
    workspace.answer_recovery_alert(NativeAlertAnswer::Action(1), &context);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while shown.0.lock().unwrap().is_empty() {
        assert!(std::time::Instant::now() < deadline, "nothing was shown");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(*shown.0.lock().unwrap(), std::slice::from_ref(&copy));

    // The same name again is refused: a file is never replaced.
    workspace.dispatch_command(WorkspaceCommand::RepairArchive, &context);
    workspace.native_picker_request = None;
    workspace.repair_destination_chosen(Some(copy.clone()), &context);
    finish_job(&mut workspace);
    let alert = recovery_alert(&workspace);
    assert_eq!(alert.question, "“Notes.rar” was not repaired.");
    assert!(
        alert
            .detail
            .starts_with("A file named “Notes repaired.rar” is already there, and ArcForge never replaces a file."),
        "{}",
        alert.detail
    );
    assert_eq!(fs::read(&copy).unwrap(), original);
    assert_eq!(fs::read(&path).unwrap(), damaged);
    workspace.answer_recovery_alert(NativeAlertAnswer::Cancel, &context);

    // Another name, and Open Repaired Archive opens that copy.
    let second = fixture.directory.join("Notes repaired 2.rar");
    workspace.dispatch_command(WorkspaceCommand::RepairArchive, &context);
    workspace.native_picker_request = None;
    workspace.repair_destination_chosen(Some(second.clone()), &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.recovery_actions()[0],
        RecoveryAction::OpenRepaired(second.clone())
    );
    workspace.answer_recovery_alert(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace
            .document
            .as_ref()
            .map(|document| document.snapshot.path()),
        Some(second.as_path())
    );
    assert_eq!(fs::read(&second).unwrap(), original);
}

/// Cancel leaves no copy and no stage; a RAR without a recovery record is
/// refused with that reason; a canceled panel writes nothing.
#[test]
fn a_canceled_or_refused_repair_writes_nothing() {
    let fixture = Fixture::new(b"entry.txt");
    let (path, _, damaged) = damaged_rar(&fixture);
    let context = egui::Context::default();
    let (mut workspace, _) = workspace_with_desktop();
    let before = left_in(&fixture.directory);

    workspace.start_repair(path.clone());
    workspace.native_picker_request = None;
    workspace.repair_destination_chosen(None, &context);
    assert_eq!(
        workspace.status,
        "“Notes.rar” was not repaired: no name was chosen for the copy."
    );
    assert!(workspace.current.is_none());

    let (worker, requests, replies) = Worker::test_channels();
    workspace.worker = Some(worker);
    workspace.start_repair(path.clone());
    workspace.native_picker_request = None;
    workspace.repair_destination_chosen(Some(fixture.directory.join("Copy.rar")), &context);
    let request = requests.try_recv().expect("the repair request");
    workspace.cancel();
    assert!(request.cancel.is_cancelled());
    let Task::Recovery(task) = &request.task else {
        panic!("a recovery task");
    };
    let result = task
        .execute(
            &request.cancel,
            &(Arc::new(|_| {}) as crate::jobs::ReportProgress),
        )
        .map(Completed::Recovery);
    assert!(matches!(result, Err(ArchiveError::Cancelled)));
    replies
        .send(Reply {
            ticket: request.ticket,
            result,
        })
        .unwrap();
    workspace.poll();
    assert_eq!(
        workspace.status,
        "The repair was canceled; nothing was written."
    );
    assert_eq!(left_in(&fixture.directory), before);
    workspace.worker = None;

    // A RAR without a recovery record has nothing to repair from.
    let plain = fixture.directory.join("Plain.rar");
    fs::write(
        &plain,
        include_bytes!(
            "../../../../tests/fixtures/rars/rar15_40/rar300/compressed_text_rar300.rar"
        ),
    )
    .unwrap();
    workspace.start_repair(plain.clone());
    workspace.native_picker_request = None;
    workspace
        .repair_destination_chosen(Some(fixture.directory.join("Plain repaired.rar")), &context);
    finish_job(&mut workspace);
    let alert = recovery_alert(&workspace);
    assert_eq!(alert.question, "“Plain.rar” was not repaired.");
    assert!(alert.detail.contains("recovery record"), "{}", alert.detail);
    assert!(alert.detail.ends_with("Nothing was written."));
    assert!(!fixture.directory.join("Plain repaired.rar").exists());
    assert_eq!(fs::read(&path).unwrap(), damaged);
}

/// A RAR whose headers are damaged so that it does not open offers
/// Repair…, which asks for the copy's name in the save panel.
#[test]
fn a_rar_that_does_not_open_as_damaged_offers_repair() {
    let fixture = Fixture::new(b"entry.txt");
    let original =
        include_bytes!("../../../../tests/fixtures/rars/rar15_40/rar300/with_recovery_rar300.rar");
    let path = fixture.directory.join("Broken.rar");
    let mut broken = original.to_vec();
    // The main header's CRC.
    broken[7] ^= 0xff;
    fs::write(&path, &broken).unwrap();
    let context = egui::Context::default();
    let (mut workspace, _) = workspace_with_desktop();
    workspace.open(path.clone(), &context);
    finish_job(&mut workspace);
    let alert = workspace.open_failure_alert().expect("an alert");
    assert_eq!(alert.question, "“Broken.rar” is damaged.");
    assert!(
        alert.detail.contains("Repair… writes a repaired copy"),
        "{}",
        alert.detail
    );
    assert_eq!(
        action_labels(&alert)[0],
        FailureAction::Repair.label(),
        "{:?}",
        alert.actions
    );
    let Some(Pending::Ask(failed)) = workspace.open_failure.take() else {
        panic!("the failure is asked about");
    };
    workspace.answer_open_failure(&failed, Some(FailureAction::Repair), &context);
    assert_eq!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::RepairDestination)
    );
    assert_eq!(
        workspace
            .recovery_panel(&NativePickerPurpose::RepairDestination)
            .1
            .as_deref(),
        Some(fixture.directory.as_path())
    );
    assert_eq!(fs::read(&path).unwrap(), broken);
}
