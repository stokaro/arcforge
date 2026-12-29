//! What the window's operations leave in the activity log (#147).

use std::collections::VecDeque;

use arcforge_core::activity::{
    self, ActivityEntry, ActivityKind, ActivityOutcome, ActivityRetention,
};

use super::*;
use crate::{PasswordAnswer, Zeroizing};

#[cfg(target_os = "macos")]
mod macos_history;

/// Typed as a wrong password; the log never has it.
const SENTINEL: &str = "sentinel-147-Пароль";

fn logged(workspace: &ArchiveWorkspace) -> Vec<Arc<ActivityEntry>> {
    let entries = workspace.activity.entries().iter();
    entries.map(|(_, entry)| entry.clone()).collect()
}

/// Wait until the writer thread has loaded the log.
fn poll_log(workspace: &mut ArchiveWorkspace, entries: usize) {
    let started = std::time::Instant::now();
    while workspace.activity.entries().len() < entries {
        assert!(started.elapsed() < std::time::Duration::from_secs(60));
        workspace.poll_activity();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn an_extraction_adds_one_entry_with_the_counts_of_its_report_and_survives_a_restart() {
    let fixture = Fixture::new(b"unused.txt");
    let settings = fixture.path.with_file_name("activity-settings.json");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.load_settings(settings.clone(), &context);
    workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
    workspace.extraction.placement = Placement::NewDirectory;
    workspace.extraction.name_input = "out".into();
    start_default_extraction(&mut workspace, &context);
    finish_job(&mut workspace);
    let ExtractionState::Finished(Ok(report)) = &workspace.extraction.state else {
        panic!("the extraction did not finish");
    };
    let counts = crate::extraction_report::counts_lines(report);
    let entries = logged(&workspace);
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(entry.kind, ActivityKind::Extract);
    assert_eq!(entry.outcome, ActivityOutcome::Completed);
    assert_eq!(entry.source.as_deref(), Some(fixture.path.as_path()));
    for line in counts {
        assert!(entry.report.contains(&line), "{line:?} in {}", entry.report);
    }
    assert!(entry.finished >= entry.started);
    let entry = entry.clone();
    drop(workspace);

    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings, &context);
    poll_log(&mut workspace, 1);
    assert_eq!(logged(&workspace), [entry]);
}

/// Run `command` and wait for its job.
fn run(workspace: &mut ArchiveWorkspace, command: WorkspaceCommand, context: &egui::Context) {
    workspace.dispatch_command(command, context);
    finish_job(workspace);
}

#[test]
fn a_save_a_test_and_an_export_add_one_entry_each_with_the_sentence_shown() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
    }));
    assert!(
        logged(&workspace).is_empty(),
        "opening an archive is not logged"
    );

    workspace.edit(EditAction::Comment("A note".into()), &context);
    finish_job(&mut workspace);
    run(&mut workspace, WorkspaceCommand::Save, &context);
    let entries = logged(&workspace);
    assert_eq!(entries.len(), 1);
    let save = &entries[0];
    assert_eq!(save.kind, ActivityKind::Save);
    assert_eq!(save.outcome, ActivityOutcome::Completed);
    assert_eq!(save.destination.as_deref(), Some(fixture.path.as_path()));
    assert_eq!(save.summary, workspace.status);

    run(&mut workspace, WorkspaceCommand::TestArchive, &context);
    let entries = logged(&workspace);
    assert_eq!(entries.len(), 2);
    let test = &entries[1];
    assert_eq!(test.kind, ActivityKind::Test);
    assert_eq!(test.outcome, ActivityOutcome::Completed);
    let files = workspace.document.as_ref().unwrap().snapshot.entries.len();
    assert_eq!(
        test.report,
        format!("{files} intact · 0 damaged · 0 not checked · 0 not tested")
    );

    let listing = fixture.directory.join("listing.csv");
    workspace.open_listing(
        arcforge_core::archive::ListingScope::Archive,
        arcforge_core::archive::ListingFormat::Csv,
        &context,
    );
    finish_job(&mut workspace);
    assert_eq!(logged(&workspace).len(), 2, "its preparation is not logged");
    workspace.start_listing_export(listing.clone(), &context);
    finish_job(&mut workspace);
    let entries = logged(&workspace);
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[2].kind, ActivityKind::ExportListing);
    assert_eq!(entries[2].destination.as_deref(), Some(listing.as_path()));
    assert_eq!(entries[2].summary, workspace.status);
    // The status bar leads to the entry of the sentence it shows.
    let linked = workspace.activity.linked(&workspace.status).unwrap();
    assert!(Arc::ptr_eq(
        workspace.activity.entry(linked).unwrap(),
        &entries[2]
    ));
    assert_eq!(workspace.activity.linked("Something else"), None);
}

