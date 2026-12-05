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

#[test]
fn inspector_sha256_reads_the_complete_selected_file_beyond_preview_size() {
    let fixture = Fixture::new(b"unused.txt");
    let payload = vec![b'a'; jobs::DESKTOP_PREVIEW_BYTES as usize + 1];
    let original = stored_zip_entries(&[(b"a.bin", &payload), (b"b.txt", b"unrelated")]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row(0, egui::Modifiers::NONE);
    let entry = workspace
        .hashable_selection()
        .expect("saved regular member");

    workspace.run_menu_command(
        MenuCommand::ShowChecksum(ChecksumAlgorithm::Sha256),
        &context,
    );
    workspace.start_entry_hash(entry, &context);
    assert!(workspace.toolbar_state().can_cancel);
    // A debug build hashes the 25 MiB member in about 3 seconds on an idle
    // machine, so the default 10-second wait fails on a loaded one.
    finish_job_with_timeout(&mut workspace, std::time::Duration::from_secs(120));

    assert_eq!(
        workspace
            .entry_hash(entry)
            .and_then(|result| result.sha256.as_deref()),
        Some("333c085aa86d99197c17caa2a911eff4d8abe8632034389be18974a0a8436038")
    );
    assert!(workspace.test_verdict(entry).is_none());
    workspace.select_row(1, egui::Modifiers::NONE);
    assert!(workspace.entry_hash(entry).is_none());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn inspector_sha256_reports_a_damaged_entry_without_offering_a_digest() {
    let fixture = damaged_fixture();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_view(ViewMode::FlatList, &context);
    finish_job(&mut workspace);
    workspace.select_row(1, egui::Modifiers::NONE);
    let entry = workspace
        .hashable_selection()
        .expect("saved regular member");

    workspace.start_entry_hash(entry, &context);
    finish_job(&mut workspace);

    let result = workspace.entry_hash(entry).expect("a failed entry report");
    assert!(result.verdict.damaged());
    assert_eq!(result.sha256, None);
}

#[test]
fn inspector_sha256_stop_cancels_the_worker_and_leaves_no_digest() {
    let fixture = Fixture::new(b"a.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row(0, egui::Modifiers::NONE);
    let entry = workspace
        .hashable_selection()
        .expect("saved regular member");
    let (worker, requests, replies) = Worker::test_channels();
    workspace.worker = Some(worker);

    workspace.start_entry_hash(entry, &context);
    let request = requests.try_recv().expect("SHA-256 request");
    workspace.cancel();
    assert!(request.cancel.is_cancelled());
    assert!(!workspace.toolbar_state().can_cancel);
    replies
        .send(Reply {
            ticket: request.ticket,
            result: Err(ArchiveError::Cancelled),
        })
        .unwrap();
    workspace.poll();

    assert!(workspace.entry_hash(entry).is_none());
    assert_eq!(workspace.status, "SHA-256 calculation canceled.");
    assert!(workspace.workspace_idle());
}

#[test]
fn inspector_sha256_withholds_the_digest_until_source_validation_finishes() {
    use arcforge_core::archive::{CancellationToken, IntegrityMode, test_archive, test_limits};
    use std::collections::BTreeSet;

    let fixture = Fixture::new(b"a.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row(0, egui::Modifiers::NONE);
    let entry = workspace
        .hashable_selection()
        .expect("saved regular member");
    let document = workspace.document.as_ref().unwrap();
    let mut report = test_archive(
        &document.snapshot,
        &BTreeSet::from([entry]),
        IntegrityMode::Sha256,
        &test_limits(fs::metadata(&fixture.path).unwrap().len()),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert!(report.entries[0].sha256.is_some());

    // The payload finished, but the worker's final source check exhausted a limit.
    report.stopped = Some("read limit checking the file again".into());
    workspace.finish_entry_hash(entry, report);

    let result = workspace
        .entry_hash(entry)
        .expect("an incomplete entry report");
    assert!(result.sha256.is_none());
    assert_eq!(
        result.verdict.reason().as_deref(),
        Some("read limit checking the file again"),
    );
}

#[test]
fn inspector_sha256_menu_takes_return_without_starting_rename() {
    use egui::accesskit::{Action, ActionRequest, Role, TreeId};

    let fixture = Fixture::new(b"a.txt");
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Mac);
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_inspector = true;
    workspace.inspector_tab = 1;
    workspace.select_row(0, egui::Modifiers::NONE);
    assert!(workspace.toolbar_state().can_rename);

    let size = egui::vec2(1280.0, 900.0);
    let initial = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let picker = initial
        .platform_output
        .accesskit_update
        .unwrap()
        .nodes
        .into_iter()
        .find(|(_, node)| {
            node.role() == Role::Button
                && node.label().is_some_and(|label| label.starts_with("CRC32"))
        })
        .expect("focusable checksum picker")
        .0;
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        2,
        vec![egui::Event::AccessKitActionRequest(ActionRequest {
            action: Action::Focus,
            target_tree: TreeId::ROOT,
            target_node: picker,
            data: None,
        })],
    );
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        3,
        vec![key(egui::Key::Enter)],
    );
    assert!(workspace.inline_rename.is_none());
    assert!(workspace.drawn_menu_open());

    for frame_index in 4..=5 {
        native_workspace_frame(
            &context,
            &mut workspace,
            size,
            frame_index,
            vec![key(egui::Key::ArrowDown)],
        );
    }
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        6,
        vec![key(egui::Key::Enter)],
    );
    assert_eq!(
        workspace.testing.checksum_algorithm,
        ChecksumAlgorithm::Sha256
    );
    assert!(workspace.inline_rename.is_none());
    assert!(!workspace.drawn_menu_open());
}
