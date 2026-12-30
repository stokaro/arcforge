//! Archive > Test Archive reads every entry and reports what it found (#45,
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
    #[cfg(target_os = "macos")]
    finish_job(&mut workspace);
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
    #[cfg(target_os = "macos")]
    {
        let index = workspace
            .reveal_keyboard_row
            .expect("Reveal after opening docs");
        let document = workspace.document.as_ref().unwrap();
        assert_eq!(
            row_key(document, workspace.rows[index]),
            RowKey::Entry(damaged)
        );
    }
    assert!(
        crate::testing::verdict_text(workspace.test_verdict(damaged).unwrap())
            .starts_with("Damaged: ")
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_test_selects_the_damaged_record_even_if_its_twin_is_in_preview() {
    let fixture = Fixture::new(b"unused.txt");
    let intact = b"Intact twin\n";
    let damaged = b"Damaged twin\n";
    let mut bytes = stored_zip_entries(&[
        (b"Report.txt", damaged),
        (b"Report.txt", intact),
        (b".hidden.txt", b"Also covered\n"),
    ]);
    let offset = bytes
        .windows(damaged.len())
        .position(|slice| slice == damaged)
        .unwrap();
    bytes[offset] ^= 0x20;
    fs::write(&fixture.path, &bytes).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row_key(&RowKey::Entry(1), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.preview.as_ref().unwrap().preview.entry_id, 1);
    let asked = recorded_alerts(&mut workspace, NativeAlertAnswer::Action(0));
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    assert!(
        workspace.test_verdict(2).is_some(),
        "hidden member was skipped"
    );
    workspace.service_native_picker(&NoNativeParent, &context);
    finish_job(&mut workspace);
    assert_eq!(
        asked.lock().unwrap()[0].actions[0].label,
        "Select Damaged Entries"
    );
    assert_eq!(workspace.selected, Some(0));
    assert_eq!(
        workspace.selected_entries,
        std::collections::BTreeSet::from([0])
    );
    assert!(
        workspace
            .preview
            .as_ref()
            .is_none_or(|view| view.preview.entry_id == 0),
        "The Inspector retained the intact record after selecting the damaged twin"
    );
    let document = workspace.document.as_ref().unwrap();
    let index = workspace
        .reveal_keyboard_row
        .expect("Bring the damaged row into view");
    assert_eq!(row_key(document, workspace.rows[index]), RowKey::Entry(0));
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
}

/// The report of a test of three entries, two of them intact.
fn damaged_report() -> arcforge_core::archive::TestReport {
    let fixture = damaged_fixture();
    let snapshot = open_archive(
        &fixture.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::default(),
    )
    .unwrap();
    arcforge_core::archive::test_archive(
        &snapshot,
        &Default::default(),
        arcforge_core::archive::IntegrityMode::Test,
        &arcforge_core::archive::StreamLimits::user_started(),
        &CancellationToken::default(),
        &mut |_| {},
    )
    .unwrap()
}

#[cfg(target_os = "macos")]
#[test]
fn macos_damage_summary_names_the_member_and_reason_before_opening_details() {
    use arcforge_core::archive::EntryVerdict;

    let mut report = damaged_report();
    let issue = report
        .entries
        .iter_mut()
        .find(|item| matches!(item.verdict, EntryVerdict::Damaged { .. }))
        .unwrap();
    let id = issue.entry_id;
    issue.verdict = EntryVerdict::Damaged {
        reason: "CRC32 mismatch".to_owned(),
    };
    let finding = crate::testing::finding(&report, "a.zip", 1, Default::default()).unwrap();
    assert_eq!(finding.select, vec![id]);
    assert!(
        finding.alert.detail.contains("docs/b.txt"),
        "{}",
        finding.alert.detail
    );
    assert!(finding.alert.detail.contains("CRC32 mismatch"));
    let issue = report
        .entries
        .iter_mut()
        .find(|item| item.entry_id == id)
        .unwrap();
    issue.name = format!("{}\nfile.txt", "資料/".repeat(200));
    let finding = crate::testing::finding(&report, "a.zip", 1, Default::default()).unwrap();
    assert!(finding.alert.detail.chars().count() < 400);
    assert!(finding.alert.detail.contains("\\nfile.txt"));
    assert!(finding.alert.detail.contains('…'));
    assert!(
        finding
            .alert
            .details
            .unwrap()
            .contains(&"資料/".repeat(200))
    );
}

#[cfg(target_os = "macos")]
#[test]
fn macos_damage_after_fifty_unchecked_records_still_has_complete_details() {
    use arcforge_core::archive::{EntryVerdict, TestedEntry};

    let mut report = damaged_report();
    let mut damaged = report.entries.remove(1);
    let path = format!("{}Third.txt", "folder/".repeat(32));
    let reason = "detailed explanation ".repeat(12) + "in full";
    damaged.name = path.clone();
    damaged.verdict = EntryVerdict::Damaged {
        reason: reason.clone(),
    };
    report.unverified = 50;
    report.entries.extend((3..53).map(|id| TestedEntry {
        entry_id: id,
        name: format!("private-{id}.bin"),
        verdict: EntryVerdict::Encrypted,
        sha256: None,
    }));
    report.entries.push(damaged);
    let finding = crate::testing::finding(&report, "a.zip", 1, Default::default()).unwrap();
    assert!(finding.alert.detail.contains("Third.txt"));
    assert!(!finding.alert.detail.contains("in full"));
    let details = finding.alert.details.unwrap();
    assert!(details.contains(&format!("{path}: {reason}")));
    assert_eq!(details.matches("private-").count(), 49);
    assert!(details.contains("and 1 more"));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_damage_reason_wraps_above_the_next_property() {
    let rows = [
        (
            "Test",
            "Damaged: the CRC32 does not match the saved value".to_owned(),
        ),
        ("Path", "Illustrations".to_owned()),
    ];
    let context = egui::Context::default();
    configure_style(&context);
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(254.0, 360.0),
        )),
        ..Default::default()
    };
    let mut output = context.run_ui(input, |ui| {
        let card = InspectorCardLayout::measure(ui, &rows);
        assert!(card.stacked_rows.is_none());
        assert!(card.inline_rows[0].extra_height > 0.0);
        assert_eq!(card.inline_rows[1].extra_height, 0.0);
        assert!(card.show(ui, &rows, 22.0).height() > 44.0);
    });
    output.textures_delta.clear();
}