/// On Windows the menus say "New archive", so the log does too (#806).
#[test]
fn the_log_names_the_operations_as_the_menus_of_the_platform_do() {
    let names = [
        (ActivityKind::Create, "New Archive"),
        (ActivityKind::ExportListing, "Export Listing"),
        (ActivityKind::RebuildVolumes, "Rebuild Volumes"),
    ];
    for (kind, name) in names {
        let name = crate::new_archive::platform_case(name);
        assert_eq!(kind.label(), name);
        let entry = ActivityEntry {
            kind,
            outcome: ActivityOutcome::Completed,
            #[cfg(target_os = "macos")]
            retained: None,
            source: None,
            destination: None,
            started: 1,
            finished: 2,
            summary: String::new(),
            warnings: Vec::new(),
            report: String::new(),
        };
        let text = entry.text("now", |path| path.display().to_string());
        assert!(text.starts_with(&format!("{name} · Completed\n")), "{text}");
    }
}

#[test]
fn a_canceled_operation_is_logged_as_canceled() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    // A test runs as a queued operation (#46).
    let (queue, requests, replies) =
        crate::queue::JobQueue::for_test(arcforge_core::jobs::JobLimits {
            running: 1,
            queued: 4,
        });
    workspace.operations.queue = Some(queue);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    let (id, request) = requests.try_recv().expect("the test was submitted");
    let report: crate::jobs::ReportProgress = std::sync::Arc::new(|_| {});
    let result = crate::jobs::execute(&request, &report);
    replies
        .send((
            id,
            crate::jobs::Reply {
                ticket: request.ticket,
                result,
            },
        ))
        .unwrap();
    finish_job(&mut workspace);
    let entries = logged(&workspace);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].kind, ActivityKind::Test);
    assert_eq!(entries[0].outcome, ActivityOutcome::Canceled);
}

