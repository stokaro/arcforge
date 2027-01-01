use super::*;

/// One frame of the workspace, as the desktop draws it after routing.
fn frame(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1050.0, 680.0),
            )),
            ..Default::default()
        },
        |ui| workspace.show(ui),
    );
    output.textures_delta.clear();
}

/// An archive beside the fixture, with a name that needs care on a
/// command line.
fn archive_named(fixture: &Fixture, name: &str) -> PathBuf {
    let path = fixture.directory.join(name);
    fs::write(&path, stored_zip(b"inside.txt", b"system open\n")).unwrap();
    path
}

/// A workspace whose archive jobs wait until [`run_held_jobs`] runs them,
/// so a frame drawn before that provably draws while the job runs.
fn held_workspace() -> (
    ArchiveWorkspace,
    std::sync::mpsc::Receiver<crate::jobs::Request>,
    std::sync::mpsc::SyncSender<crate::jobs::Reply>,
) {
    let (worker, requests, replies) = Worker::test_channels();
    let workspace = ArchiveWorkspace {
        worker: Some(worker),
        ..Default::default()
    };
    (workspace, requests, replies)
}

/// Run each job the workspace submits, as the worker thread would, until
/// none is current.
fn run_held_jobs(
    workspace: &mut ArchiveWorkspace,
    requests: &std::sync::mpsc::Receiver<crate::jobs::Request>,
    replies: &std::sync::mpsc::SyncSender<crate::jobs::Reply>,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while workspace.current.is_some() {
        if let Ok(request) = requests.try_recv() {
            assert!(!request.order.active(), "a held job is not sorted");
            let report: crate::jobs::ReportProgress = std::sync::Arc::new(|_| {});
            let result = crate::jobs::execute(&request, &report);
            replies
                .send(crate::jobs::Reply {
                    ticket: request.ticket,
                    result,
                })
                .unwrap();
        }
        workspace.poll();
        assert!(
            std::time::Instant::now() < deadline,
            "archive job did not finish"
        );
    }
}

fn open_path(workspace: &ArchiveWorkspace) -> Option<PathBuf> {
    workspace
        .document
        .as_ref()
        .map(|document| document.snapshot.path().to_path_buf())
}

#[test]
fn a_close_save_warning_vetoes_the_desktops_pending_quit() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.transition = Some(super::lifecycle::PendingTransition::saving_for_test(
        Transition::CloseWindow,
    ));
    workspace.error = Some("The archive was saved with a warning.".into());

    workspace.transition_saved();

    assert!(workspace.take_window_close_canceled());
    assert!(workspace.transition.is_none());
    assert_eq!(open_path(&workspace), Some(fixture.path.clone()));
    assert!(workspace.status.contains("so you can read the warning"));
}

#[test]
fn a_system_request_opens_the_file_in_this_window() {
    let fixture = Fixture::new(b"unused.txt");
    let path = archive_named(&fixture, "-Zwölf Ärger 日本 archive.zip");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();

    workspace.open_files_from_system(vec![path.clone()], 0, &context);
    frame(&mut workspace, &context);
    finish_job(&mut workspace);

    assert_eq!(open_path(&workspace), Some(path));
    assert_eq!(workspace.error, None);
    assert!(
        workspace
            .portable_window_title()
            .starts_with("-Zwölf Ärger 日本 archive.zip")
    );
}

