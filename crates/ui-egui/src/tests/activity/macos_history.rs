//! Activity commands on the Mac, including saved history hidden by a filter.

use super::*;
use crate::forms::FormWindow;
use crate::tests::temporary_copies::script_alerts;
use arcforge_form::{Control, FormEvent};

struct Finder(std::sync::mpsc::Sender<Vec<PathBuf>>);

impl crate::Desktop for Finder {
    fn reveal(&self, path: &std::path::Path) -> Result<(), String> {
        self.reveal_files(&[path.to_owned()])
    }

    fn reveal_files(&self, paths: &[PathBuf]) -> Result<(), String> {
        self.0.send(paths.to_vec()).unwrap();
        Ok(())
    }

    fn system(&self) -> String {
        "Test".into()
    }

    fn trash(&self, _: Option<raw_window_handle::RawWindowHandle>) -> crate::TrashFile {
        Box::new(|_| panic!("the report cannot move files"))
    }
}

fn finder_selection(workspace: &mut ArchiveWorkspace, context: &egui::Context) -> Vec<PathBuf> {
    let (send, receive) = std::sync::mpsc::channel();
    workspace.set_desktop(Arc::new(Finder(send)));
    workspace.open_activity(None);
    let event = button(workspace, context, "Show in Finder");
    workspace.apply_form_event(FormWindow::Activity, event, context);
    receive
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap()
}