#[test]
fn an_extraction_warning_appears_in_both_the_report_and_its_activity_entry() {
    const WARNING: &str = "The output folder could not be flushed.";
    let fixture = Fixture::new(b"note.txt");
    let source = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let jobs = hold_jobs(&mut workspace);
    workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
    workspace.extraction.placement = Placement::NewDirectory;
    workspace.extraction.name_input = "out".into();
    workspace.extraction.destination = fixture.directory.join("out");
    start_default_extraction(&mut workspace, &context);
    let request = jobs.try_recv().expect("the extraction was submitted");
    let progress: crate::jobs::ReportProgress = Arc::new(|_| {});
    let Ok(Completed::Extraction(mut report)) = crate::jobs::execute(&request, &progress) else {
        panic!("the worker must extract the test file");
    };
    assert_eq!(report.status, ExtractionStatus::Completed);
    assert_eq!(
        fs::read(fixture.directory.join("out/note.txt")).unwrap(),
        b"Fixture preview\n"
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), source);
    // Simulate an output flush warning on the completed worker result, so the
    // test is independent of which errors the test volume can produce.
    report.warnings.push(WARNING.into());
    jobs.send(Reply {
        ticket: request.ticket,
        result: Ok(Completed::Extraction(report)),
    });
    finish_job(&mut workspace);

    // The status bar can repeat the warning. Check the report itself.
    workspace.error = None;
    let view = frame(&mut workspace);
    assert!(view.contains(WARNING), "{view}");
    let alerts = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let recorded = alerts.clone();
    workspace.set_native_alerts(Box::new(move |alert, _| {
        recorded.borrow_mut().push(alert);
        Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
    }));
    workspace.service_native_picker(&NoNativeParent, &context);
    let alerts = alerts.borrow();
    let [report] = alerts.as_slice() else {
        panic!("one native extraction report must be shown");
    };
    assert_eq!(report.question, "Extraction complete");
    assert!(report.detail.contains(WARNING), "{}", report.detail);

    let entries = logged(&workspace);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].kind, ActivityKind::Extract);
    assert_eq!(entries[0].warnings, [WARNING]);
    workspace.dispatch_command(WorkspaceCommand::ShowActivity, &context);
    let view = workspace.form(FormWindow::Activity, &context).unwrap();
    let arcforge_form::Control::Table(table) = &view.pages[0].rows[0].control else {
        panic!("Activity must show a table");
    };
    let detail = &table.selection().expect("the extraction entry").detail;
    assert!(detail.contains(WARNING), "{detail}");
}

#[test]
fn a_canceled_extraction_with_retained_output_has_one_activity_entry() {
    let fixture = Fixture::new(b"placeholder.txt");
    let source = stored_zip_entries(&[(b"a.txt", b"first"), (b"b.txt", b"second")]);
    fs::write(&fixture.path, &source).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let jobs = hold_jobs(&mut workspace);
    workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
    workspace.extraction.placement = Placement::NewDirectory;
    workspace.extraction.name_input = "partial".into();
    workspace.extraction.destination = fixture.directory.join("partial");
    start_default_extraction(&mut workspace, &context);
    let request = jobs.try_recv().expect("the extraction was submitted");
    let cancel = request.cancel.clone();
    let progress: crate::jobs::ReportProgress = Arc::new(move |step| {
        if matches!(step, crate::jobs::JobProgress::Extraction(step) if step.completed_entries == 1)
        {
            cancel.cancel();
        }
    });
    let result = crate::jobs::execute(&request, &progress);
    let Ok(Completed::Extraction(report)) = &result else {
        panic!("a partial extraction must report its output");
    };
    assert_eq!(report.status, ExtractionStatus::Cancelled);
    assert_eq!(report.files_written, 1);
    jobs.send(Reply {
        ticket: request.ticket,
        result,
    });
    finish_job(&mut workspace);
    workspace.poll();

    let entries = logged(&workspace);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].kind, ActivityKind::Extract);
    assert_eq!(entries[0].outcome, ActivityOutcome::Canceled);
    assert_eq!(
        fs::read(fixture.directory.join("partial/a.txt")).unwrap(),
        b"first"
    );
    assert!(!fixture.directory.join("partial/b.txt").exists());
    assert_eq!(fs::read(&fixture.path).unwrap(), source);
}

#[test]
fn a_canceled_save_has_one_activity_entry_and_keeps_staged_edits() {
    let fixture = Fixture::new(b"note.txt");
    let source = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.edit(EditAction::Comment("Pending edit".into()), &context);
    finish_job(&mut workspace);
    let (worker, requests, replies) = Worker::test_channels();
    workspace.worker = Some(worker);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    let request = requests.try_recv().expect("the save was submitted");
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    let progress: crate::jobs::ReportProgress = Arc::new(|_| {});
    let result = crate::jobs::execute(&request, &progress);
    assert!(matches!(result, Err(ArchiveError::Cancelled)));
    replies
        .send(Reply {
            ticket: request.ticket,
            result,
        })
        .unwrap();
    finish_job(&mut workspace);
    workspace.poll();

    let entries = logged(&workspace);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].kind, ActivityKind::Save);
    assert_eq!(entries[0].outcome, ActivityOutcome::Canceled);
    assert!(workspace.toolbar_state().can_save);
    assert_eq!(fs::read(&fixture.path).unwrap(), source);
}

