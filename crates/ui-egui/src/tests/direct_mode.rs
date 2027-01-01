//! Direct Mode (#102): off by default, turned on through an alert, each
//! edit saved over the archive at once by the verified save, no Undo, and
//! staged changes saved or discarded before the mode changes.

use super::super::direct_mode;
use super::*;

/// Opens a two-entry ZIP with nothing staged.
fn opened(fixture: &Fixture, context: &egui::Context) -> ArchiveWorkspace {
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"proof.txt", b"keep"), (b"drop.txt", b"drop")]),
    )
    .unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), context);
    finish_job(&mut workspace);
    workspace
}

/// Turns Direct Mode on through its alert.
fn turn_on(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    workspace.dispatch_command(WorkspaceCommand::ToggleDirectMode, context);
    assert_eq!(
        asked(workspace),
        Some((Transition::DirectMode(true), Prompt::EnterDirectMode))
    );
    workspace.answer_transition(Decision::Proceed, context);
    assert!(workspace.toolbar_state().direct_mode);
}

fn select_entry(workspace: &mut ArchiveWorkspace, id: usize) {
    let row = workspace
        .rows
        .iter()
        .position(|row| row.entry == Some(id))
        .unwrap();
    workspace.select_row(row, egui::Modifiers::NONE);
}

/// The entry names of the archive on disk, read again.
fn names_on_disk(fixture: &Fixture) -> Vec<String> {
    fixture
        .document()
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.clone())
        .collect()
}

#[test]
fn direct_mode_is_off_until_the_user_turns_it_on_through_an_alert() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    let state = workspace.toolbar_state();
    assert!(!state.direct_mode);
    assert!(state.can_toggle_direct_mode);
    assert!(state.subtitle.is_empty());

    workspace.dispatch_command(WorkspaceCommand::ToggleDirectMode, &context);
    assert_eq!(
        asked(&workspace),
        Some((Transition::DirectMode(true), Prompt::EnterDirectMode))
    );
    workspace.answer_transition(Decision::Cancel, &context);
    assert!(!workspace.toolbar_state().direct_mode);

    turn_on(&mut workspace, &context);
    let state = workspace.toolbar_state();
    assert_eq!(state.subtitle, direct_mode::ACTIVE);
    assert!(workspace.status.starts_with("Direct Mode is on."));

    // Turning it off needs no alert when nothing is staged.
    workspace.dispatch_command(WorkspaceCommand::ToggleDirectMode, &context);
    assert!(workspace.transition.is_none());
    let state = workspace.toolbar_state();
    assert!(!state.direct_mode);
    assert!(state.subtitle.is_empty());
}

#[test]
fn the_direct_mode_alerts_explain_it_and_keep_changes_on_return() {
    let enter = Prompt::EnterDirectMode.native_alert("fixture.zip");
    assert_eq!(enter.question, "Turn on Direct Mode for “fixture.zip”?");
    assert!(
        enter
            .detail
            .contains("saved to the archive on disk at once")
    );
    assert!(enter.detail.contains("Undo is not available"));
    assert_eq!(enter.default_label(), "Turn On");
    super::super::alert_inventory::record(&enter);
    for entering in [true, false] {
        let prompt = Prompt::SaveBeforeDirectMode { entering };
        let alert = prompt.native_alert("fixture.zip");
        assert!(alert.question.contains("Direct Mode"), "{alert:?}");
        // Return saves; Don't Save is the destructive choice.
        assert_eq!(alert.default_label(), "Save");
        assert_eq!(alert.destructive, Some(1));
        super::super::alert_inventory::record(&alert);
        assert_eq!(
            prompt.decide_native(&NativeAlertAnswer::Action(0)),
            Decision::Save
        );
        assert_eq!(
            prompt.decide_native(&NativeAlertAnswer::Action(1)),
            Decision::Proceed
        );
    }
}