#[cfg(target_os = "macos")]
#[test]
fn macos_replacing_the_source_while_the_report_is_open_rejects_the_answer() {
    let fixture = damaged_fixture();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row_key(&RowKey::Entry(2), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let answer = std::rc::Rc::new(std::cell::RefCell::new(None));
    let reply = answer.clone();
    workspace.set_native_alerts(Box::new(move |_, _| {
        crate::answer_from_callback(|callback| {
            *reply.borrow_mut() = Some(callback);
            Ok(())
        })
    }));
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.test_verdict(1).unwrap().damaged());
    let other = fixture.directory.join("replacement.zip");
    fs::copy(&fixture.path, &other).unwrap();
    fs::rename(other, &fixture.path).unwrap();
    answer.borrow_mut().take().unwrap()(NativeAlertAnswer::Action(0));
    workspace.service_native_picker(&NoNativeParent, &context);
    finish_job(&mut workspace);
    assert!(workspace.source_changed);
    assert!(workspace.test_verdict(1).is_none());
    assert_eq!(workspace.selected, Some(2));
    assert!(!workspace.expanded_folders.contains("docs/"));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_damage_in_a_staged_deletion_does_not_offer_an_invisible_selection() {
    let fixture = damaged_fixture();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.edit(
        EditAction::Delete {
            ids: BTreeSet::from([1]),
            folders: BTreeSet::new(),
            staged: BTreeSet::new(),
        },
        &context,
    );
    finish_job(&mut workspace);
    assert!(workspace.document.as_ref().unwrap().entry(1).is_none());
    workspace.select_row_key(&RowKey::Entry(2), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let asked = recorded_alerts(&mut workspace, NativeAlertAnswer::Cancel);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);
    let alert = &asked.lock().unwrap()[0];
    assert!(alert.actions.is_empty());
    assert!(alert.detail.contains("marked for deletion"));
    assert_eq!(workspace.selected, Some(2));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_test_archive_explicitly_reveals_a_damaged_hidden_member() {
    let fixture = Fixture::new(b"unused.txt");
    let mut bytes = stored_zip_entries(&[
        (b".private/Notes.txt", b"hidden record"),
        (b"Public.txt", b"second record"),
    ]);
    let offset = bytes
        .windows(13)
        .position(|w| w == b"hidden record")
        .unwrap();
    bytes[offset] ^= 1;
    fs::write(&fixture.path, &bytes).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    assert_eq!(workspace.rows.len(), 1);
    let asked = recorded_alerts(&mut workspace, NativeAlertAnswer::Action(0));
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);
    finish_job(&mut workspace);
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert_eq!(workspace.selected_entries, BTreeSet::from([0]));
    assert!(workspace.hidden_files_shown());
    assert!(!workspace.stored.show_hidden_files());
    assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_damage_selection_cannot_reuse_a_test_after_the_source_changed() {
    let fixture = damaged_fixture();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let finding = crate::testing::finding(
        &damaged_report(),
        "fixture.zip",
        workspace.generation,
        Default::default(),
    )
    .unwrap();
    let before = workspace.selected_entries.clone();
    assert!(before.is_empty());
    workspace.source_changed = true;
    workspace.select_tested(&finding, &context);
    assert_eq!(workspace.selected_entries, before);
    assert!(workspace.status.contains("changed on disk"));
}

/// A disk that cannot be read says nothing about what the archive holds.
#[test]
fn entries_that_could_not_be_read_are_not_called_damaged() {
    use arcforge_core::archive::EntryVerdict;
    let mut report = damaged_report();
    let entry = (report.entries.iter_mut())
        .find(|entry| entry.verdict.damaged())
        .unwrap();
    entry.verdict = EntryVerdict::Unreadable {
        reason: "Input/output error (os error 5)".into(),
    };
    assert_eq!(
        crate::testing::status_line(&report, "a.zip"),
        "Tested “a.zip”: 1 entry could not be read · 2 intact"
    );
    let alert = crate::testing::finding(&report, "a.zip", 1, Default::default())
        .unwrap()
        .alert;
    assert_eq!(alert.question, "An entry in “a.zip” could not be read.");
    assert_eq!(
        alert.detail,
        "2 other entries are intact. Reading the archive's file failed, which says nothing \
         about what it holds. Check the disk or the connection to it, then test again."
    );
    let label = if cfg!(windows) {
        "Select unreadable entries"
    } else {
        "Select Unreadable Entries"
    };
    assert_eq!(alert.actions[0].label, label);

    // One of each.
    report.entries[0].verdict = EntryVerdict::Damaged {
        reason: "its CRC32 does not match".into(),
    };
    (report.damaged, report.verified) = (2, 1);
    assert_eq!(
        crate::testing::status_line(&report, "a.zip"),
        "Tested “a.zip”: 1 damaged entry · 1 entry could not be read · 1 intact"
    );
    #[cfg(target_os = "macos")]
    {
        let finding = crate::testing::finding(&report, "a.zip", 1, Default::default()).unwrap();
        assert_eq!(finding.alert.question, "“a.zip” has a damaged entry.");
        assert_eq!(finding.select, vec![0]);
        assert!(
            finding
                .alert
                .detail
                .contains("docs/a.txt: its CRC32 does not match")
        );
        assert!(finding.alert.detail.contains("1 entry could not be read"));
        assert!(
            finding
                .alert
                .details
                .unwrap()
                .contains("docs/b.txt: Input/output error")
        );
    }
}

#[test]
fn archive_damage_does_not_imply_that_entries_are_missing() {
    let mut report = damaged_report();
    report.entries.retain(|entry| entry.verdict.verified());
    report.damaged = 0;
    for (name, reason) in [
        ("a.tar", "the archive ends inside an entry's header"),
        ("a.wim", "the XML document could not be read"),
    ] {
        report.archive_damage = Some(reason.into());
        let alert = crate::testing::finding(&report, name, 1, Default::default())
            .unwrap()
            .alert;
        assert_eq!(alert.question, format!("“{name}” is damaged."));
        assert_eq!(
            alert.detail,
            "2 entries are intact. See Details for the archive error."
        );
        assert!(alert.actions.is_empty());
        assert_eq!(alert.details.as_deref(), Some(reason));
        assert_eq!(
            crate::testing::status_line(&report, name),
            format!("Tested “{name}”: the archive is damaged · 2 intact")
        );
    }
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

#[cfg(feature = "native-capture")]
#[test]
fn the_damaged_archive_capture_waits_for_the_queued_test_to_reply() {
    let fixture = damaged_fixture();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);

    assert!(matches!(
        workspace.prepare_test_capture(&context, &fixture.path),
        Ok(None)
    ));
    let document = workspace.document.as_ref().unwrap();
    assert!(workspace.operations.test_of(document).is_some());
    assert!(workspace.test_alert().is_none());
    assert!(
        workspace
            .prepare_test_capture(&context, &fixture.path)
            .unwrap()
            .is_none()
    );

    finish_job(&mut workspace);
    assert_eq!(workspace.test_alert().unwrap().kind, AlertKind::Error);
}

/// The alert's action shows what it selects, also after a search or in a view
/// that lists one folder (#730).
#[test]
fn the_entries_an_alert_selects_are_shown() {
    let fixture = damaged_fixture();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    let finding = crate::testing::Finding {
        generation: workspace.generation,
        alert: workspace.test_alert().expect("the damage is reported"),
        select: vec![0, 1, 2],
    };
    for (mode, folder, expected) in [
        (ViewMode::Outline, None, vec![0, 1, 2]),
        (ViewMode::Outline, Some("docs/"), vec![0, 1, 2]),
        (ViewMode::FlatList, Some("docs/"), vec![0, 1, 2]),
        (ViewMode::List, Some("docs/"), vec![0, 1, 2]),
        // The first column still shows the folder that holds `docs`.
        (ViewMode::Columns, None, vec![0, 1, 2]),
        (ViewMode::Icons, None, vec![0, 1]),
    ] {
        for query in ["c.txt", ""] {
            workspace.clear_selection();
            workspace.view_mode = mode;
            workspace.folder = folder.map(str::to_owned);
            workspace.query = query.into();
            workspace.filter(&context);
            finish_job(&mut workspace);
            workspace.select_tested(&finding, &context);
            finish_job(&mut workspace);
            let case = format!("{mode:?} {folder:?} {query:?}");
            let selected: Vec<_> = workspace.selected_entries.iter().copied().collect();
            assert_eq!(selected, expected, "{case}");
            let document = workspace.document.clone().unwrap();
            let shown = workspace
                .rows
                .iter()
                .filter(|row| workspace.row_selected(&row_key(&document, **row)))
                .count();
            assert_eq!(shown, expected.len(), "{case}");
            assert_eq!(workspace.selected, Some(0), "{case}");
        }
    }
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
    assert_eq!(workspace.status, "The test of “fixture.zip” was canceled.");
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
    #[cfg(target_os = "macos")]
    finish_job(&mut workspace);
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

#[cfg(target_os = "macos")]
#[test]
fn inspector_sha256_stop_discards_success_waiting_in_the_reply_queue() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row(0, egui::Modifiers::NONE);
    let entry = workspace.hashable_selection().unwrap();
    let (worker, requests, replies) = Worker::test_channels();
    workspace.worker = Some(worker);

    for stop in [true, false] {
        workspace.start_entry_hash(entry, &context);
        let request = requests.try_recv().expect("SHA-256 request");
        let progress = Arc::default();
        let report = crate::jobs::reporter(&request, &progress, &context);
        let result = crate::jobs::complete(&request, &report, &Default::default());
        assert!(matches!(&result, Ok(Completed::Tested(done)) if done.entries[0].sha256.is_some()));
        replies
            .send(Reply {
                ticket: request.ticket,
                result,
            })
            .unwrap();
        // The worker has sent its result. The Inspector still offers Stop
        // until the main thread consumes that reply.
        assert!(workspace.toolbar_state().can_cancel);
        if stop {
            workspace.cancel();
            assert!(request.cancel.is_cancelled());
        }
        workspace.poll();
        assert!(workspace.workspace_idle());
        if stop {
            assert!(workspace.entry_hash(entry).is_none());
            assert_eq!(workspace.status, "SHA-256 calculation canceled.");
        } else {
            assert!(workspace.entry_hash(entry).unwrap().sha256.is_some());
        }
    }
}

#[test]
fn inspector_sha256_withholds_the_digest_until_source_validation_finishes() {
    use arcforge_core::archive::{CancellationToken, IntegrityMode, StreamLimits, test_archive};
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
        &StreamLimits::user_started(),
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
            node.role() == Role::ComboBox
                && node
                    .label()
                    .is_some_and(|label| label.starts_with("Checksum algorithm"))
                && node.value() == Some("CRC32")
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

    // Like the other choice buttons, the menu starts on the first enabled
    // item. One Down moves from CRC32 to SHA-256. A second would wrap.
    assert_eq!(workspace.drawn_menu.as_ref().unwrap().focus, Some(0));
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        4,
        vec![key(egui::Key::ArrowDown)],
    );
    assert_eq!(workspace.drawn_menu.as_ref().unwrap().focus, Some(1));
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        5,
        vec![key(egui::Key::Enter)],
    );
    assert_eq!(
        workspace.testing.checksum_algorithm,
        ChecksumAlgorithm::Sha256
    );
    assert!(workspace.inline_rename.is_none());
    assert!(!workspace.drawn_menu_open());
}