#[test]
fn the_log_has_no_password_and_no_secret_file_name() {
    let mut fixture = Fixture::new(b"unused.txt");
    fs::remove_file(&fixture.path).unwrap();
    fixture.path = fixture.directory.join("locked.rar");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rars/rar50/header_encrypted.rar"),
        &fixture.path,
    )
    .unwrap();
    let settings = fixture.path.with_file_name("secret-settings.json");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings.clone(), &context);
    let mut answers: VecDeque<&str> = [SENTINEL, "password"].into();
    workspace.set_native_password_prompt(Box::new(move |_, _| {
        let answer =
            answers
                .pop_front()
                .map_or(PasswordAnswer::Cancel, |text| PasswordAnswer::Typed {
                    password: Zeroizing::new(text.into()),
                    confirmation: None,
                    remember: false,
                });
        Box::pin(std::future::ready(answer))
    }));
    workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
    }));
    workspace.open(fixture.path.clone(), &context);
    for _ in 0..4 {
        finish_job(&mut workspace);
        workspace.service_native_picker(&NoNativeParent, &context);
    }
    let document = workspace.document.clone().expect("the archive opened");
    let names: Vec<String> = document
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.trim_end_matches('/').to_owned())
        .collect();
    assert!(!names.is_empty());

    run(&mut workspace, WorkspaceCommand::TestArchive, &context);
    workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
    workspace.extraction.placement = Placement::NewDirectory;
    workspace.extraction.name_input = "out".into();
    start_default_extraction(&mut workspace, &context);
    finish_job(&mut workspace);
    let entries = logged(&workspace);
    assert_eq!(entries.len(), 2);
    #[cfg(target_os = "macos")]
    assert!(entries.iter().all(|entry| entry.retained.is_none()));
    let mut text: Vec<String> = entries
        .iter()
        .map(|entry| entry.text("now", native_path::display))
        .collect();
    // Dropping the workspace waits for the file.
    drop(workspace);
    text.push(fs::read_to_string(settings.with_file_name(activity::FILE_NAME)).unwrap());
    for text in text {
        assert!(!text.contains(SENTINEL), "{text}");
        assert!(text.contains("locked.rar"), "the archive itself is named");
        for name in &names {
            assert!(!text.contains(name), "{name:?} in {text}");
        }
    }
}