#[test]
fn each_edit_is_saved_over_the_archive_at_once_without_undo() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    turn_on(&mut workspace, &context);

    select_entry(&mut workspace, 1);
    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
    finish_job(&mut workspace);
    // The edit is staged; the save starts on the next frame.
    assert!(workspace.toolbar_state().dirty);
    assert!(!workspace.toolbar_state().can_undo);
    workspace.service_direct_save(&context);
    assert!(workspace.saving.is_some(), "{}", workspace.status);
    assert!(!workspace.toolbar_state().can_toggle_direct_mode);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let state = workspace.toolbar_state();
    assert!(!state.dirty && !state.can_undo && !state.can_redo);
    assert!(state.direct_mode);
    assert_eq!(names_on_disk(&fixture), ["proof.txt"]);

    // A rename is saved the same way.
    select_entry(&mut workspace, 0);
    workspace.edit(
        super::edits::EditAction::Rename {
            key: RowKey::Entry(0),
            name: "renamed.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    workspace.service_direct_save(&context);
    finish_job(&mut workspace);
    assert!(!workspace.toolbar_state().dirty);
    assert_eq!(names_on_disk(&fixture), ["renamed.txt"]);
    // Nothing else was left beside the archive.
    let files: Vec<_> = fs::read_dir(&fixture.directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(files, [std::ffi::OsString::from("fixture.zip")]);
}

/// A file manager keeps a renamed item selected. Direct Mode saves and
/// reopens the archive after each change; the items stay selected under
/// their new names, and a deleted one is not selected again.
#[test]
fn the_selection_stays_on_the_changed_items_after_a_direct_save() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    turn_on(&mut workspace, &context);

    select_entry(&mut workspace, 0);
    workspace.edit(
        super::edits::EditAction::Rename {
            key: RowKey::Entry(0),
            name: "renamed.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    workspace.service_direct_save(&context);
    finish_job(&mut workspace);
    assert_eq!(names_on_disk(&fixture), ["renamed.txt", "drop.txt"]);
    // The next frame selects it, as a reveal does.
    workspace.finish_reveal(&context);
    let document = workspace.document.clone().unwrap();
    let selected: Vec<_> = workspace
        .selected_entries
        .iter()
        .map(|id| document.entry(*id).unwrap().name.display.clone())
        .collect();
    assert_eq!(selected, ["renamed.txt"]);
    assert_eq!(
        workspace
            .selected
            .and_then(|id| document.entry(id))
            .map(|entry| entry.name.display.as_str()),
        Some("renamed.txt")
    );
    finish_job(&mut workspace);
    assert!(workspace.preview.is_some(), "the renamed file is previewed");

    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
    finish_job(&mut workspace);
    workspace.service_direct_save(&context);
    finish_job(&mut workspace);
    assert_eq!(names_on_disk(&fixture), ["drop.txt"]);
    assert_eq!(workspace.selection_count(), 0);
}

/// A file in a folder: the save keeps the folder open, and the renamed
/// file is selected again inside it.
#[test]
fn a_renamed_file_in_a_folder_stays_selected_after_a_direct_save() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Documents/", b""),
            (b"Documents/notes.md", b"# Notes\n"),
            (b"README.txt", b"read me"),
        ]),
    )
    .unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    turn_on(&mut workspace, &context);
    workspace.expanded_folders.insert("Documents/".into());
    workspace.filter(&context);
    finish_job(&mut workspace);
    let entries = &workspace.document.as_ref().unwrap().snapshot.entries;
    let index = entries
        .iter()
        .position(|entry| entry.name.display == "Documents/notes.md")
        .unwrap();
    let notes = entries[index].id;
    select_entry(&mut workspace, index);
    workspace.edit(
        super::edits::EditAction::Rename {
            key: RowKey::Entry(notes),
            name: "plan.md".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    workspace.service_direct_save(&context);
    finish_job(&mut workspace);
    assert!(names_on_disk(&fixture).contains(&"Documents/plan.md".to_owned()));
    // One frame lists the folder again, the next selects the file in it.
    workspace.finish_reveal(&context);
    finish_job(&mut workspace);
    workspace.finish_reveal(&context);
    let document = workspace.document.clone().unwrap();
    assert_eq!(
        workspace
            .selected
            .and_then(|id| document.entry(id))
            .map(|entry| entry.name.display.as_str()),
        Some("Documents/plan.md")
    );
    assert!(workspace.expanded_folders.contains("Documents/"));
}

/// A Direct Mode save that fails keeps the change staged; the selection it
/// would have restored is dropped, since the user may select something else
/// before choosing Save again. Two entries with one path: as many are
/// selected again as were selected.
#[test]
fn a_failed_direct_save_forgets_the_selection_and_duplicates_are_counted() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    turn_on(&mut workspace, &context);
    select_entry(&mut workspace, 0);
    workspace.edit(
        super::edits::EditAction::Rename {
            key: RowKey::Entry(0),
            name: "renamed.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    workspace.service_direct_save(&context);
    assert_eq!(workspace.direct_reselect, ["renamed.txt"]);
    // Another program replaces the file while the save runs.
    fs::write(&fixture.path, stored_zip_entries(&[(b"other.txt", b"x")])).unwrap();
    finish_job(&mut workspace);
    assert_eq!(workspace.status, direct_mode::NOT_SAVED);
    assert!(workspace.direct_reselect.is_empty());

    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"same.txt", b"one"),
            (b"same.txt", b"two"),
            (b"drop.txt", b"x"),
        ]),
    )
    .unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    turn_on(&mut workspace, &context);
    select_entry(&mut workspace, 2);
    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
    finish_job(&mut workspace);
    select_entry(&mut workspace, 1);
    workspace.direct_reselect = vec!["same.txt".into()];
    workspace.reselect_after_direct_save();
    assert_eq!(workspace.selection_count(), 1);
}