#[test]
fn inspector_checksum_button_names_its_purpose_and_pop_up_role() {
    use egui::accesskit::Role;

    let fixture = Fixture::new(b"a.txt");
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.show_inspector = true;
    workspace.inspector_tab = 1;
    let size = egui::vec2(1280.0, 900.0);
    let checksum_controls = |output: egui::FullOutput| {
        output
            .platform_output
            .accesskit_update
            .expect("enabled accessibility tree")
            .nodes
            .into_iter()
            .filter_map(|(_, node)| {
                let label = node.label()?;
                label.starts_with("Checksum algorithm").then(|| {
                    (
                        node.role(),
                        label.to_owned(),
                        node.value().map(str::to_owned),
                        node.is_disabled(),
                    )
                })
            })
            .collect::<Vec<_>>()
    };
    workspace.select_row(0, egui::Modifiers::NONE);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let output = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    assert_eq!(
        checksum_controls(output),
        [(
            Role::ComboBox,
            crate::row_menu::popup_name(context.os(), "Checksum algorithm", "CRC32"),
            Some("CRC32".to_owned()),
            false
        )],
        "the pop-up button says what it chooses, its value and that it opens a menu",
    );

    workspace.run_menu_command(
        MenuCommand::ShowChecksum(ChecksumAlgorithm::Sha256),
        &context,
    );
    let output = native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
    assert_eq!(
        checksum_controls(output),
        [(
            Role::ComboBox,
            crate::row_menu::popup_name(context.os(), "Checksum algorithm", "SHA-256"),
            Some("SHA-256".to_owned()),
            false
        )],
    );
}