/// An extraction is named after the archive, which is a secret entry here.
#[test]
fn the_log_does_not_name_an_archive_from_inside_an_encrypted_one() {
    use super::temporary_copies::{encrypted_outer, script_alerts, settle};

    let fixture = encrypted_outer(true);
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace
        .temporary
        .set_root(fixture.directory.join("sessions"));
    workspace.set_native_password_prompt(Box::new(|_, _| {
        Box::pin(std::future::ready(PasswordAnswer::Typed {
            password: Zeroizing::new("password".into()),
            confirmation: None,
            remember: false,
        }))
    }));
    script_alerts(&mut workspace, &[]);
    workspace.open(fixture.path.clone(), &context);
    settle(&mut workspace, &context);
    let inner = workspace.document.as_ref().unwrap().snapshot.entries[0].id;
    workspace.open_entry_as_archive(inner, &context);
    settle(&mut workspace, &context);
    assert_eq!(workspace.levels.depth(), 1, "{}", workspace.status);

    #[cfg(target_os = "macos")]
    let held = hold_jobs(&mut workspace);
    workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
    workspace.extraction.placement = Placement::NewDirectory;
    start_default_extraction(&mut workspace, &context);
    #[cfg(target_os = "macos")]
    {
        let request = held.try_recv().unwrap();
        let active = &workspace.operations.rows()[0];
        assert!(!active.archive.contains("inner"));
        assert!(!active.title.contains("inner"));
        assert_eq!(active.archive, archive_label(&fixture.path));
        let progress = workspace.extraction_progress_view().unwrap();
        assert!(
            !progress.destination.contains("inner"),
            "{}",
            progress.destination
        );
        assert!(workspace.detach_extraction());
        workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
        workspace.extraction.placement = Placement::NewDirectory;
        start_default_extraction(&mut workspace, &context);
        assert!(workspace.status.contains("waits"), "{}", workspace.status);
        assert!(!workspace.status.contains("inner"), "{}", workspace.status);
        workspace.cancel_extraction_job();
        held.run(&request, &context);
    }
    finish_job(&mut workspace);
    let output = fixture.directory.join("inner-extracted");
    assert!(output.is_dir(), "{}", workspace.status);
    let entries = logged(&workspace);
    assert_eq!(entries.len(), if cfg!(target_os = "macos") { 2 } else { 1 });
    for entry in entries {
        assert_eq!(entry.source.as_deref(), Some(fixture.path.as_path()));
        assert_eq!(entry.destination, None);
        let text = entry.text("now", native_path::display);
        assert!(!text.contains("inner"), "{text}");
    }
}

/// The names that a new archive will hide are the names of its inputs.
#[test]
fn a_failed_creation_with_hidden_names_is_logged_without_them() {
    use crate::activity_log::Running;
    use crate::jobs::{Reply, Task, Ticket, ViewMode};
    use arcforge_core::archive::{
        ArchivePassword, CreateOptions, InputLimits, NewArchiveEncryption, plan_new_archive_inputs,
    };

    let fixture = Fixture::new(b"unused.txt");
    for encrypt_names in [false, true] {
        let inputs = plan_new_archive_inputs(
            std::slice::from_ref(&fixture.path),
            &InputLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        let ticket = Ticket {
            generation: 1,
            request: 1,
        };
        let task = Task::Create {
            inputs: crate::new_archive::CreationPlan::Combined(Arc::new(inputs)),
            destination: fixture.directory.join("new.rar"),
            options: CreateOptions::default(),
            protection: crate::new_archive::Protection::with(NewArchiveEncryption {
                password: ArchivePassword::new("password".into()).unwrap(),
                encrypt_names,
            }),
            mode: ViewMode::Outline,
            after: None,
        };
        let mut workspace = ArchiveWorkspace::default();
        workspace.activity.running(Running::new(ticket, &task));
        let finished = workspace.activity.job_finished(&Reply {
            ticket,
            result: Err(ArchiveError::InputUnavailable {
                path: "/plans/secret.txt".into(),
                reason: "not found".into(),
            }),
        });
        workspace.status = "“secret.txt” is not there.".into();
        workspace.record_activity(finished.unwrap());
        let text = logged(&workspace)[0].text("now", native_path::display);
        assert_eq!(text.contains("secret.txt"), !encrypt_names, "{text}");
        assert!(text.contains("new.rar"), "{text}");
    }
}

#[test]
fn a_log_for_the_session_only_is_not_read_and_a_kept_one_gets_its_entries() {
    let fixture = Fixture::new(b"unused.txt");
    let settings = fixture.path.with_file_name("session-settings.json");
    let log = settings.with_file_name(activity::FILE_NAME);
    let old = ActivityEntry {
        kind: ActivityKind::Test,
        outcome: ActivityOutcome::Completed,
        source: None,
        destination: None,
        started: 1,
        finished: 2,
        summary: "From another window".into(),
        #[cfg(target_os = "macos")]
        retained: None,
        warnings: Vec::new(),
        report: String::new(),
    };
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings.clone(), &context);
    workspace.set_activity_retention(ActivityRetention::Session, &context);
    drop(workspace);
    // Another window that started before the change still writes the file.
    activity::append(&log, old, ActivityRetention::Last100).unwrap();

    let mut workspace = opened_workspace(&fixture, &context);
    workspace.load_settings(settings.clone(), &context);
    run(&mut workspace, WorkspaceCommand::TestArchive, &context);
    workspace.poll_activity();
    let session = logged(&workspace);
    assert_eq!(session.len(), 1);
    assert_eq!(session[0].kind, ActivityKind::Test);
    workspace.set_activity_retention(ActivityRetention::Last100, &context);
    drop(workspace);
    let stored = activity::load(&log).unwrap().entries;
    assert_eq!(stored, [session[0].as_ref().clone()]);

    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings, &context);
    workspace.set_activity_retention(ActivityRetention::Session, &context);
    drop(workspace);
    assert!(!log.exists());
}

