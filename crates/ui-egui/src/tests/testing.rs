//! File > Test Archive reads every entry and reports what it found (#45,
//! #190, #191).

use super::*;
use std::fs::OpenOptions;
use std::io::Write as _;

use crate::{AlertKind, Dismiss};

/// An archive whose `docs/b.txt` no longer matches its CRC.
fn damaged_fixture() -> Fixture {
    let fixture = Fixture::new(b"unused.txt");
    let mut bytes = stored_zip_entries(&[
        (b"docs/a.txt", b"first file\n"),
        (b"docs/b.txt", b"second file\n"),
        (b"c.txt", b"third file\n"),
    ]);
    let name = b"docs/b.txt";
    let data = bytes
        .windows(name.len())
        .position(|window| window == name)
        .unwrap()
        + name.len();
    bytes[data] ^= 0x20;
    fs::write(&fixture.path, bytes).unwrap();
    fixture
}

fn recorded_alerts(
    workspace: &mut ArchiveWorkspace,
    answer: NativeAlertAnswer,
) -> std::sync::Arc<std::sync::Mutex<Vec<NativeAlert>>> {
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorder = asked.clone();
    workspace.set_native_alerts(Box::new(move |alert, _| {
        recorder.lock().unwrap().push(alert);
        Box::pin(std::future::ready(answer.clone()))
    }));
    asked
}

#[test]
fn an_intact_archive_uses_the_platform_completion_report() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let asked = recorded_alerts(&mut workspace, NativeAlertAnswer::Cancel);
    assert!(workspace.toolbar_state().can_test);
    let original = fs::read(&fixture.path).unwrap();

    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    assert!(!workspace.toolbar_state().can_test, "one test at a time");
    assert!(workspace.toolbar_state().can_cancel);
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);

    assert_eq!(
        workspace.status,
        "Tested “fixture.zip”: the entry is intact."
    );
    assert!(workspace.error.is_none());
    if cfg!(target_os = "macos") {
        let alerts = asked.lock().unwrap();
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].question, "The entry in “fixture.zip” is intact.");
        assert_eq!(alerts[0].kind, AlertKind::Question);
        assert_eq!(alerts[0].dismiss, Dismiss::Ok);
        assert!(alerts[0].actions.is_empty());
        assert!(alerts[0].details.is_none());
    } else {
        assert!(asked.lock().unwrap().is_empty());
    }
    assert_eq!(
        workspace.test_verdict(0),
        Some(&arcforge_core::archive::EntryVerdict::Verified { bytes: 16 })
    );
    assert_eq!(
        fs::read(&fixture.path).unwrap(),
        original,
        "a test only reads"
    );
    assert!(workspace.toolbar_state().can_test);
}

#[test]
fn damaged_entries_are_reported_in_an_error_alert_that_can_select_them() {
    let fixture = damaged_fixture();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let asked = recorded_alerts(&mut workspace, NativeAlertAnswer::Action(0));
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.status,
        "Tested “fixture.zip”: 1 damaged entry · 2 intact"
    );

    workspace.service_native_picker(&NoNativeParent, &context);
    let alert = asked.lock().unwrap()[0].clone();
    assert_eq!(alert.question, "“fixture.zip” has a damaged entry.");
    assert!(
        alert.detail.starts_with("2 other entries are intact."),
        "{}",
        alert.detail
    );
    assert_eq!(alert.kind, AlertKind::Error);
    assert_eq!(alert.dismiss, Dismiss::Ok);
    assert_eq!(alert.default_action(), None, "OK is the default");
    let label = if cfg!(windows) {
        "Select damaged entries"
    } else {
        "Select Damaged Entries"
    };
    assert_eq!(alert.actions[0].label, label);
    let details = alert.details.unwrap();
    assert!(details.starts_with("docs/b.txt: "), "{details}");

    // The answer selects the damaged entry and opens its folder.
    let damaged = workspace
        .document
        .as_ref()
        .unwrap()
        .snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == "docs/b.txt")
        .unwrap()
        .id;
    assert_eq!(
        workspace.selected_entries,
        std::collections::BTreeSet::from([damaged])
    );
    assert_eq!(workspace.selected, Some(damaged));
    assert!(workspace.expanded_folders.contains("docs/"));
    finish_job(&mut workspace);
    assert!(
        crate::testing::verdict_text(workspace.test_verdict(damaged).unwrap())
            .starts_with("Damaged: ")
    );
}

#[test]
fn a_result_is_dropped_when_the_archive_is_opened_again() {
    let fixture = damaged_fixture();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    assert!(workspace.test_verdict(0).is_some());
    let alert = workspace.test_alert().expect("the damage is reported");

    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    assert!(
        workspace.test_verdict(0).is_none(),
        "bound to the tested generation"
    );
    let finding = crate::testing::Finding {
        generation: workspace.generation - 1,
        alert,
        select: vec![0],
    };
    workspace.select_tested(&finding, &context);
    assert!(workspace.selected_entries.is_empty());
    assert!(
        workspace.status.contains("no longer applies"),
        "{}",
        workspace.status
    );
}