#[test]
fn a_file_manager_test_checks_the_archive_it_opened() {
    let fixture = Fixture::new(b"unused.txt");
    let path = archive_named(&fixture, "-Selected 日本語.zip");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let original = fs::read(&path).unwrap();

    workspace.open_for_file_manager(path.clone(), crate::ArchiveFileAction::Test, &context);
    finish_job(&mut workspace);
    workspace.poll_background(&context);
    finish_job(&mut workspace);

    assert_eq!(open_path(&workspace), Some(path.clone()));
    assert!(matches!(
        workspace.test_verdict(0),
        Some(arcforge_core::archive::EntryVerdict::Verified { .. })
    ));
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
#[cfg(target_os = "macos")]
fn macos_replacement_cannot_finish_under_a_save_prompt_for_the_old_archive() {
    let source = Fixture::new(b"first.txt");
    let alternate = Fixture::new(b"second.txt");
    let context = egui::Context::default();
    let (mut workspace, _) =
        workspace_with_native_alerts(&source, &context, NativeAlertAnswer::Cancel);
    let (worker, requests, replies) = Worker::test_channels();
    workspace.worker = Some(worker);
    workspace.open(alternate.path.clone(), &context);
    workspace.answer_transition(Decision::Proceed, &context);
    let request = requests
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    let report: crate::jobs::ReportProgress = Arc::new(|_| {});
    let result = crate::jobs::execute(&request, &report);
    assert!(matches!(result, Ok(Completed::Document { .. })));
    assert!(workspace.hold_window_close());
    assert_eq!(
        asked(&workspace),
        Some((Transition::CloseWindow, Prompt::SaveChanges))
    );
    replies
        .send(crate::jobs::Reply {
            ticket: request.ticket,
            result,
        })
        .unwrap();
    workspace.poll();
    assert_eq!(open_path(&workspace).as_ref(), Some(&source.path));
    workspace.answer_transition(Decision::Cancel, &context);
    assert!(workspace.has_unsaved_changes());
    assert!(workspace.toolbar_state().can_save);
    assert_eq!(entry_name(&workspace, 0), "memo.txt");
}

#[cfg(target_os = "macos")]
#[test]
fn macos_replacement_canceled_after_interrupting_a_filter_restores_the_displayed_query() {
    let source = Fixture::new(b"first.txt");
    let alternate = Fixture::new(b"second.txt");
    let context = egui::Context::default();
    let (mut workspace, requests, replies) = held_workspace();
    workspace.open(source.path.clone(), &context);
    run_held_jobs(&mut workspace, &requests, &replies);
    workspace.query = "first".into();
    workspace.filter(&context);
    run_held_jobs(&mut workspace, &requests, &replies);
    workspace.query = "no match".into();
    workspace.filter(&context);
    let request = requests
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    let report: crate::jobs::ReportProgress = Arc::new(|_| {});
    let result = crate::jobs::execute(&request, &report);
    workspace.open_files_from_system(vec![alternate.path.clone()], 0, &context);
    assert!(workspace.reading_replacement());
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    replies
        .send(crate::jobs::Reply {
            ticket: request.ticket,
            result,
        })
        .unwrap();
    workspace.poll();
    assert_eq!(open_path(&workspace).as_ref(), Some(&source.path));
    assert_eq!(workspace.query, "first");
    assert_eq!(workspace.query, workspace.applied_query);
    assert_eq!(workspace.rows.len(), 1);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_replacement_changed_during_recovery_does_not_invalidate_the_first_source() {
    let source = Fixture::new(b"first.txt");
    let alternate = Fixture::new(b"second.txt");
    let context = egui::Context::default();
    let (mut workspace, _) =
        workspace_with_native_alerts(&source, &context, NativeAlertAnswer::Cancel);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let bytes = workspace.preview.as_ref().unwrap().preview.bytes.clone();
    let (worker, requests, replies) = Worker::test_channels();
    workspace.worker = Some(worker);
    workspace.scan_for_entries(alternate.path.clone(), &context);
    let request = requests
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    replies
        .send(crate::jobs::Reply {
            ticket: request.ticket,
            result: Err(ArchiveError::SourceChanged),
        })
        .unwrap();
    workspace.poll();
    assert!(workspace.error.is_some());
    assert!(!workspace.source_changed);
    assert!(workspace.toolbar_state().can_save);
    assert_eq!(open_path(&workspace).as_ref(), Some(&source.path));
    assert!(Arc::ptr_eq(
        &bytes,
        &workspace.preview.as_ref().unwrap().preview.bytes
    ));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_replacement_does_not_inherit_the_previous_documents_paid_level() {
    use arcforge_core::{BuildVariant, Edition, Level};
    let source = Fixture::new(b"first.txt");
    let alternate = Fixture::new(b"second.txt");
    let context = egui::Context::default();
    let (mut workspace, requests, replies) = held_workspace();
    workspace.edition = Edition {
        variant: BuildVariant::AppStore,
        level: Level::Ultimate,
    };
    workspace.open(source.path.clone(), &context);
    run_held_jobs(&mut workspace, &requests, &replies);
    workspace.edition.level = Level::Free;
    for stop in [true, false] {
        workspace.open(alternate.path.clone(), &context);
        let request = requests
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        assert_eq!(request.edition.level, Level::Free);
        let report: crate::jobs::ReportProgress = Arc::new(|_| {});
        let result = crate::jobs::execute(&request, &report);
        if stop {
            workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
        }
        replies
            .send(crate::jobs::Reply {
                ticket: request.ticket,
                result,
            })
            .unwrap();
        workspace.poll_background(&context);
        assert_eq!(
            workspace.edition().level,
            if stop { Level::Ultimate } else { Level::Free }
        );
        assert_eq!(
            open_path(&workspace).as_ref(),
            Some(if stop { &source.path } else { &alternate.path })
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_replacement_canceled_after_reading_rejects_a_late_success() {
    let source = Fixture::new(b"first.txt");
    let alternate = Fixture::new(b"second.txt");
    let context = egui::Context::default();
    let (mut workspace, requests, replies) = held_workspace();
    workspace.open(source.path.clone(), &context);
    run_held_jobs(&mut workspace, &requests, &replies);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    run_held_jobs(&mut workspace, &requests, &replies);
    let owner = workspace.document.clone().unwrap();
    let token = workspace.document_token;
    workspace.open(alternate.path.clone(), &context);
    let request = requests
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    let report: crate::jobs::ReportProgress = Arc::new(|_| {});
    let result = crate::jobs::execute(&request, &report);
    assert!(matches!(result, Ok(Completed::Document { .. })));
    assert_eq!(open_path(&workspace).as_ref(), Some(&source.path));
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    replies
        .send(crate::jobs::Reply {
            ticket: request.ticket,
            result,
        })
        .unwrap();
    workspace.poll_background(&context);
    assert!(Arc::ptr_eq(workspace.document.as_ref().unwrap(), &owner));
    assert_eq!(workspace.document_token, token);
    assert_eq!(entry_name(&workspace, 0), "first.txt");
    assert!(workspace.preview.is_some());
    assert!(!workspace.recent_archives.contains(&alternate.path));
}

#[test]
fn a_canceled_file_manager_open_does_not_test_a_later_archive() {
    let fixture = Fixture::new(b"unused.txt");
    let selected = archive_named(&fixture, "Selected.zip");
    let later = archive_named(&fixture, "Later.zip");
    let context = egui::Context::default();
    let (mut workspace, requests, replies) = held_workspace();

    workspace.open_for_file_manager(selected, crate::ArchiveFileAction::Test, &context);
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    workspace.open_routed_archive(later.clone(), &context);
    run_held_jobs(&mut workspace, &requests, &replies);
    workspace.poll_background(&context);

    assert_eq!(open_path(&workspace), Some(later));
    assert!(workspace.test_verdict(0).is_none());
    assert!(workspace.toolbar_state().can_test);
}

#[test]
fn windows_explorer_extract_asks_for_a_folder_before_opening_the_plan() {
    let fixture = Fixture::new(b"kept.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.windows_workspace = true;
    let original = fs::read(&fixture.path).unwrap();
    workspace.file_manager_action_on_owned_archive(
        &fixture.path,
        crate::ArchiveFileAction::Extract,
        &context,
    );
    assert!(matches!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::ExtractionParent {
            scope: ExtractionScope::All,
            keep_name: false
        })
    ));
    assert!(!workspace.extraction.open);
    let (mut picker, result) = controlled_picker(workspace.generation, &context);
    picker.purpose = workspace.native_picker_request.take().unwrap();
    workspace.native_picker = Some(picker);
    result.send(Some(fixture.directory.clone())).unwrap();
    workspace.poll_native_picker(&context);
    assert!(workspace.extraction.pane.is_some());
    assert_eq!(
        workspace.extraction.destination.parent(),
        Some(fixture.directory.as_path())
    );
    workspace.close_extraction_sheet();
    workspace.dispatch_command(WorkspaceCommand::ExtractAll, &context);
    assert!(workspace.native_picker_request.is_none());
    assert!(workspace.extraction.pane.is_some());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn file_manager_extract_waits_for_a_destination() {
    let fixture = Fixture::new(b"unused.txt");
    let path = archive_named(&fixture, "-Selected.zip");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let original = fs::read(&path).unwrap();
    let before = fs::read_dir(&fixture.directory).unwrap().count();

    workspace.open_for_file_manager(path.clone(), crate::ArchiveFileAction::Extract, &context);
    finish_job(&mut workspace);
    workspace.poll_background(&context);

    assert!(matches!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::ExtractionParent {
            scope: ExtractionScope::All,
            ..
        })
    ));
    assert_eq!(fs::read(path).unwrap(), original);
    assert_eq!(fs::read_dir(&fixture.directory).unwrap().count(), before);
}

#[test]
fn a_file_manager_test_joins_the_normal_open_of_the_same_archive() {
    let fixture = Fixture::new(b"unused.txt");
    let path = archive_named(&fixture, "Already opening.zip");
    let context = egui::Context::default();
    let (mut workspace, requests, replies) = held_workspace();

    workspace.open_files_from_system(vec![path.clone()], 0, &context);
    workspace.file_manager_action_on_owned_archive(&path, crate::ArchiveFileAction::Test, &context);
    assert!(workspace.error.is_none());
    run_held_jobs(&mut workspace, &requests, &replies);
    workspace.poll_background(&context);
    finish_job(&mut workspace);

    assert_eq!(open_path(&workspace), Some(path));
    assert!(matches!(
        workspace.test_verdict(0),
        Some(arcforge_core::archive::EntryVerdict::Verified { .. })
    ));
}

#[test]
fn a_source_is_reserved_before_its_archive_worker_finishes() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let (mut workspace, requests, replies) = held_workspace();
    workspace.open_files_from_system(vec![fixture.path.clone()], 0, &context);
    assert!(workspace.document.is_none());
    assert!(workspace.current.is_some());
    assert_eq!(
        workspace.archive_window_paths().collect::<Vec<_>>(),
        [fixture.path.as_path()]
    );
    run_held_jobs(&mut workspace, &requests, &replies);
    assert_eq!(
        workspace.archive_window_paths().collect::<Vec<_>>(),
        [fixture.path.as_path()]
    );
}

#[test]
fn a_system_request_starts_without_a_frame_while_the_window_is_hidden() {
    // eframe runs only the desktop's logic pass for a minimized window.
    let fixture = Fixture::new(b"guide.txt");
    let incoming = archive_named(&fixture, "with space.zip");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();

    workspace.open_files_from_system(vec![incoming.clone()], 0, &context);
    finish_job(&mut workspace);
    assert_eq!(open_path(&workspace), Some(incoming));

    // The question about staged edits waits for the window to be drawn.
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.edit(EditAction::Comment("An unsaved note".into()), &context);
    finish_job(&mut workspace);
    let other = archive_named(&fixture, "other.zip");
    workspace.open_files_from_system(vec![other.clone()], 0, &context);
    assert_eq!(
        asked(&workspace),
        Some((Transition::Open(other), Prompt::SaveChanges))
    );
    assert_eq!(open_path(&workspace), Some(fixture.path.clone()));
}

#[test]
fn a_duplicate_system_open_keeps_selection_and_staged_edits() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.edit(EditAction::Comment("An unsaved note".into()), &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::SelectAll, &context);
    let selection = workspace.selected_entries.clone();
    assert!(!selection.is_empty());

    workspace.open_files_from_system(vec![fixture.path.clone()], 0, &context);

    assert_eq!(asked(&workspace), None, "there is no document replacement");
    assert_eq!(workspace.selected_entries, selection);
    assert!(workspace.has_staged_edits());
    assert_eq!(open_path(&workspace), Some(fixture.path.clone()));
}

#[test]
fn a_different_archive_with_the_same_name_asks_before_replacing_staged_edits() {
    let fixture = Fixture::new(b"guide.txt");
    let other = Fixture::new(b"different.txt");
    let incoming = other.path.clone();
    assert_eq!(fixture.path.file_name(), incoming.file_name());
    let original = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.edit(EditAction::Comment("An unsaved note".into()), &context);
    finish_job(&mut workspace);

    workspace.open_files_from_system(vec![incoming.clone()], 0, &context);
    frame(&mut workspace, &context);
    assert_eq!(
        asked(&workspace),
        Some((Transition::Open(incoming.clone()), Prompt::SaveChanges))
    );
    workspace.answer_transition(Decision::Cancel, &context);
    frame(&mut workspace, &context);
    assert_eq!(asked(&workspace), None);
    assert_eq!(open_path(&workspace), Some(fixture.path.clone()));
    assert!(workspace.has_staged_edits());

    // Asked again, the user discards the edits and the file opens.
    workspace.open_files_from_system(vec![incoming.clone()], 0, &context);
    frame(&mut workspace, &context);
    workspace.answer_transition(Decision::Proceed, &context);
    finish_job(&mut workspace);
    assert_eq!(open_path(&workspace), Some(incoming));
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn a_system_request_waits_while_open_is_unavailable_and_the_newest_wins() {
    let fixture = Fixture::new(b"guide.txt");
    let older = archive_named(&fixture, "older.zip");
    let newer = archive_named(&fixture, "newer.zip");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.edit(EditAction::Comment("An unsaved note".into()), &context);
    finish_job(&mut workspace);
    // Close Archive's alert is up, so File > Open is unavailable.
    workspace.close(&context);
    assert!(!workspace.toolbar_state().can_open);

    workspace.open_files_from_system(vec![older], 0, &context);
    frame(&mut workspace, &context);
    assert_eq!(
        workspace.system_open_waiting().as_deref(),
        Some("“older.zip” opens when the current task ends.")
    );
    workspace.open_files_from_system(vec![newer.clone()], 0, &context);
    frame(&mut workspace, &context);
    assert_eq!(
        asked(&workspace),
        Some((Transition::CloseArchive, Prompt::SaveChanges)),
        "the waiting request must not replace the alert on screen"
    );
    assert_eq!(
        workspace.system_open_waiting().as_deref(),
        Some("“newer.zip” opens when the current task ends.")
    );

    workspace.answer_transition(Decision::Cancel, &context);
    frame(&mut workspace, &context);
    assert_eq!(
        asked(&workspace),
        Some((Transition::Open(newer.clone()), Prompt::SaveChanges))
    );
    assert_eq!(workspace.system_open_waiting(), None, "served");
    workspace.answer_transition(Decision::Proceed, &context);
    finish_job(&mut workspace);
    assert_eq!(open_path(&workspace), Some(newer));
}

#[test]
fn a_system_request_waits_for_an_open_extraction_form() {
    let fixture = Fixture::new(b"guide.txt");
    let incoming = archive_named(&fixture, "next.zip");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
    workspace.extraction.name_input = "chosen by the user".into();

    workspace.open_files_from_system(vec![incoming.clone()], 0, &context);
    frame(&mut workspace, &context);

    assert!(workspace.extraction.open, "the request closed the form");
    assert_eq!(workspace.extraction.name_input, "chosen by the user");
    assert_eq!(open_path(&workspace), Some(fixture.path.clone()));
    assert_eq!(
        workspace.system_open_waiting().as_deref(),
        Some("“next.zip” opens when you finish or cancel the extraction.")
    );

    workspace.close_extraction_sheet();
    frame(&mut workspace, &context);
    finish_job(&mut workspace);
    assert_eq!(open_path(&workspace), Some(incoming));
    assert_eq!(workspace.system_open_waiting(), None);
}

#[test]
fn a_file_the_user_opens_replaces_a_waiting_system_request() {
    let fixture = Fixture::new(b"unused.txt");
    let from_finder = archive_named(&fixture, "from finder.zip");
    let chosen = archive_named(&fixture, "chosen in the panel.zip");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    // The Open panel is up, so the request waits.
    let (picker, answer) = controlled_picker(workspace.generation, &context);
    workspace.native_picker = Some(picker);
    workspace.open_files_from_system(vec![from_finder], 0, &context);
    frame(&mut workspace, &context);
    assert_eq!(open_path(&workspace), None);
    assert_eq!(
        workspace.system_open_waiting().as_deref(),
        Some("“from finder.zip” opens when the current task ends.")
    );

    // The user's choice comes later than the request and wins.
    answer.send(Some(chosen.clone())).unwrap();
    workspace.poll_native_picker(&context);
    finish_job(&mut workspace);
    assert_eq!(open_path(&workspace), Some(chosen.clone()));
    for _ in 0..3 {
        frame(&mut workspace, &context);
        finish_job(&mut workspace);
    }
    assert_eq!(open_path(&workspace), Some(chosen));
    assert_eq!(workspace.system_open_waiting(), None);
}

#[test]
fn of_several_files_the_first_opens_and_the_others_are_named_once_it_has() {
    let fixture = Fixture::new(b"unused.txt");
    let first = archive_named(&fixture, "first.zip");
    let second = archive_named(&fixture, "second.zip");
    let third = archive_named(&fixture, "third.zip");
    let context = egui::Context::default();
    // The open waits for the test, so the frame draws while it runs.
    let (mut workspace, requests, replies) = held_workspace();

    workspace.open_files_from_system(vec![first.clone(), second, third], 0, &context);
    frame(&mut workspace, &context);
    assert!(workspace.current.is_some(), "the open is still running");
    assert_eq!(workspace.error, None, "nothing is reported before it opens");
    run_held_jobs(&mut workspace, &requests, &replies);

    assert_eq!(open_path(&workspace), Some(first));
    assert_eq!(
        workspace.error.as_deref(),
        Some(
            "Did not open 2 more files: “second.zip”, “third.zip”. This window shows one archive at a time."
        )
    );
}

#[test]
fn the_message_names_three_files_and_counts_the_rest() {
    let fixture = Fixture::new(b"unused.txt");
    let paths: Vec<_> = ["a.zip", "b.zip", "c.zip", "d.zip", "e.zip", "f.zip"]
        .iter()
        .map(|name| archive_named(&fixture, name))
        .collect();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();

    workspace.open_files_from_system(paths[..2].to_vec(), 0, &context);
    frame(&mut workspace, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.error.as_deref(),
        Some("Did not open “b.zip”. This window shows one archive at a time.")
    );

    workspace.close(&context);
    workspace.open_files_from_system(paths, 0, &context);
    frame(&mut workspace, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.error.as_deref(),
        Some(
            "Did not open 5 more files: “b.zip”, “c.zip”, “d.zip”, and 2 more. This window shows one archive at a time."
        )
    );
}

#[test]
fn files_left_out_are_not_reported_after_the_first_was_refused() {
    let fixture = Fixture::new(b"guide.txt");
    let first = archive_named(&fixture, "first.zip");
    let second = archive_named(&fixture, "second.zip");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.edit(EditAction::Comment("An unsaved note".into()), &context);
    finish_job(&mut workspace);

    workspace.open_files_from_system(vec![first.clone(), second], 0, &context);
    frame(&mut workspace, &context);
    workspace.answer_transition(Decision::Cancel, &context);

    // A later Open of the same file is not part of that request.
    workspace.open(first.clone(), &context);
    workspace.answer_transition(Decision::Proceed, &context);
    finish_job(&mut workspace);
    assert_eq!(open_path(&workspace), Some(first));
    assert_eq!(workspace.error, None);
}

#[test]
fn a_failed_first_file_reports_the_failure_and_not_the_others() {
    let fixture = Fixture::new(b"unused.txt");
    let damaged = fixture.directory.join("damaged.zip");
    fs::write(&damaged, b"not an archive").unwrap();
    let second = archive_named(&fixture, "second.zip");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();

    workspace.open_files_from_system(vec![damaged, second.clone()], 0, &context);
    frame(&mut workspace, &context);
    finish_job(&mut workspace);
    assert_eq!(open_path(&workspace), None);
    assert!(workspace.not_opened.is_none());

    // The next document is unrelated to that request.
    workspace.open(second.clone(), &context);
    finish_job(&mut workspace);
    assert_eq!(open_path(&workspace), Some(second));
    assert!(
        workspace
            .error
            .as_deref()
            .is_none_or(|error| !error.contains("Did not open")),
        "{:?}",
        workspace.error
    );
}

#[test]
fn an_empty_request_changes_nothing() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.open_files_from_system(Vec::new(), 0, &context);
    frame(&mut workspace, &context);
    assert_eq!(open_path(&workspace), Some(fixture.path.clone()));
    assert!(workspace.system_open.is_none());
}

#[test]
fn files_that_were_not_found_are_reported_and_a_waiting_request_stays() {
    let fixture = Fixture::new(b"guide.txt");
    let waiting = archive_named(&fixture, "waiting.zip");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.edit(EditAction::Comment("An unsaved note".into()), &context);
    finish_job(&mut workspace);
    workspace.close(&context);
    workspace.open_files_from_system(vec![waiting.clone()], 0, &context);

    // A bookmark to a deleted file, say: nothing to open, but the user
    // learns that the request arrived.
    workspace.open_files_from_system(Vec::new(), 2, &context);
    assert_eq!(
        workspace.error.as_deref(),
        Some("2 files could not be found.")
    );
    assert_eq!(
        workspace.system_open_waiting().as_deref(),
        Some("“waiting.zip” opens when the current task ends.")
    );
    workspace.answer_transition(Decision::Cancel, &context);
    frame(&mut workspace, &context);
    assert_eq!(
        asked(&workspace),
        Some((Transition::Open(waiting), Prompt::SaveChanges))
    );
}

#[test]
fn missing_files_are_reported_when_a_batch_reuses_the_shown_archive() {
    let fixture = Fixture::new(b"unused.txt");
    let first = archive_named(&fixture, "first.zip");
    let second = archive_named(&fixture, "second.zip");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();

    workspace.open_files_from_system(vec![first.clone()], 1, &context);
    finish_job(&mut workspace);
    assert_eq!(open_path(&workspace), Some(first.clone()));
    assert_eq!(
        workspace.error.as_deref(),
        Some("1 file could not be found.")
    );

    workspace.open_files_from_system(vec![second.clone(), first], 3, &context);
    finish_job(&mut workspace);
    assert_eq!(open_path(&workspace), Some(second));
    assert_eq!(
        workspace.error.as_deref(),
        Some("3 files could not be found.")
    );
}

/// macOS writes attributes of its own into an open archive, long after the
/// open too, and Finder adds tags. The window goes on as before: nothing is
/// reported, and the staged edits stay (#1054).
#[cfg(target_os = "macos")]
#[test]
fn an_attribute_the_system_writes_leaves_the_open_archive_usable() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    for name in [
        "com.apple.lastuseddate#PS",
        "com.apple.quarantine",
        "com.apple.metadata:_kMDItemUserTags",
    ] {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let status = std::process::Command::new("/usr/bin/xattr")
            .args(["-w", name, "noted"])
            .arg(&fixture.path)
            .status()
            .unwrap();
        assert!(status.success(), "{name}");
        frame(&mut workspace, &context);
        workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
        finish_job(&mut workspace);
        assert!(!workspace.source_changed, "{name}: {}", workspace.status);
        assert_eq!(workspace.error, None, "{name}: {}", workspace.status);
        assert!(workspace.has_staged_edits(), "{name}");
        assert_eq!(open_path(&workspace), Some(fixture.path.clone()), "{name}");
    }
}

/// A request for the shown archive asks nothing and leaves the staged edits.
#[test]
fn a_system_request_for_the_shown_archive_keeps_its_staged_edits() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    workspace.open_files_from_system(vec![fixture.path.clone()], 0, &context);
    frame(&mut workspace, &context);
    assert_eq!(asked(&workspace), None);
    assert!(workspace.has_staged_edits());
    assert_eq!(open_path(&workspace), Some(fixture.path.clone()));
}