#[test]
fn staged_changes_are_saved_or_discarded_before_direct_mode_turns_on() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();

    workspace.dispatch_command(WorkspaceCommand::ToggleDirectMode, &context);
    assert_eq!(
        asked(&workspace),
        Some((
            Transition::DirectMode(true),
            Prompt::SaveBeforeDirectMode { entering: true }
        ))
    );
    workspace.answer_transition(Decision::Cancel, &context);
    let state = workspace.toolbar_state();
    assert!(!state.direct_mode && state.dirty);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);

    // Don't Save drops the staged deletion as Revert to Saved does.
    workspace.dispatch_command(WorkspaceCommand::ToggleDirectMode, &context);
    workspace.answer_transition(Decision::Proceed, &context);
    finish_job(&mut workspace);
    let state = workspace.toolbar_state();
    assert!(state.direct_mode && !state.dirty);
    assert_eq!(workspace.document.as_ref().unwrap().totals.entries, 2);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);

    // Save writes the staged change first, then Direct Mode turns on.
    let fixture = Fixture::new(b"unused.txt");
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    workspace.dispatch_command(WorkspaceCommand::ToggleDirectMode, &context);
    workspace.answer_transition(Decision::Save, &context);
    finish_job(&mut workspace);
    assert!(!workspace.toolbar_state().direct_mode);
    workspace.resume_transition(&context);
    let state = workspace.toolbar_state();
    assert!(state.direct_mode && !state.dirty);
    assert_eq!(names_on_disk(&fixture), ["proof.txt"]);
}

#[test]
fn a_failed_direct_save_says_the_archive_is_unchanged_and_keeps_the_change() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    turn_on(&mut workspace, &context);
    select_entry(&mut workspace, 1);
    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
    finish_job(&mut workspace);

    // Another program writes the file before the save starts.
    let replaced = stored_zip_entries(&[(b"other.txt", b"written elsewhere")]);
    fs::write(&fixture.path, &replaced).unwrap();
    workspace.service_direct_save(&context);
    finish_job(&mut workspace);
    assert_eq!(workspace.status, direct_mode::NOT_SAVED);
    assert!(workspace.source_changed);
    let state = workspace.toolbar_state();
    assert!(state.dirty && state.direct_mode && !state.can_undo);
    assert_eq!(fs::read(&fixture.path).unwrap(), replaced);
    // The change is not tried again on its own.
    workspace.service_direct_save(&context);
    assert!(workspace.saving.is_none());

    // Leaving Direct Mode asks about the change, which cannot be saved
    // over the changed file.
    workspace.dispatch_command(WorkspaceCommand::ToggleDirectMode, &context);
    assert_eq!(
        asked(&workspace),
        Some((
            Transition::DirectMode(false),
            Prompt::Discard {
                source_changed: true
            }
        ))
    );
    workspace.answer_transition(Decision::Cancel, &context);
    assert!(workspace.toolbar_state().direct_mode);
    assert_eq!(fs::read(&fixture.path).unwrap(), replaced);
}

