//! Activity commands on the Mac, including saved history hidden by a filter.

use super::*;
use crate::forms::FormWindow;
use crate::tests::temporary_copies::script_alerts;
use arcforge_form::{Control, FormEvent};

fn button(workspace: &mut ArchiveWorkspace, context: &egui::Context, name: &str) -> FormEvent {
    let form = workspace.form(FormWindow::Activity, context).unwrap();
    let row = &form.pages[0].rows[0];
    let Control::Table(table) = &row.control else {
        panic!("no Activity list")
    };
    let button = table.buttons.iter().find(|it| it.title == name).unwrap();
    assert!(button.enabled, "disabled {name}");
    FormEvent::TableButton {
        row: row.key,
        button: button.key,
        item: table.selection().map(|selected| selected.key),
    }
}

fn confirm_clear(
    workspace: &mut ArchiveWorkspace,
    context: &egui::Context,
    answer: NativeAlertAnswer,
) {
    let event = button(workspace, context, "Clear Log…");
    let asked = script_alerts(workspace, &[answer]);
    workspace.apply_form_event(FormWindow::Activity, event, context);
    workspace.service_clear_log(&NoNativeParent, context);
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].default_action(), None);
    assert!(asked[0].detail.contains("damaged"));
}

fn wait(workspace: &mut ArchiveWorkspace, ready: impl Fn(&ArchiveWorkspace) -> bool) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !ready(workspace) {
        workspace.poll_activity();
        assert!(std::time::Instant::now() < until, "{}", workspace.status);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn clearing_in_memory_cannot_claim_to_delete_history_when_settings_are_unreadable() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let settings = fixture.path.with_file_name("settings.json");
    let log = settings.with_file_name(activity::FILE_NAME);
    fs::write(&settings, b"{ broken").unwrap();
    fs::write(&log, b"saved report").unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.load_settings(settings, &context);
    run(&mut workspace, WorkspaceCommand::TestArchive, &context);
    workspace.open_activity(None);
    let clear = button(&mut workspace, &context, "Clear Log…");
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(0)]);
    workspace.apply_form_event(FormWindow::Activity, clear, &context);
    workspace.service_clear_log(&NoNativeParent, &context);
    assert!(logged(&workspace).is_empty());
    assert_eq!(fs::read(&log).unwrap(), b"saved report");
    let question = &asked.lock().unwrap()[0];
    assert!(
        question.detail.contains("this session"),
        "{}",
        question.detail
    );
    assert!(workspace.status.contains("Saved history is unchanged."));
}

#[test]
fn switching_to_session_history_clears_the_damaged_copy_and_updates_the_window() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let settings = fixture.path.with_file_name("settings.json");
    let log = settings.with_file_name(activity::FILE_NAME);
    let aside = log.with_extension("damaged-1.jsonl");
    fs::write(&aside, b"set aside").unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings.clone(), &context);
    workspace.open_activity(None);
    wait(&mut workspace, |it| it.activity.can_clear());
    workspace.set_activity_retention(ActivityRetention::Session, &context);
    wait(&mut workspace, |it| !it.activity.can_clear());
    assert!(!aside.exists());
    drop(workspace);
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings, &context);
    wait(&mut workspace, |it| it.activity.revision() > 0);
    assert_eq!(workspace.activity.retention(), ActivityRetention::Session);
    assert!(!workspace.activity.can_clear());
}

#[test]
fn a_damaged_log_with_no_readable_rows_can_be_cleared_even_after_restart() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let settings = fixture.path.with_file_name("settings.json");
    let log = settings.with_file_name(activity::FILE_NAME);
    fs::write(&log, b"damaged history").unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings.clone(), &context);
    wait(&mut workspace, |it| {
        it.status.starts_with("The activity log was damaged.")
    });
    let aside = log.with_extension("damaged-1.jsonl");
    assert_eq!(fs::read(&aside).unwrap(), b"damaged history");
    workspace.open_activity(None);
    assert!(logged(&workspace).is_empty());
    confirm_clear(&mut workspace, &context, NativeAlertAnswer::Cancel);
    drop(workspace);
    assert!(aside.is_file());

    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings, &context);
    workspace.open_activity(None);
    wait(&mut workspace, |it| it.activity.revision() != 0);
    confirm_clear(&mut workspace, &context, NativeAlertAnswer::Action(0));
    drop(workspace);
    assert!(!aside.exists());
    assert!(!log.exists());
    assert!(fixture.path.is_file());
}

fn previous(path: &std::path::Path, summary: &str, kind: ActivityKind) -> ActivityEntry {
    ActivityEntry {
        kind,
        outcome: ActivityOutcome::Completed,
        source: Some(path.to_owned()),
        destination: None,
        started: 1,
        finished: 2,
        summary: summary.into(),
        warnings: Vec::new(),
        report: "verified".into(),
    }
}