#[test]
fn the_download_mark_warning_reveals_only_the_files_kept_by_that_job() {
    use arcforge_core::archive::{DownloadMarkOutcome, GuessedName};
    const WARNING: &str = "this volume cannot store the download mark";
    for (guessed, replaced, tracked) in [
        (false, false, true),
        (true, false, true),
        (false, true, true),
        (false, false, false),
    ] {
        let fixture = Fixture::new(b"note.txt");
        let archive = fs::read(&fixture.path).unwrap();
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        let jobs = hold_jobs(&mut workspace);
        let folder = fixture.directory.join("out");
        let path = folder.join("note.txt");
        workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
        workspace.extraction.placement = Placement::NewDirectory;
        workspace.extraction.name_input = "out".into();
        workspace.extraction.destination = folder.clone();
        start_default_extraction(&mut workspace, &context);
        let request = jobs.try_recv().unwrap();
        let progress: crate::jobs::ReportProgress = Arc::new(|_| {});
        let Ok(Completed::Extraction(mut report)) = crate::jobs::execute(&request, &progress)
        else {
            panic!("expected a completed extraction");
        };
        assert!(report.is_complete());
        assert_eq!(fs::read(&path).unwrap(), b"Fixture preview\n");
        // Inject just the destination's inability to store the attribute.
        // Leave the worker's real file identity and output paths intact.
        report.download_mark = DownloadMarkOutcome::NotStored;
        report.warnings.push(WARNING.into());
        if !tracked {
            report.retained = None;
        }
        if guessed {
            report.guessed_names.push(GuessedName {
                entry_id: 0,
                path: "note.txt".into(),
                encoding: None,
                two_names: false,
            });
        }
        jobs.send(Reply {
            ticket: request.ticket,
            result: Ok(Completed::Extraction(report)),
        });
        finish_job(&mut workspace);
        let (send, receive) = std::sync::mpsc::channel();
        workspace.set_desktop(Arc::new(Finder(send)));
        let index = 1 + usize::from(guessed);
        let answer = if tracked {
            NativeAlertAnswer::Action(index)
        } else {
            NativeAlertAnswer::Cancel
        };
        let asked = script_alerts(&mut workspace, &[answer]);
        if replaced {
            fs::rename(&path, folder.join("Original.txt")).unwrap();
            fs::write(&path, b"another file").unwrap();
        }
        workspace.service_native_picker(&NoNativeParent, &context);
        let alerts = asked.lock().unwrap();
        assert_eq!(alerts.len(), 1);
        let alert = &alerts[0];
        assert_eq!(alert.kind, crate::lifecycle::AlertKind::Warning);
        assert!(alert.question.contains("warning"), "{}", alert.question);
        assert!(alert.detail.contains("cannot store the download mark"));
        assert_eq!(alert.actions[0].label, "Copy Destination");
        if guessed {
            assert_eq!(alert.actions[1].label, "Choose Encoding…");
        }
        assert_eq!(alert.actions.len(), index + usize::from(tracked));
        if tracked {
            assert_eq!(alert.actions[index].label, "Show in Finder");
        }
        assert!(!workspace.extraction.open);
        assert_eq!(logged(&workspace)[0].warnings, [WARNING]);
        if replaced {
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !workspace.status.contains("extracted files have changed") {
                workspace.poll_help();
                assert!(std::time::Instant::now() < until, "{}", workspace.status);
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            assert!(receive.try_recv().is_err());
            assert_eq!(fs::read(&path).unwrap(), b"another file");
        } else if tracked {
            let shown = receive
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            assert_eq!(shown.as_slice(), std::slice::from_ref(&path));
            assert_eq!(finder_selection(&mut workspace, &context), shown);
            assert_eq!(fs::read(&path).unwrap(), b"Fixture preview\n");
        } else {
            assert!(receive.try_recv().is_err());
        }
        assert_eq!(fs::read(&fixture.path).unwrap(), archive);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum LastWrite {
    Complete,
    Partial,
    Replace,
}

fn check_extracted_files(last: LastWrite) {
    use arcforge_core::archive::ConflictChoice;
    let fixture = Fixture::new(b"unused.txt");
    let settings = fixture.directory.join("settings.json");
    let third = vec![b'x'; 1024 * 1024];
    let source = stored_zip_entries(&[
        (b"Lake.txt", b"first"),
        (b"Blue.txt", b"second"),
        (b"Light.txt", &third),
    ]);
    fs::write(&fixture.path, &source).unwrap();
    let folder = fixture.directory.join("Projects");
    fs::create_dir(&folder).unwrap();
    let light = folder.join("Light.txt");
    if last == LastWrite::Replace {
        fs::write(&light, b"prior").unwrap();
    } else {
        fs::write(folder.join("Lake.txt"), b"prior").unwrap();
    }
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.load_settings(settings.clone(), &context);
    let jobs = hold_jobs(&mut workspace);
    workspace.review_extraction_parent(ExtractionScope::All, folder.clone(), false);
    workspace.extraction.placement = Placement::ExistingDirectory;
    workspace.extraction_defaults.files = if last == LastWrite::Replace {
        ConflictChoice::Replace
    } else {
        ConflictChoice::KeepBoth
    };
    start_default_extraction(&mut workspace, &context);
    let request = jobs.try_recv().expect("the extraction was submitted");
    let stop = request.cancel.clone();
    let progress: crate::jobs::ReportProgress = Arc::new(move |step| {
        if last != LastWrite::Complete
            && matches!(step, crate::jobs::JobProgress::Extraction(step)
                if step.completed_entries == 2 && step.bytes_written > 11)
        {
            stop.cancel();
        }
    });
    let result = crate::jobs::execute(&request, &progress);
    let Ok(Completed::Extraction(report)) = &result else {
        panic!("no report");
    };
    let mut expected = vec![folder.join("Lake.txt"), folder.join("Blue.txt")];
    if last != LastWrite::Replace {
        assert_eq!(fs::read(&expected[0]).unwrap(), b"prior");
        expected[0] = folder.join("Lake 2.txt");
        expected.push(light.clone());
    }
    assert_eq!(fs::read(&expected[0]).unwrap(), b"first");
    assert_eq!(fs::read(&expected[1]).unwrap(), b"second");
    if last == LastWrite::Complete {
        assert_eq!(report.status, ExtractionStatus::Completed);
        assert_eq!(fs::read(&light).unwrap(), third);
    } else {
        assert_eq!(report.status, ExtractionStatus::Cancelled);
        let incomplete = report.incomplete.as_ref().unwrap();
        assert!(incomplete.bytes_written > 0 && incomplete.bytes_written < third.len() as u64);
        assert_eq!(incomplete.replacing, last == LastWrite::Replace);
        if incomplete.replacing {
            assert_eq!(fs::read(&light).unwrap(), b"prior");
            assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
        } else {
            assert_eq!(
                fs::metadata(&light).unwrap().len(),
                incomplete.bytes_written
            );
        }
    }
    jobs.send(Reply {
        ticket: request.ticket,
        result,
    });
    finish_job(&mut workspace);
    workspace.poll();
    let entries = logged(&workspace);
    let entry = &entries[0];
    if last == LastWrite::Replace {
        assert!(
            entry.report.contains("Replacement stopped"),
            "{}",
            entry.report
        );
        assert!(!entry.report.contains("Incomplete file: Light.txt"));
    } else if last == LastWrite::Partial {
        assert!(entry.report.contains("Incomplete file: Light.txt"));
    }
    assert_eq!(finder_selection(&mut workspace, &context), expected);
    assert!(entry.report.contains("Blue.txt"));
    drop(workspace);
    let mut again = ArchiveWorkspace::default();
    again.load_settings(settings, &context);
    poll_log(&mut again, 1);
    assert_eq!(finder_selection(&mut again, &context), expected);
    // Neither a link to the same directory nor a new owner at one name
    // authorizes Finder to show a different set, even after a restart.
    let moved = folder.with_file_name("Moved");
    fs::rename(&folder, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &folder).unwrap();
    let selection = logged(&again)[0].retained.clone().unwrap();
    assert!(selection.files(&folder).is_none());
    fs::remove_file(&folder).unwrap();
    fs::rename(&moved, &folder).unwrap();
    fs::rename(&expected[1], folder.join("Earlier.txt")).unwrap();
    fs::write(&expected[1], b"second").unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    again.set_desktop(Arc::new(Finder(send)));
    let event = button(&mut again, &context, "Show in Finder");
    again.apply_form_event(FormWindow::Activity, event, &context);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !again.status.contains("extracted files have changed") {
        assert!(receive.try_recv().is_err(), "showed a different file");
        assert!(std::time::Instant::now() < until, "{}", again.status);
        again.poll_help();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(fs::read(&fixture.path).unwrap(), source);
}

#[test]
fn finder_selects_completed_outputs_and_the_partial_new_file() {
    check_extracted_files(LastWrite::Partial);
}

#[test]
fn a_removed_bad_member_does_not_cost_an_entire_finder_selection() {
    let fixture = Fixture::new(b"unused.txt");
    let names = (0..500)
        .map(|i| format!("entry-{i:03}.txt"))
        .collect::<Vec<_>>();
    let mut files = names
        .iter()
        .map(|name| (name.as_bytes(), b"ok".as_slice()))
        .collect::<Vec<_>>();
    files.push((b"last.txt", b"damaged"));
    let mut source = stored_zip_entries(&files);
    let start = source
        .windows(7)
        .position(|bytes| bytes == b"damaged")
        .unwrap();
    source[start] ^= 1;
    fs::write(&fixture.path, source).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
    workspace.extraction.placement = Placement::NewDirectory;
    start_default_extraction(&mut workspace, &context);
    finish_job(&mut workspace);
    let ExtractionState::Finished(Ok(report)) = &workspace.extraction.state else {
        panic!("no result: {}", workspace.status);
    };
    assert_eq!(report.files_written, 500);
    assert_eq!(report.unread(), 1);
    assert!(report.incomplete.is_none());
    let selected = finder_selection(&mut workspace, &context);
    assert_eq!(selected.len(), 500);
    for (path, name) in selected.iter().zip(names) {
        assert_eq!(path.file_name().unwrap(), name.as_str());
    }
}

#[test]
fn a_bad_checksum_and_a_deliberate_skip_leave_different_records() {
    use arcforge_core::archive::ConflictChoice;
    let fixture = Fixture::new(b"unused.txt");
    let mut source = stored_zip_entries(&[
        (b"Lake.txt", b"first"),
        (b"Skip.txt", b"second"),
        (b"Light.txt", b"damaged"),
        (b"Blue.txt", b"fourth"),
    ]);
    let start = source
        .windows(7)
        .position(|bytes| bytes == b"damaged")
        .unwrap();
    source[start] ^= 1;
    fs::write(&fixture.path, &source).unwrap();
    let folder = fixture.directory.join("Projects");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("Skip.txt"), b"previous").unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.review_extraction_parent(ExtractionScope::All, folder.clone(), false);
    workspace.extraction.placement = Placement::ExistingDirectory;
    workspace.extraction_defaults.files = ConflictChoice::Skip;
    start_default_extraction(&mut workspace, &context);
    finish_job(&mut workspace);
    let ExtractionState::Finished(Ok(report)) = &workspace.extraction.state else {
        panic!("no result: {}", workspace.status);
    };
    assert_eq!(
        crate::extraction_report::heading(report),
        "Some files were not extracted"
    );
    assert_eq!(report.unread(), 1);
    assert_eq!(report.left_out(), 1);
    let entries = logged(&workspace);
    assert_eq!(entries.len(), 1);
    let entry = &entries[0];
    assert_eq!(entry.outcome, ActivityOutcome::Warnings);
    assert!(
        entry.report.contains("Skip.txt (chosen)"),
        "{}",
        entry.report
    );
    assert!(
        entry.report.contains("Light.txt (the data is damaged)"),
        "{}",
        entry.report
    );
    assert!(
        entry.warnings.iter().any(|line| line.contains("Light.txt")),
        "{:?}",
        entry.warnings
    );
    let kept = [folder.join("Lake.txt"), folder.join("Blue.txt")];
    assert_eq!(finder_selection(&mut workspace, &context), kept);
    assert_eq!(fs::read(&fixture.path).unwrap(), source);
    assert_eq!(fs::read(&kept[0]).unwrap(), b"first");
    assert_eq!(fs::read(&kept[1]).unwrap(), b"fourth");
    assert_eq!(fs::read(folder.join("Skip.txt")).unwrap(), b"previous");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
}

#[test]
fn finder_selects_the_written_names_after_keep_both() {
    check_extracted_files(LastWrite::Complete);
}

#[test]
fn finder_does_not_adopt_a_substitute_during_the_next_write() {
    let fixture = Fixture::new(b"unused.txt");
    let second = vec![b'x'; 256 * 1024];
    let source = stored_zip_entries(&[(b"a.txt", b"mine"), (b"b.txt", &second)]);
    fs::write(&fixture.path, &source).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let jobs = hold_jobs(&mut workspace);
    workspace.review_extraction_parent(ExtractionScope::All, fixture.directory.clone(), false);
    workspace.extraction.placement = Placement::NewDirectory;
    workspace.extraction.name_input = "out".into();
    workspace.extraction.destination = fixture.directory.join("out");
    start_default_extraction(&mut workspace, &context);
    let request = jobs.try_recv().unwrap();
    let folder = fixture.directory.join("out");
    let first = folder.join("a.txt");
    let saved = folder.join("mine.txt");
    let progress: crate::jobs::ReportProgress = Arc::new(move |step| {
        if matches!(step, crate::jobs::JobProgress::Extraction(step) if step.completed_entries == 1)
            && first.is_file()
            && !saved.exists()
        {
            fs::rename(&first, &saved).unwrap();
            fs::write(&first, b"else").unwrap();
        }
    });
    let result = crate::jobs::execute(&request, &progress);
    let Ok(Completed::Extraction(report)) = &result else {
        panic!("no result");
    };
    assert_eq!(fs::read(folder.join("mine.txt")).unwrap(), b"mine");
    assert_eq!(fs::read(folder.join("a.txt")).unwrap(), b"else");
    assert_eq!(fs::read(folder.join("b.txt")).unwrap(), second);
    assert!(report.retained.as_ref().unwrap().files(&folder).is_none());
}

#[test]
fn finder_omits_the_original_after_an_interrupted_replacement() {
    check_extracted_files(LastWrite::Replace);
}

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
        retained: None,
        started: 1,
        finished: 2,
        summary: summary.into(),
        warnings: Vec::new(),
        report: "verified".into(),
    }
}

#[test]
fn the_surviving_document_can_copy_the_only_report_after_close() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let settings = fixture.path.with_file_name("settings.json");
    let log = settings.with_file_name(activity::FILE_NAME);
    let mut first = ArchiveWorkspace::default();
    first.load_settings(settings.clone(), &context);
    let mut closing = ArchiveWorkspace::default();
    closing.share_activity_with(&mut first, &context);
    closing.load_settings(settings, &context);
    let mut canceled = previous(&fixture.path, "", ActivityKind::Extract);
    canceled.outcome = ActivityOutcome::Canceled;
    canceled.report = "Incomplete file: 03.raw\n65113 bytes written to this file".into();
    closing.status = "Extraction canceled".into();
    closing.record_activity(crate::activity_log::Finished::new(canceled, false));
    let expected = logged(&closing);
    drop(closing);
    first.open_activity(None);
    assert_eq!(logged(&first), expected);
    assert_eq!(first.activity.linked("Extraction canceled"), None);
    let event = button(&mut first, &context, "Copy");
    first.apply_form_event(FormWindow::Activity, event, &context);
    assert!(context.output_mut(|out| {
        out.commands.iter().any(|command|
        matches!(command, egui::OutputCommand::CopyText(text) if text.contains("65113 bytes"))
    )
    }));
    let visible = logged(&first);
    assert_eq!(visible.len(), 1);
    assert!(visible[0].report.contains("65113 bytes"));
    drop(first);
    assert_eq!(
        activity::load(&log).unwrap().entries,
        [expected[0].as_ref().clone()]
    );
}