// G09. Hold the actual ZIP writer at a phase boundary. Stop must reach
// the same token that controls publication, even during verification.
#[cfg(target_os = "macos")]
fn stop_direct_save(
    workspace: &mut ArchiveWorkspace,
    context: &egui::Context,
    phase: arcforge_core::archive::WorkPhase,
) {
    use std::sync::mpsc;
    use std::time::Duration;

    let (worker, requests, replies) = Worker::test_channels();
    let live = workspace.worker.replace(worker);
    workspace.service_direct_save(context);
    let request = requests.try_recv().unwrap();
    assert!(matches!(
        request.task,
        Task::Save {
            destination: SaveDestination::ReplaceSource,
            ..
        }
    ));
    let (reached, waiting) = mpsc::channel();
    let held = std::sync::atomic::AtomicBool::new(false);
    let report: jobs::ReportProgress = Arc::new(move |sample| {
        if let jobs::JobProgress::Work { progress, .. } = sample
            && progress.phase == phase
            && !held.swap(true, Ordering::Relaxed)
        {
            let (resume, paused) = mpsc::channel();
            reached.send(resume).unwrap();
            paused.recv_timeout(Duration::from_secs(30)).unwrap();
        }
    });
    let writer = std::thread::spawn(move || jobs::Reply {
        ticket: request.ticket,
        result: jobs::execute(&request, &report),
    });
    let resume = waiting.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(workspace.toolbar_state().dirty);
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, context);
    resume.send(()).unwrap();
    let reply = writer.join().unwrap();
    assert!(matches!(reply.result, Err(ArchiveError::Cancelled)));
    replies.send(reply).unwrap();
    finish_job(workspace);
    workspace.worker = live;
}

#[cfg(target_os = "macos")]
#[test]
fn macos_stopping_direct_save_leaves_the_edit_for_an_explicit_decision() {
    use arcforge_core::archive::WorkPhase::{CheckingWritten, Writing};

    enum Next {
        Save,
        Revert,
        AnotherEdit,
    }
    for (phase, next) in [
        (Writing, Next::Save),
        (CheckingWritten, Next::Revert),
        (CheckingWritten, Next::AnotherEdit),
    ] {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let mut workspace = opened(&fixture, &context);
        let original = fs::read(&fixture.path).unwrap();
        turn_on(&mut workspace, &context);
        select_entry(&mut workspace, 0);
        workspace.edit(
            super::edits::EditAction::Rename {
                key: RowKey::Entry(0),
                name: "renamed.txt".into(),
            },
            &context,
        );
        finish_job(&mut workspace);
        stop_direct_save(&mut workspace, &context, phase);
        assert_eq!(
            workspace.status,
            format!("Save canceled. {}", direct_mode::NOT_SAVED)
        );
        workspace.service_direct_save(&context);
        assert!(
            workspace.saving.is_none(),
            "must not restart on the next frame"
        );
        let state = workspace.toolbar_state();
        assert!(state.dirty && state.direct_mode && state.can_save && !state.can_undo);
        assert_eq!(fs::read(&fixture.path).unwrap(), original);
        workspace.dispatch_command(WorkspaceCommand::ToggleDirectMode, &context);
        assert_eq!(
            asked(&workspace),
            Some((
                Transition::DirectMode(false),
                Prompt::SaveBeforeDirectMode { entering: false }
            ))
        );
        workspace.answer_transition(Decision::Cancel, &context);
        assert!(workspace.toolbar_state().direct_mode && workspace.has_staged_edits());
        match next {
            Next::Save => {
                workspace.dispatch_command(WorkspaceCommand::Save, &context);
                finish_job(&mut workspace);
                assert_eq!(names_on_disk(&fixture), ["renamed.txt", "drop.txt"]);
            }
            Next::Revert => {
                workspace.dispatch_command(WorkspaceCommand::ReopenArchive, &context);
                assert!(matches!(
                    asked(&workspace),
                    Some((
                        _,
                        Prompt::Revert {
                            source_changed: false
                        }
                    ))
                ));
                workspace.answer_transition(Decision::Proceed, &context);
                finish_job(&mut workspace);
                assert_eq!(fs::read(&fixture.path).unwrap(), original);
                let document = workspace.document.as_ref().unwrap();
                assert_eq!(document.snapshot.path(), fixture.path);
                let mut visible: Vec<_> = workspace
                    .rows
                    .iter()
                    .map(|row| {
                        document.snapshot.entries[row.entry.unwrap()]
                            .name
                            .display
                            .as_str()
                    })
                    .collect();
                visible.sort_unstable();
                assert_eq!(visible, ["drop.txt", "proof.txt"]);
                assert!(!document.edits.is_dirty());
                assert!(workspace.toolbar_state().direct_mode);
            }
            Next::AnotherEdit => {
                select_entry(&mut workspace, 1);
                workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
                finish_job(&mut workspace);
                workspace.service_direct_save(&context);
                finish_job(&mut workspace);
                assert_eq!(names_on_disk(&fixture), ["renamed.txt"]);
            }
        }
        assert!(!workspace.toolbar_state().dirty, "{}", workspace.status);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        assert_eq!(fs::read_dir(&fixture.directory).unwrap().count(), 1);
    }
}

