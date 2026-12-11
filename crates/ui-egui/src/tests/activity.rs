//! What the window's operations leave in the activity log (#147).

use std::collections::VecDeque;

use arcforge_core::activity::{
    self, ActivityEntry, ActivityKind, ActivityOutcome, ActivityRetention,
};

use super::*;
use crate::{PasswordAnswer, Zeroizing};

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
    assert_eq!(workspace.activity.linked(&workspace.status), Some(2));
    assert_eq!(workspace.activity.linked("Something else"), None);
}

#[test]
fn a_canceled_operation_is_logged_as_canceled() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let (worker, requests, replies) = Worker::test_channels();
    workspace.worker = Some(worker);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    let request = requests.try_recv().expect("the test was submitted");
    let report: crate::jobs::ReportProgress = std::sync::Arc::new(|_| {});
    let result = crate::jobs::execute(&request, &report);
    replies
        .send(crate::jobs::Reply {
            ticket: request.ticket,
            result,
        })
        .unwrap();
    finish_job(&mut workspace);
    let entries = logged(&workspace);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].kind, ActivityKind::Test);
    assert_eq!(entries[0].outcome, ActivityOutcome::Canceled);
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
    let mut text: Vec<String> = entries.iter().map(|entry| entry.text("now")).collect();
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