/// What the files of [`rar7_solid_crossing`] need: the first 4 GiB and a
/// byte, the last that and the three other files.
const CROSSING_FIRST: u64 = (4 << 30) + 1;
const CROSSING_LAST: u64 = CROSSING_FIRST + 9_000 + 7_700 + 5_500;

/// RAR 7.23's solid sample of four text files with a 4224 MiB dictionary
/// (see THIRD_PARTY_NOTICES.md), in `directory`, with its first file's
/// header patched to declare [`CROSSING_FIRST`] bytes and its size and
/// CRC32 rewritten. Each file's window holds the files before it, so each
/// later file needs more memory. The first file holds 11,000 bytes and
/// fails as damaged; the others are intact.
fn rar7_solid_crossing(directory: &std::path::Path) -> PathBuf {
    fn vint(bytes: &[u8], at: &mut usize) -> u64 {
        let (mut value, mut shift) = (0, 0);
        loop {
            let byte = bytes[*at];
            *at += 1;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return value;
            }
            shift += 7;
        }
    }
    fn put(mut value: u64, out: &mut Vec<u8>) {
        while value >= 0x80 {
            out.push((value & 0x7f) as u8 | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
    }
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &byte in bytes {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
            }
        }
        !crc
    }
    let hex: String = include_str!("../../../../tests/fixtures/rar-v70-solid.hex")
        .split_whitespace()
        .collect();
    let archive: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect();
    // The first header after the main one is the first file's.
    let mut at = 8;
    loop {
        let start = at;
        let mut cursor = start + 4;
        let size = vint(&archive, &mut cursor);
        let body = cursor;
        let end = body + usize::try_from(size).unwrap();
        let kind = vint(&archive, &mut cursor);
        let flags = vint(&archive, &mut cursor);
        if flags & 1 != 0 {
            vint(&archive, &mut cursor);
        }
        let data = if flags & 2 != 0 {
            vint(&archive, &mut cursor)
        } else {
            0
        };
        if kind != 2 {
            at = end + usize::try_from(data).unwrap();
            continue;
        }
        vint(&archive, &mut cursor); // file flags
        let size_at = cursor;
        vint(&archive, &mut cursor);
        let mut header = archive[body..size_at].to_vec();
        put(CROSSING_FIRST, &mut header);
        header.extend_from_slice(&archive[cursor..end]);
        let mut sized = Vec::new();
        put(header.len() as u64, &mut sized);
        sized.extend_from_slice(&header);
        let mut out = archive[..start].to_vec();
        out.extend_from_slice(&crc32(&sized).to_le_bytes());
        out.extend_from_slice(&sized);
        out.extend_from_slice(&archive[end..]);
        let path = directory.join("crossing.rar");
        fs::write(&path, out).unwrap();
        return path;
    }
}