/// Answer every native alert with `answer` and keep what was asked.
fn answering(
    workspace: &mut ArchiveWorkspace,
    answer: NativeAlertAnswer,
) -> std::sync::Arc<std::sync::Mutex<Vec<NativeAlert>>> {
    let alerts = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = alerts.clone();
    workspace.set_native_alerts(Box::new(move |alert, _| {
        record.lock().unwrap().push(alert);
        Box::pin(std::future::ready(answer.clone()))
    }));
    alerts
}

#[test]
fn a_document_from_the_file_manager_opens_as_an_archive_only_after_a_question() {
    let fixture = Fixture::new(b"unused.txt");
    let path = archive_named(&fixture, "Report.DOCX");
    let context = egui::Context::default();
    for (answer, opened) in [
        (NativeAlertAnswer::Cancel, None),
        (NativeAlertAnswer::Action(0), Some(path.clone())),
    ] {
        let mut workspace = ArchiveWorkspace::new(None);
        let alerts = answering(&mut workspace, answer);
        workspace.open_files_from_system(vec![path.clone()], 0, &context);
        assert!(
            workspace.current.is_none(),
            "nothing is read before the answer"
        );
        assert!(!workspace.workspace_idle(), "the question is modal");
        workspace.service_native_picker(&NoNativeParent, &context);
        finish_job(&mut workspace);
        assert_eq!(open_path(&workspace), opened);
        let alerts = alerts.lock().unwrap();
        assert_eq!(alerts.len(), 1);
        assert_eq!(
            alerts[0].question,
            "Do you want to open “Report.DOCX” as an archive?"
        );
        assert_eq!(alerts[0].dismiss, Dismiss::Cancel);
    }

    // The Open panel names the file as an archive already, and a type that
    // is not listed opens at once.
    let mut workspace = ArchiveWorkspace::new(None);
    let alerts = answering(&mut workspace, NativeAlertAnswer::Cancel);
    workspace.open(path.clone(), &context);
    finish_job(&mut workspace);
    assert_eq!(open_path(&workspace), Some(path.clone()));
    workspace.set_not_archives(std::sync::Arc::new(Vec::new()));
    let other = archive_named(&fixture, "Other.docx");
    workspace.open_files_from_system(vec![other.clone()], 0, &context);
    workspace.service_native_picker(&NoNativeParent, &context);
    finish_job(&mut workspace);
    assert_eq!(open_path(&workspace), Some(other));
    assert!(alerts.lock().unwrap().is_empty());
}

#[test]
fn the_file_that_starts_the_program_is_asked_about_too() {
    let fixture = Fixture::new(b"unused.txt");
    let path = archive_named(&fixture, "book.epub");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::new(Some(path));
    let alerts = answering(&mut workspace, NativeAlertAnswer::Cancel);
    frame(&mut workspace, &context);
    workspace.service_native_picker(&NoNativeParent, &context);
    frame(&mut workspace, &context);
    assert_eq!(alerts.lock().unwrap().len(), 1);
    assert_eq!(open_path(&workspace), None);
    assert!(workspace.workspace_idle());
    assert_eq!(workspace.status, "“book.epub” was not opened.");
}