#[test]
fn a_changed_file_fails_the_test_and_marks_the_source_changed() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let mut appended = OpenOptions::new().append(true).open(&fixture.path).unwrap();
    appended.write_all(b"more").unwrap();
    drop(appended);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    assert!(workspace.source_changed);
    assert_eq!(
        workspace.status,
        "The test stopped: “fixture.zip” changed on disk."
    );
    assert!(workspace.test_verdict(0).is_none());
}

#[test]
fn a_recovered_listing_can_be_tested_and_is_never_called_intact() {
    let fixture = Fixture::new(b"unused.txt");
    let bytes = stored_zip_entries(&[(b"a.txt", b"first\n"), (b"b.txt", b"second\n")]);
    let directory = bytes
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .unwrap();
    fs::write(&fixture.path, &bytes[..directory]).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let failed = match workspace.open_failure.take() {
        Some(crate::open_failure::Pending::Ask(failed)) => failed,
        _ => panic!("the cut-off file asks to scan"),
    };
    workspace.answer_open_failure(
        &failed,
        Some(crate::open_failure::FailureAction::ScanEntries),
        &context,
    );
    finish_job(&mut workspace);
    assert!(
        workspace.toolbar_state().can_test,
        "a recovered listing offers Test"
    );
    assert!(!workspace.toolbar_state().can_save);

    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    assert!(
        workspace
            .status
            .starts_with("Tested “fixture.zip”: all 2 recovered entries are intact · "),
        "{}",
        workspace.status
    );
    assert!(
        workspace.status.contains("still damaged"),
        "{}",
        workspace.status
    );
    assert!(workspace.test_alert().is_none());
}

#[test]
fn cancel_stops_the_test_and_says_so() {
    // Enough entries that the worker is still checking the archive's
    // directory when Cancel arrives, a few instructions after the request:
    // the whole test takes hundreds of milliseconds.
    let names: Vec<String> = (0..20_000)
        .map(|index| format!("dir/{index:05}.txt"))
        .collect();
    let entries: Vec<(&[u8], &[u8])> = names
        .iter()
        .map(|name| (name.as_bytes(), b"some stored text\n".as_slice()))
        .collect();
    let fixture = Fixture::new(b"unused.txt");
    fs::write(&fixture.path, stored_zip_entries(&entries)).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let asked = recorded_alerts(&mut workspace, NativeAlertAnswer::Cancel);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    workspace.dispatch_command(WorkspaceCommand::CancelOperation, &context);
    assert!(
        !workspace.toolbar_state().can_cancel,
        "cancellation was requested"
    );
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert_eq!(workspace.status, "The test of “fixture.zip” was cancelled.");
    assert!(
        asked.lock().unwrap().is_empty(),
        "a cancelled test reports nothing"
    );
    assert!(workspace.test_verdict(0).is_none());
    assert!(workspace.toolbar_state().can_test);
}

#[test]
fn a_native_test_report_blocks_archive_input_until_answered() {
    let fixture = damaged_fixture();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let completion = std::rc::Rc::new(std::cell::RefCell::new(None));
    let presenter_completion = completion.clone();
    workspace.set_native_alerts(Box::new(move |_, _| {
        crate::answer_from_callback(|callback| {
            *presenter_completion.borrow_mut() = Some(callback);
            Ok(())
        })
    }));
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(completion.borrow().is_some(), "the report is waiting");

    let intact = RowKey::Entry(2);
    workspace.select_row_key(&intact, egui::Modifiers::NONE, &context);
    assert!(
        workspace.selected_entries.is_empty(),
        "the report blocks row clicks"
    );
    workspace.dispatch_command(WorkspaceCommand::SelectAll, &context);
    assert!(
        workspace.selected_entries.is_empty(),
        "the report blocks commands"
    );
    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    assert!(
        workspace.document.is_some(),
        "the report keeps the archive open"
    );
    assert!(
        workspace.hold_window_close(),
        "the report keeps its parent open"
    );
    let another = Fixture::new(b"other.txt");
    workspace.open(another.path.clone(), &context);
    assert!(workspace.current.is_none(), "opening another archive waits");
    assert!(!workspace.toolbar_state().can_test);

    completion.borrow_mut().take().unwrap()(NativeAlertAnswer::Action(0));
    workspace.service_native_picker(&NoNativeParent, &context);
    assert_eq!(
        workspace.selected_entries,
        std::collections::BTreeSet::from([1])
    );
    assert!(workspace.expanded_folders.contains("docs/"));
    finish_job(&mut workspace);
    workspace.select_row_key(&intact, egui::Modifiers::NONE, &context);
    assert_eq!(
        workspace.selected_entries,
        std::collections::BTreeSet::from([2])
    );
    assert!(!workspace.hold_window_close());
}