/// A test of a solid RAR 7 archive past 4 GiB asks once in the memory
/// alert, for the most that the whole test needs; after Continue it reads
/// every file without asking again, though each later file needs more than
/// the one before (#583). The alert asks however much memory the machine
/// has: for a window RAR reads only when allowed, or for memory that is not
/// available or not measured.
#[test]
fn a_solid_rar_past_4_gib_asks_for_its_memory_once() {
    let fixture = Fixture::new(b"unused.txt");
    let path = rar7_solid_crossing(&fixture.directory);
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = recorded_alerts(&mut workspace, NativeAlertAnswer::Action(0));
    workspace.open(path, &context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_some(), "{:?}", workspace.error);

    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    assert!(workspace.memory_prompt_on_screen(), "{}", workspace.status);
    // Continue lets the document's decoders take the amount and tests again.
    workspace.service_native_picker(&NoNativeParent, &context);
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(!workspace.memory_prompt_on_screen(), "{}", workspace.status);

    let memory_alerts = asked
        .lock()
        .unwrap()
        .iter()
        .filter(|alert| alert.question.starts_with("Allow ArcForge to use"))
        .count();
    assert_eq!(memory_alerts, 1, "{:?}", asked.lock().unwrap());
    assert_eq!(
        workspace.document.as_ref().unwrap().agreed_memory(),
        Some(CROSSING_LAST)
    );
    assert!(
        matches!(
            workspace.test_verdict(0),
            Some(arcforge_core::archive::EntryVerdict::Damaged { .. })
        ),
        "{:?}",
        workspace.test_verdict(0)
    );
    for (entry, bytes) in [(1, 9_000), (2, 7_700), (3, 5_500)] {
        assert_eq!(
            workspace.test_verdict(entry),
            Some(&arcforge_core::archive::EntryVerdict::Verified { bytes })
        );
    }
}