#[test]
fn copy_cannot_move_to_an_older_report_when_the_writer_finishes_loading() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let settings = fixture.path.with_file_name("settings.json");
    let log = settings.with_file_name(activity::FILE_NAME);
    activity::append(
        &log,
        previous(
            &fixture.directory.join("Previous.zip"),
            "Older report",
            ActivityKind::Test,
        ),
        ActivityRetention::Last100,
    )
    .unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings, &context);
    // A report can arrive before the first poll of the log writer.
    workspace.status = "Current report".into();
    workspace.record_activity(crate::activity_log::Finished::new(
        previous(&fixture.path, "", ActivityKind::Test),
        false,
    ));
    workspace.open_activity(None);
    let event = button(&mut workspace, &context, "Copy");
    poll_log(&mut workspace, 2);
    let form = workspace.form(FormWindow::Activity, &context).unwrap();
    let Control::Table(table) = &form.pages[0].rows[0].control else {
        panic!("no Activity list")
    };
    let selected = table.selection().unwrap();
    assert!(
        selected.detail.contains("Current report"),
        "selection switched to a different report"
    );
    workspace.apply_form_event(FormWindow::Activity, event, &context);
    let text = context
        .output_mut(|out| {
            out.commands.iter().rev().find_map(|command| {
                if let egui::OutputCommand::CopyText(text) = command {
                    Some(text.clone())
                } else {
                    None
                }
            })
        })
        .unwrap();
    assert!(text.contains("Current report"));
    assert!(!text.contains("Previous.zip"));
}

#[test]
fn clearing_before_startup_history_arrives_cannot_restore_an_old_row() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let settings = fixture.path.with_file_name("settings.json");
    let log = settings.with_file_name(activity::FILE_NAME);
    activity::append(
        &log,
        previous(&fixture.path, "old", ActivityKind::Test),
        ActivityRetention::Last100,
    )
    .unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings, &context);
    // The writer reads first. Hold its notification until after Clear.
    workspace.activity.clear();
    wait(&mut workspace, |_| !log.exists());
    workspace.poll_activity();
    assert!(logged(&workspace).is_empty());
}

#[test]
fn a_failed_clear_is_reported_and_can_be_retried_without_deleting_a_folder() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let settings = fixture.path.with_file_name("settings.json");
    let log = settings.with_file_name(activity::FILE_NAME);
    activity::append(
        &log,
        previous(&fixture.path, "old", ActivityKind::Test),
        ActivityRetention::Last100,
    )
    .unwrap();
    let occupied = log.with_extension("damaged-1.jsonl");
    fs::create_dir(&occupied).unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings, &context);
    poll_log(&mut workspace, 1);
    workspace.open_activity(None);
    confirm_clear(&mut workspace, &context, NativeAlertAnswer::Action(0));
    wait(&mut workspace, |it| it.status.contains("may still contain"));
    let form = workspace.form(FormWindow::Activity, &context).unwrap();
    assert!(form.pages[0].rows[0].detail.contains("saved activity log"));
    assert!(occupied.is_dir());
    fs::remove_dir(&occupied).unwrap();
    confirm_clear(&mut workspace, &context, NativeAlertAnswer::Action(0));
    wait(&mut workspace, |it| {
        it.status == "The activity log was cleared."
    });
    assert!(!log.exists());
    let form = workspace.form(FormWindow::Activity, &context).unwrap();
    assert!(form.pages[0].rows[0].detail.is_empty());
}

#[test]
fn copy_uses_the_selection_and_copy_all_explains_it_includes_hidden_entries() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let settings = fixture.path.with_file_name("settings.json");
    let log = settings.with_file_name(activity::FILE_NAME);
    for (name, kind) in [
        ("First report", ActivityKind::Test),
        ("Second report", ActivityKind::Extract),
    ] {
        activity::append(
            &log,
            previous(&fixture.path, name, kind),
            ActivityRetention::Last100,
        )
        .unwrap();
    }
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.load_settings(settings, &context);
    poll_log(&mut workspace, 2);
    let jobs = hold_jobs(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    let request = jobs.try_recv().unwrap();
    workspace.open_activity(None);
    let form = workspace.form(FormWindow::Activity, &context).unwrap();
    let row = &form.pages[0].rows[0];
    let Control::Table(table) = &row.control else {
        panic!("no Activity list")
    };
    let filter = table
        .filters
        .iter()
        .position(|label| label == "Extract")
        .unwrap();
    let event = FormEvent::Filter {
        row: row.key,
        filter,
    };
    workspace.apply_form_event(FormWindow::Activity, event, &context);
    let form = workspace.form(FormWindow::Activity, &context).unwrap();
    let row = &form.pages[0].rows[0];
    let Control::Table(table) = &row.control else {
        panic!("no Activity list")
    };
    assert_eq!(table.rows.len(), 1);
    for word in ["Copy All", "paths", "hidden"] {
        assert!(row.detail.contains(word), "{}", row.detail);
    }
    for name in ["Copy", "Copy All"] {
        let event = button(&mut workspace, &context, name);
        workspace.apply_form_event(FormWindow::Activity, event, &context);
        let text = context
            .output_mut(|out| {
                out.commands.iter().rev().find_map(|command| {
                    if let egui::OutputCommand::CopyText(text) = command {
                        Some(text.clone())
                    } else {
                        None
                    }
                })
            })
            .unwrap();
        assert!(text.contains("Second report"));
        assert_eq!(text.contains("First report"), name == "Copy All");
        assert!(!text.contains("Running"));
    }
    confirm_clear(&mut workspace, &context, NativeAlertAnswer::Cancel);
    assert_eq!(logged(&workspace).len(), 2);
    assert_eq!(
        workspace.form(FormWindow::Activity, &context).unwrap(),
        form
    );
    confirm_clear(&mut workspace, &context, NativeAlertAnswer::Action(0));
    assert!(logged(&workspace).is_empty());
    assert!(!request.cancel.is_cancelled());
    jobs.run(&request, &context);
    finish_job(&mut workspace);
    drop(workspace);
    let entries = activity::load(&log).unwrap().entries;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].kind, ActivityKind::Test);
    assert_eq!(entries[0].outcome, ActivityOutcome::Completed);
}