#[test]
fn direct_mode_waits_while_work_runs_and_ends_with_the_archive() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    select_entry(&mut workspace, 1);
    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
    // The edit runs: the mode cannot change under it.
    assert!(!workspace.toolbar_state().can_toggle_direct_mode);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);

    turn_on(&mut workspace, &context);
    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    assert!(workspace.document.is_none());
    assert!(!workspace.toolbar_state().direct_mode);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    assert!(!workspace.toolbar_state().direct_mode);
}

#[test]
fn direct_mode_is_not_offered_for_a_compressed_tar() {
    use arcforge_core::archive::tar::TarWriteOptions;
    use arcforge_core::archive::{
        CreateFormat, CreateOptions, InputLimits, StreamLimits, create_archive,
        plan_new_archive_inputs,
    };

    let fixture = Fixture::new(b"unused.txt");
    let input = fixture.directory.join("notes.txt");
    fs::write(&input, b"notes\n").unwrap();
    let archive = fixture.directory.join("notes.tar.gz");
    create_archive(
        &plan_new_archive_inputs(&[input], &InputLimits::default(), &CancellationToken::new())
            .unwrap(),
        &archive,
        &CreateOptions {
            format: CreateFormat::Tar(TarWriteOptions::default()),
            ..CreateOptions::default()
        },
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(archive, &context);
    finish_job(&mut workspace);
    assert!(!workspace.toolbar_state().can_toggle_direct_mode);
    assert_eq!(
        workspace.direct_mode_unavailable(),
        Some(
            "The archive is a TAR compressed with gzip, so each save would compress all of it again."
        )
    );
    workspace.dispatch_command(WorkspaceCommand::ToggleDirectMode, &context);
    assert!(workspace.transition.is_none());
    assert!(!workspace.toolbar_state().direct_mode);
}

#[test]
fn choosing_direct_mode_again_turns_it_on_when_its_alert_cannot_be_shown() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    workspace.dispatch_command(WorkspaceCommand::ToggleDirectMode, &context);
    workspace.answer_transition(Decision::Unavailable, &context);
    assert!(!workspace.toolbar_state().direct_mode);
    let error = workspace.error.clone().unwrap();
    assert!(error.contains("left Direct Mode off"), "{error}");
    assert!(error.contains("Choose Direct Mode again"), "{error}");

    workspace.dispatch_command(WorkspaceCommand::ToggleDirectMode, &context);
    assert!(workspace.transition.is_none());
    assert!(workspace.toolbar_state().direct_mode);
}

#[test]
fn windows_explicit_save_in_direct_mode_restores_the_selection_at_retry() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened(&fixture, &context);
    workspace.windows_workspace = true;
    turn_on(&mut workspace, &context);
    select_entry(&mut workspace, 0);
    workspace.edit(
        super::edits::EditAction::Rename {
            key: RowKey::Entry(0),
            name: "revised.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    // A denied replacement has no pending automatic save or saved view.
    // Ctrl+S must take a fresh snapshot of the user's current selection.
    workspace.direct_save_due = false;
    assert!(workspace.direct_view.is_none());
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    finish_job(&mut workspace);
    workspace.finish_reveal(&context);
    finish_job(&mut workspace);
    assert_eq!(names_on_disk(&fixture), ["revised.txt", "drop.txt"]);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(
        workspace
            .selected
            .and_then(|id| document.entry(id))
            .map(|entry| entry.name.display.as_str()),
        Some("revised.txt")
    );
    assert!(workspace.preview.is_some());
}