/// Nobody knows then whether the user wants a log on disk.
#[test]
fn without_readable_settings_the_log_stays_as_it_is() {
    let fixture = Fixture::new(b"unused.txt");
    let settings = fixture.path.with_file_name("broken-settings.json");
    let log = settings.with_file_name(activity::FILE_NAME);
    fs::write(&settings, b"{ broken").unwrap();
    fs::write(&log, b"an older log").unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.load_settings(settings, &context);
    run(&mut workspace, WorkspaceCommand::TestArchive, &context);
    assert_eq!(logged(&workspace).len(), 1);
    drop(workspace);
    assert_eq!(fs::read(&log).unwrap(), b"an older log");
}

#[test]
fn the_log_keeps_only_as_much_as_settings_say_and_clearing_keeps_the_files() {
    let fixture = Fixture::new(b"unused.txt");
    let settings = fixture.path.with_file_name("retention-settings.json");
    let log = settings.with_file_name(activity::FILE_NAME);
    let old = |number: u64| ActivityEntry {
        kind: ActivityKind::Extract,
        outcome: ActivityOutcome::Completed,
        source: Some(fixture.path.clone()),
        destination: None,
        started: number,
        finished: number,
        summary: format!("Extraction {number}"),
        #[cfg(target_os = "macos")]
        retained: None,
        warnings: Vec::new(),
        report: String::new(),
    };
    for number in 0..150 {
        activity::append(&log, old(number), ActivityRetention::Last1000).unwrap();
    }
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings.clone(), &context);
    poll_log(&mut workspace, 150);
    workspace.set_activity_retention(ActivityRetention::Last100, &context);
    let kept = logged(&workspace);
    assert_eq!(kept.len(), 100);
    assert_eq!(kept[0].summary, "Extraction 50", "the oldest go first");
    drop(workspace);
    assert_eq!(activity::load(&log).unwrap().entries.len(), 100);

    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings, &context);
    poll_log(&mut workspace, 100);
    workspace.activity.clear();
    assert!(logged(&workspace).is_empty());
    drop(workspace);
    assert!(activity::load(&log).unwrap().entries.is_empty());
    assert!(
        fixture.path.is_file(),
        "clearing the log touches no archive"
    );
}

#[test]
fn a_damaged_log_is_set_aside_and_the_status_line_says_so() {
    let fixture = Fixture::new(b"unused.txt");
    let settings = fixture.path.with_file_name("damaged-settings.json");
    let log = settings.with_file_name(activity::FILE_NAME);
    fs::write(&log, b"{ not a log").unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings, &context);
    let started = std::time::Instant::now();
    while !workspace
        .status
        .starts_with("The activity log was damaged.")
    {
        assert!(started.elapsed() < std::time::Duration::from_secs(60));
        workspace.poll_activity();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(logged(&workspace).is_empty());
    let kept = fs::read_dir(&fixture.directory)
        .unwrap()
        .filter_map(|entry| fs::read(entry.unwrap().path()).ok())
        .any(|bytes| bytes == b"{ not a log");
    assert!(kept, "the damaged file is kept");
}
