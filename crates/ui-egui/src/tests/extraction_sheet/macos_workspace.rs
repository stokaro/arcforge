//! Run the opening review of #1203 against the same ZIP as the packaged Mac.
//! Each case owns a fresh directory. Python checks the resulting files
//! independently of the Rust reader that planned and performed the work.

use super::*;
use std::process::Command;

fn check(root: &std::path::Path, state: &str) {
    let output = Command::new("python3")
        .args([
            "-B",
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../scripts/macos_workspace.py"
            ),
            state,
        ])
        .arg(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{state}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn field_notes(context: &egui::Context) -> (Fixture, PathBuf, ArchiveWorkspace) {
    let mut fixture = Fixture::new(b"unused.txt");
    let root = fixture.directory.join("examples");
    check(&root, "prepare");
    fixture.path = root.join("Field notes.zip");
    let mut workspace = opened_workspace(&fixture, context);
    workspace.set_view(ViewMode::Outline, context);
    finish_job(&mut workspace);
    workspace.toggle_folder("Illustrations/".into(), context);
    finish_job(&mut workspace);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, context);
    finish_job(&mut workspace);
    assert!(workspace.preview.as_ref().unwrap().image.is_some());
    (fixture, root, workspace)
}

fn review_illustrations(
    workspace: &mut ArchiveWorkspace,
    out: &std::path::Path,
    context: &egui::Context,
) {
    workspace.select_row_key(&RowKey::Entry(2), egui::Modifiers::SHIFT, context);
    finish_job(workspace);
    assert_eq!(workspace.selected_entries, BTreeSet::from([0, 1, 2]));
    workspace.set_native_extraction_progress_attached(true);
    workspace.set_native_extraction_conflicts_attached(true);
    workspace.review_extraction_parent(ExtractionScope::Selected, out.to_path_buf(), false);
    extract(workspace, context);
    let list = conflicts(workspace);
    assert_eq!(list.rows.len(), 2);
    for row in 0..2 {
        let choice = match list.item(row).path.as_str() {
            "Illustrations/Alpine lake.png" => ConflictChoice::KeepBoth,
            "Illustrations/Blue hour.png" => ConflictChoice::KeepNewer,
            path => panic!("Unexpected conflict {path}"),
        };
        list.set(row, choice);
    }
}

#[test]
fn macos_field_notes_background_decision_preserves_the_foreground_document() {
    use arcforge_core::jobs::JobState;
    for cancel in [true, false] {
        let context = egui::Context::default();
        let (_fixture, root, mut workspace) = field_notes(&context);
        let out = root.join("Projects");
        review_illustrations(&mut workspace, &out, &context);
        check(&root, "before");
        let jobs = hold_jobs(&mut workspace);
        workspace.apply_conflict_step(ConflictStep::Extract, &context);
        let write = jobs.try_recv().unwrap();
        let id = jobs.job(write.ticket);
        let serial = workspace.native_extraction_progress().unwrap().serial;
        workspace.background_native_extraction_progress(serial, &context);
        fs::create_dir(out.join("Illustrations/First light.png")).unwrap();
        jobs.run(&write, &context);
        workspace.poll();
        assert_eq!(
            workspace.operations.state(id),
            Some(JobState::WaitingForInput)
        );
        let other = root.join("Delivery.zip");
        workspace.open(other.clone(), &context);
        finish_job(&mut workspace);
        // Delivery has a different physical record with the same numeric ID.
        workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
        finish_job(&mut workspace);
        let foreground = workspace.document.clone().unwrap();
        assert_eq!(foreground.snapshot.path(), other);
        assert_eq!(workspace.selected, Some(0));
        if cancel {
            workspace.cancel_operation(id);
            workspace.poll();
            check(&root, "canceled");
        } else {
            workspace.review_background_extraction(id, &context);
            let recheck = jobs.try_recv().unwrap();
            assert_eq!(jobs.job(recheck.ticket), id);
            jobs.run(&recheck, &context);
            workspace.poll();
            let review = workspace.native_extraction_conflicts().unwrap();
            assert_eq!(review.rows.count, 1);
            assert_eq!(
                review.rows.row(0).unwrap().path,
                "Illustrations/First light.png"
            );
            for action in [
                ExtractionConflictAction::Choose {
                    row: 0,
                    choice: ConflictChoice::KeepBoth,
                },
                ExtractionConflictAction::Continue,
            ] {
                workspace.answer_native_extraction_conflict(review.rows.serial, action, &context);
            }
            let resumed = jobs.try_recv().unwrap();
            assert_eq!(jobs.job(resumed.ticket), id);
            jobs.run(&resumed, &context);
            workspace.poll();
            check(&root, "completed");
        }
        assert!(workspace.operations.is_idle());
        assert!(Arc::ptr_eq(
            &foreground,
            workspace.document.as_ref().unwrap()
        ));
        assert_eq!(workspace.selected_entries, BTreeSet::from([0]));
    }
}