#[test]
fn clear_in_another_window_does_not_restore_stale_rows_or_reuse_keys() {
    let fixture = Fixture::new(b"unused.txt");
    let mut first = ArchiveWorkspace::default();
    let mut other = ArchiveWorkspace::default();
    let context = egui::Context::default();
    other.share_activity_with(&mut first, &context);
    for window in [&mut first, &mut other] {
        window.status = "Test complete".into();
        window.record_activity(crate::activity_log::Finished::new(
            previous(&fixture.path, "", ActivityKind::Test),
            false,
        ));
    }
    let old = first.activity.linked("Test complete").unwrap();
    let new = other.activity.linked("Test complete").unwrap();
    assert_ne!(old, new);
    first.poll_activity();
    assert_eq!(logged(&first).len(), 2);
    assert_eq!(first.activity.linked("Test complete"), Some(old));
    let before = other.activity.revision();
    other.open_activity(None);
    let copy = button(&mut other, &context, "Copy");
    let all = button(&mut other, &context, "Copy All");
    first.activity.clear();
    for event in [copy, all] {
        other.apply_form_event(FormWindow::Activity, event, &context);
    }
    assert!(!context.output_mut(|out| {
        out.commands.iter().any(|command|
        matches!(command, egui::OutputCommand::CopyText(text) if text.contains("Test complete"))
    )
    }));
    assert!(other.activity.revision() > before);
    assert!(logged(&other).is_empty());
    assert_eq!(other.activity.linked("Test complete"), None);
    other.record_activity(crate::activity_log::Finished::new(
        previous(&fixture.path, "", ActivityKind::Test),
        true,
    ));
    first.poll_activity();
    assert_eq!(logged(&first).len(), 1);
    assert!(first.activity.entry(old).is_none());
    assert!(first.activity.entry(new).is_none());
    assert!(!logged(&first)[0].summary.contains("Test complete"));
    assert!(first.activity.session_only());
}