/// The bytes of a file of the package corpus, which the formats' own tools
/// wrote (#85).
fn package_fixture(name: &str) -> Vec<u8> {
    let corpus = include_str!("../../../../tests/fixtures/package-corpus.txt");
    let hex = corpus
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{name} ")))
        .and_then(|row| row.split_once(' '))
        .map(|(_, hex)| hex)
        .unwrap_or_else(|| panic!("{name} is in the corpus"));
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect()
}

/// A package's test says what it compared: the macOS report shows it as
/// details of an intact archive, and the activity log keeps it everywhere.
#[test]
fn a_package_test_says_what_it_compared() {
    let mut fixture = Fixture::new(b"unused.txt");
    fixture.path = fixture.directory.join("fixture.deb");
    fs::write(&fixture.path, package_fixture("xz.deb")).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let asked = recorded_alerts(&mut workspace, NativeAlertAnswer::Cancel);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);

    let compared = "files with the package's md5sums list";
    if cfg!(target_os = "macos") {
        let alerts = asked.lock().unwrap();
        assert_eq!(alerts[0].kind, AlertKind::Question, "{:?}", alerts[0]);
        let details = alerts[0].details.clone().unwrap_or_default();
        assert!(details.contains(compared), "{details}");
    }
    let logged: Vec<String> = workspace
        .activity
        .entries()
        .iter()
        .map(|(_, entry)| entry.report.clone())
        .collect();
    assert!(
        logged.iter().any(|report| report.contains(compared)),
        "{logged:?}"
    );
}

/// The disk is fine when a file beside the archive is missing.
#[test]
fn a_test_names_a_missing_file_and_how_to_choose_it() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"entry.txt");
    let installer = fixture.directory.join("Files.msi");
    let external = include_bytes!("../../../../tests/fixtures/compound/external.msi");
    fs::write(&installer, external).unwrap();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(installer, &context);
    finish_job(&mut workspace);
    let asked = recorded_alerts(&mut workspace, NativeAlertAnswer::Cancel);
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);
    let alerts = asked.lock().unwrap();
    let [alert] = &alerts[..] else {
        panic!("{alerts:?}");
    };
    assert_eq!(
        alert.question,
        "Some entries in “Files.msi” could not be checked."
    );
    assert_eq!(alert.kind, AlertKind::Warning);
    assert!(
        alert
            .detail
            .contains("2 entries whose data is in a missing file. “notes.cab” is missing."),
        "{}",
        alert.detail
    );
    assert!(alert.detail.contains("choose Preview"), "{}", alert.detail);
    assert!(!alert.detail.contains("disk"), "{}", alert.detail);
}