#[test]
fn macos_field_notes_changed_source_and_reviewed_save_as() {
    let context = egui::Context::default();
    let (fixture, root, mut workspace) = field_notes(&context);
    let initial = fs::read(&fixture.path).unwrap();
    workspace.dispatch_command(WorkspaceCommand::RenameSelected, &context);
    workspace.inline_rename.as_mut().unwrap().text = "Braies.png".into();
    workspace.finish_inline_rename(&context, true);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::ToggleStagedChanges, &context);
    finish_job(&mut workspace);
    assert!(workspace.applied_show_changes);
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert!(!workspace.has_staged_edits());
    workspace.dispatch_command(WorkspaceCommand::Redo, &context);
    finish_job(&mut workspace);
    assert!(workspace.has_staged_edits());
    // Simulate another editor. Keep that revision through both attempted
    // writes and don't let a different document inherit the rename.
    let other = Command::new("python3")
        .args(["-I", "-c", "import sys,zipfile\nwith zipfile.ZipFile(sys.argv[1],'a') as z: z.writestr('Concurrent.txt',b'Keep my work.\\n')"])
        .arg(&fixture.path).status().unwrap();
    assert!(other.success());
    let changed = fs::read(&fixture.path).unwrap();
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    finish_job(&mut workspace);
    assert!(workspace.source_changed && workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), changed);
    workspace.dispatch_command(WorkspaceCommand::ReopenArchive, &context);
    finish_job(&mut workspace);
    assert_eq!(
        asked(&workspace),
        Some((
            Transition::Revert,
            Prompt::Revert {
                source_changed: true
            }
        ))
    );
    workspace.answer_transition(Decision::Cancel, &context);
    assert!(workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), changed);

    // Supply the original bytes again, just as a user could restore a
    // backup. Only after revalidation can the app offer Save As.
    let concurrent = root.join("Newer.zip");
    fs::rename(&fixture.path, &concurrent).unwrap();
    fs::write(&fixture.path, &initial).unwrap();
    workspace.dispatch_command(WorkspaceCommand::ReopenArchive, &context);
    finish_job(&mut workspace);
    assert!(workspace.toolbar_state().can_save_as && workspace.has_staged_edits());
    let output = root.join("Revised.zip");
    fs::write(&output, b"previous file").unwrap();
    workspace.start_save_as(output.clone(), &context);
    wait_for_save_review(&mut workspace);
    assert_eq!(fs::read(&output).unwrap(), b"previous file");
    workspace.answer_save_review(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.document.as_ref().unwrap().snapshot.path(), output);
    assert!(!workspace.has_staged_edits() && !workspace.toolbar_state().can_undo);
    assert_eq!(fs::read(&fixture.path).unwrap(), initial);
    assert_eq!(fs::read(&concurrent).unwrap(), changed);
    fs::rename(&concurrent, &fixture.path).unwrap();
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(matches!(
        workspace.test_verdict(0),
        Some(arcforge_core::archive::EntryVerdict::Verified { .. })
    ));
    check(&root, "saved");
}

/// D09, E06 and E08. Hold the job between the reviewed choices and the first write.
/// When Stop and completion cross, only the worker knows what survived.
#[test]
fn macos_field_notes_access_loss_and_stop_after_the_last_write() {
    use arcforge_core::activity::ActivityOutcome;
    use std::os::unix::fs::PermissionsExt as _;

    enum Change {
        Moved,
        Denied,
        LateStop,
    }

    for change in [Change::Moved, Change::Denied, Change::LateStop] {
        let context = egui::Context::default();
        let (_fixture, root, mut workspace) = field_notes(&context);
        let out = root.join("Projects");
        let moved = root.join("Former Projects");
        review_illustrations(&mut workspace, &out, &context);
        let jobs = hold_jobs(&mut workspace);
        workspace.apply_conflict_step(ConflictStep::Extract, &context);
        let write = jobs.try_recv().unwrap();
        let id = jobs.job(write.ticket);
        let serial = workspace.native_extraction_progress().unwrap().serial;
        workspace.background_native_extraction_progress(serial, &context);
        let original_mode = out.metadata().unwrap().permissions();
        match change {
            Change::Moved => fs::rename(&out, &moved).unwrap(),
            Change::Denied => fs::set_permissions(&out, fs::Permissions::from_mode(0o000)).unwrap(),
            Change::LateStop => {}
        }
        jobs.run(&write, &context);
        // Restore the test directory before asserting anything about the result.
        match change {
            Change::Moved => {
                assert!(!out.exists());
                fs::rename(&moved, &out).unwrap();
            }
            Change::Denied => fs::set_permissions(&out, original_mode).unwrap(),
            Change::LateStop => workspace.cancel_operation(id),
        }
        workspace.poll();
        assert!(workspace.operations.is_idle(), "{}", workspace.status);
        let entries = workspace.activity.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(workspace.selected_entries, BTreeSet::from([0, 1, 2]));
        match change {
            Change::LateStop => {
                assert_eq!(entries[0].1.outcome, ActivityOutcome::Completed);
                check(&root, "written");
            }
            Change::Denied | Change::Moved => {
                assert_eq!(entries[0].1.outcome, ActivityOutcome::Failed);
                assert!(workspace.error.is_some());
                check(&root, "before");
            }
        }
    }
}