#[test]
fn a_second_clear_question_cannot_remove_a_new_report() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut first = ArchiveWorkspace::default();
    let mut other = ArchiveWorkspace::default();
    other.share_activity_with(&mut first, &context);
    first.status = "Before".into();
    first.record_activity(crate::activity_log::Finished::new(
        previous(&fixture.path, "", ActivityKind::Test),
        false,
    ));
    for window in [&mut first, &mut other] {
        window.open_activity(None);
        let event = button(window, &context, "Clear Log…");
        script_alerts(window, &[NativeAlertAnswer::Action(0)]);
        window.apply_form_event(FormWindow::Activity, event, &context);
    }
    first.service_clear_log(&NoNativeParent, &context);
    assert!(logged(&first).is_empty());
    first.status = "After".into();
    first.record_activity(crate::activity_log::Finished::new(
        previous(&fixture.path, "", ActivityKind::Extract),
        false,
    ));
    other.service_clear_log(&NoNativeParent, &context);
    assert!(other.status.contains("changed"));
    assert_eq!(logged(&other)[0].summary, "After");
    first.poll_activity();
    assert_eq!(logged(&first), logged(&other));
}

#[test]
fn unreadable_settings_cannot_join_a_siblings_disk_writer() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut first = ArchiveWorkspace::default();
    let mut other = ArchiveWorkspace::default();
    let settings = fixture.path.with_file_name("settings.json");
    let log = settings.with_file_name(activity::FILE_NAME);
    first.load_settings(settings.clone(), &context);
    wait(&mut first, |it| it.activity.revision() > 0);
    fs::write(&settings, b"{ broken").unwrap();
    other.share_activity_with(&mut first, &context);
    other.load_settings(settings, &context);
    assert!(other.activity.session_only());
    other.record_activity(crate::activity_log::Finished::new(
        previous(&fixture.path, "", ActivityKind::Test),
        false,
    ));
    drop(other);
    first.poll_activity();
    assert!(logged(&first).is_empty());
    drop(first);
    assert!(!log.exists());
}

#[test]
fn a_late_reset_cannot_persist_another_windows_session_reports() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let path = fixture.directory.join("settings.json");
    let log = path.with_file_name(activity::FILE_NAME);
    let mut settings = Settings::default();
    settings.set_appearance(Appearance::Dark);
    settings.save(&path).unwrap();
    let mut first = ArchiveWorkspace::default();
    first.load_settings(path.clone(), &context);
    let mut other = ArchiveWorkspace::default();
    other.share_activity_with(&mut first, &context);
    other.load_settings(path.clone(), &context);
    script_alerts(&mut first, &[NativeAlertAnswer::Action(0)]);
    first.reset_settings_dialog = Some(crate::preferences::ResetSettingsDialog::default());
    first.service_reset_settings(&NoNativeParent, &context);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while Settings::load(&path).unwrap().appearance() != Appearance::System {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    other.set_activity_retention(ActivityRetention::Session, &context);
    other.settings_saver = None;
    other.record_activity(crate::activity_log::Finished::new(
        previous(&fixture.path, "", ActivityKind::Test),
        false,
    ));
    settle_settings_reset(&mut first, &context);
    first.poll_activity();
    assert_eq!(first.activity.retention(), ActivityRetention::Session);
    assert_eq!(logged(&first).len(), 1);
    drop(other);
    drop(first);
    assert_eq!(
        Settings::load(&path).unwrap().activity_retention(),
        ActivityRetention::Session
    );
    assert!(!log.exists());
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
