//! Export as EML…: messages of an Outlook file (#1043).

use arcforge_core::activity::{ActivityKind, ActivityOutcome};

use super::*;
use crate::NativePickerPurpose;

fn outlook(name: &str) -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/outlook")
        .join(name)
}

struct Mail {
    fixture: Fixture,
    context: egui::Context,
    workspace: ArchiveWorkspace,
}

impl Mail {
    fn open(store: &std::path::Path) -> Self {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        workspace.open(store.to_path_buf(), &context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        Self {
            fixture,
            context,
            workspace,
        }
    }

    /// Select as the list does: a mail folder and a message have a folder
    /// row, and a part of a message has a file row.
    fn select(&mut self, name: &str) {
        let document = self.workspace.document.as_ref().unwrap();
        let entries = &document.snapshot.entries;
        let found = entries
            .iter()
            .find(|entry| entry.name.display.trim_end_matches('/') == name)
            .unwrap();
        self.workspace.selected_entries.clear();
        self.workspace.selected_folders.clear();
        if found.is_directory {
            self.workspace.selected_folders.insert(format!("{name}/"));
        } else {
            self.workspace.selected_entries.insert(found.id);
        }
    }

    /// Choose the command and give what the panel asks for.
    fn command(&mut self) -> (usize, Option<String>) {
        self.workspace
            .dispatch_command(WorkspaceCommand::ExportMessages, &self.context);
        finish_job(&mut self.workspace);
        assert_eq!(
            self.workspace.native_picker_request.take(),
            Some(NativePickerPurpose::ExportMessages),
            "{:?}",
            self.workspace.error
        );
        self.workspace.message_export.requested().unwrap()
    }

    fn pick(&mut self, path: Option<PathBuf>) {
        self.workspace
            .message_destination_picked(path, &self.context);
        finish_job(&mut self.workspace);
    }

    fn enabled(&self) -> bool {
        self.workspace.toolbar_state().can_export_messages
    }
}

#[test]
fn the_command_is_for_messages_of_an_outlook_file() {
    let mut mail = Mail::open(&outlook("export.pst"));
    assert!(!mail.enabled(), "nothing is selected");
    for (name, enabled) in [
        ("Inbox", true),
        ("Inbox/0001 Bcc", true),
        ("Inbox/0006 Attached/Headers", true),
        ("Inbox/0001 Bcc/Message.txt", false),
    ] {
        mail.select(name);
        assert_eq!(mail.enabled(), enabled, "{name}");
    }
    // The rows that the list itself has.
    let document = mail.workspace.document.clone().unwrap();
    mail.workspace.selected_folders.clear();
    let first = mail.workspace.rows[0];
    let key = row_key(&document, first);
    mail.workspace.mark_row(&key, true);
    assert_eq!(mail.command(), (10, None), "{key:?}");
    // In a mailbox the messages are files of their own.
    let base = outlook("../thebat/messages.tbb");
    let mut other = Mail::open(&base);
    other.workspace.selected_entries = [0].into();
    assert!(!other.enabled());
    assert!(!other.workspace.document_exports_messages());
}

#[test]
fn one_message_goes_to_the_file_of_the_save_panel() {
    let mut mail = Mail::open(&outlook("export.pst"));
    mail.select("Inbox/0001 Bcc");
    assert_eq!(mail.command(), (1, Some("Bcc.eml".into())));
    mail.pick(None);
    assert_eq!(mail.workspace.status, "Export canceled.");
    assert!(mail.workspace.message_export.requested().is_none());

    // The panel asked about the file that is there, so it is replaced.
    let file = mail.fixture.directory.join("Bcc.eml");
    fs::write(&file, b"old").unwrap();
    mail.command();
    mail.pick(Some(file.clone()));
    assert!(mail.workspace.error.is_none(), "{:?}", mail.workspace.error);
    let written = fs::read(&file).unwrap();
    assert!(written.starts_with(b"Received: "));
    let status = &mail.workspace.status;
    let start = format!(
        "Exported 1 message · {} · ",
        format_bytes(written.len() as u64)
    );
    assert!(status.starts_with(&start), "{status}");
    assert!(
        status.ends_with("Rebuilt from the Outlook file, not as received"),
        "{status}"
    );
    assert!(!mail.workspace.message_export.alert_on_screen());

    // Something that is no file is not replaced.
    mail.command();
    mail.pick(Some(mail.fixture.directory.clone()));
    assert!(mail.workspace.error.is_some());
}

#[test]
fn a_mail_folder_goes_into_a_folder_and_activity_lists_what_is_missing() {
    let mut mail = Mail::open(&outlook("export.pst"));
    mail.select("Inbox");
    assert_eq!(mail.command(), (10, None));
    let folder = mail.fixture.directory.join("mail");
    fs::create_dir(&folder).unwrap();
    mail.pick(Some(folder.clone()));
    assert!(mail.workspace.error.is_none(), "{:?}", mail.workspace.error);
    assert!(folder.join("Inbox/Secured/0001 Signed.eml").is_file());
    let status = &mail.workspace.status;
    assert!(status.starts_with("Exported 10 messages · "), "{status}");
    assert!(
        status.ends_with("Activity lists what is not in them"),
        "{status}"
    );
    let (_, entry) = mail.workspace.activity.entries().last().unwrap();
    assert_eq!(entry.kind, ActivityKind::ExportMessages);
    assert_eq!(entry.outcome, ActivityOutcome::Completed);
    assert_eq!(entry.destination.as_deref(), Some(folder.as_path()));
    let all = format!("{}\n{}", entry.report, entry.warnings.join("\n"));
    for text in [
        "not the message as it was received",
        "Inbox/0004 Exchange.eml: The store has no headers for it.",
        "Inbox/0002 Headers.eml: Headers.txt: 1 line is no header field",
    ] {
        assert!(all.contains(text), "{text:?} in {all}");
    }
    assert!(!mail.workspace.message_export.asked(), "nothing is damaged");
}

/// A damaged part has a native alert, once.
#[test]
fn what_could_not_be_read_is_in_an_alert() {
    let (mut mail, _) = damaged();
    let asked = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let shown = asked.clone();
    mail.workspace.set_native_alerts(Box::new(move |alert, _| {
        shown
            .borrow_mut()
            .push((alert.question.clone(), alert.detail.clone()));
        crate::answer_from_callback(|callback| {
            callback(NativeAlertAnswer::Cancel);
            Ok(())
        })
    }));
    mail.select("Inbox/0003 Page");
    mail.command();
    mail.pick(Some(mail.fixture.directory.join("Page.eml")));
    for _ in 0..3 {
        mail.workspace
            .service_message_export(&NoNativeParent, &mail.context);
    }
    let asked = asked.borrow();
    let [(question, detail)] = &asked[..] else {
        panic!("{asked:?}")
    };
    assert_eq!(
        question,
        "The message was exported without the parts that ArcForge could not read."
    );
    assert!(detail.contains("Page.eml: image2.png: "), "{detail}");
    assert!(!mail.workspace.message_export.asked());
}

/// An Outlook file with a damaged picture, in the folder of the fixture.
fn damaged() -> (Mail, PathBuf) {
    let mut bytes = fs::read(outlook("export.pst")).unwrap();
    // The start of image2.png; see research/mailboxes/generate.py.
    let start = [0x5a, 0x4b, 0x3f, 0x9b, 0x98, 0xd1, 0x8d, 0xcf];
    let at = bytes.windows(8).position(|window| window == start).unwrap();
    bytes[at] ^= 1;
    let folder = Fixture::new(b"unused.txt");
    let store = folder.directory.join("Field mail.pst");
    fs::write(&store, bytes).unwrap();
    let mut mail = Mail::open(&store);
    mail.fixture = folder;
    (mail, store)
}

#[test]
fn cancel_ends_the_export_and_says_how_much_is_there() {
    let mut mail = Mail::open(&outlook("export.pst"));
    mail.select("Inbox");
    mail.command();
    let folder = mail.fixture.directory.join("mail");
    fs::create_dir(&folder).unwrap();
    // The worker waits, so Cancel comes before the first file.
    let (worker, requests, replies) = Worker::test_channels();
    mail.workspace.worker = Some(worker);
    mail.workspace
        .message_destination_picked(Some(folder.clone()), &mail.context);
    assert_eq!(mail.workspace.message_export.running, Some(false));
    assert!(mail.workspace.file_job_active(), "Close waits for it");
    mail.workspace.cancel();
    assert_eq!(
        mail.workspace.status,
        "Cancellation requested; waiting for the export to stop…"
    );
    let request = requests.try_recv().unwrap();
    let report: crate::jobs::ReportProgress = std::sync::Arc::new(|_| {});
    let result = crate::jobs::execute(&request, &report);
    let ticket = request.ticket;
    replies.send(crate::jobs::Reply { ticket, result }).unwrap();
    finish_job(&mut mail.workspace);
    assert_eq!(
        mail.workspace.status,
        "Export canceled. No message was written."
    );
    assert!(mail.workspace.message_export.running.is_none());
    assert!(!mail.workspace.message_export.asked(), "nothing is damaged");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
}

/// A stopped export can already have published a message that lacks an
/// attachment. Account for both outcomes and use the actual free name.
#[cfg(target_os = "macos")]
#[test]
fn mac_stopped_export_keeps_the_omission_with_the_published_message() {
    use arcforge_core::archive::{ExtractionLimits, ExtractionStatus};
    let (mut mail, source) = damaged();
    let original = fs::read(&source).unwrap();
    mail.select("Inbox");
    let workspace = &mail.workspace;
    let cancel = CancellationToken::new();
    let messages = crate::message_export::prepare(
        workspace.document.as_ref().unwrap(),
        workspace.selected_entries.clone(),
        workspace.selected_folders.clone(),
        &cancel,
    )
    .unwrap();
    let page = "Inbox/0003 Page.eml";
    let kept = "Inbox/0003 Page 2.eml";
    let index = messages.paths().position(|name| name == page).unwrap();
    assert!(index + 1 < messages.count());
    let out = mail.fixture.directory.join("Recovered");
    fs::create_dir_all(out.join("Inbox")).unwrap();
    fs::write(out.join(page), b"previous").unwrap();
    let report = messages
        .write_into(&out, &ExtractionLimits::default(), &cancel, &mut |now| {
            if now.completed_entries == (index + 1) as u64 {
                cancel.cancel();
            }
        })
        .unwrap();
    assert_eq!(report.status, ExtractionStatus::Cancelled);
    assert_eq!(report.planned, 10);
    assert_eq!(report.files.len(), index + 1);
    assert_eq!(report.files[index].path, kept);
    assert_eq!(fs::read(out.join(page)).unwrap(), b"previous");
    for (number, file) in report.files.iter().enumerate() {
        let bytes = fs::read(out.join(&file.path)).unwrap();
        assert_eq!(bytes.len() as u64, file.bytes_written);
        assert_eq!(!file.damaged.is_empty(), number == index);
        if number == index {
            assert!(String::from_utf8_lossy(&bytes).contains("Not in this file.txt"));
        }
    }
    assert_eq!(fs::read(&source).unwrap(), original);
    assert_eq!(fs::read_dir(out.join("Inbox")).unwrap().count(), index + 2);
    let alert = workspace.incomplete_alert(&report);
    assert!(
        alert.detail.contains(&format!("{kept}: image2.png: ")),
        "{}",
        alert.detail
    );
    assert!(alert.question.contains("canceled"), "{}", alert.question);
    assert!(
        alert
            .question
            .contains(&format!("{} of 10 messages", index + 1))
    );
    let mut failed = report;
    failed.status = ExtractionStatus::Failed;
    let stopped = workspace.incomplete_alert(&failed);
    assert!(stopped.question.contains("stopped"));
    assert!(stopped.detail.contains("image2.png"));
}

/// Scene 165 of the native captures.
#[cfg(feature = "native-capture")]
#[test]
fn the_message_report_scene_names_the_damaged_picture() {
    use crate::native_capture::ReadyScene;
    use std::time::{Duration, Instant};
    let (_mail, store) = damaged();
    let context = egui::Context::default();
    let fixture = Fixture::new(b"unused.txt");
    let folder = fixture.directory.join("Storage scene fixtures");
    fs::create_dir_all(folder.join("Exported mail")).unwrap();
    fs::copy(&store, folder.join("Field mail.pst")).unwrap();
    let saved = fixture.directory.join("saved.zip");
    let mut workspace = opened_workspace(&fixture, &context);
    let answers = std::rc::Rc::new(std::cell::RefCell::new(None));
    let presenter = answers.clone();
    workspace.set_native_alerts(Box::new(move |_, _| {
        crate::answer_from_callback(|callback| {
            assert!(presenter.borrow_mut().replace(callback).is_none());
            Ok(())
        })
    }));
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut pass = 0;
    let report = loop {
        pass += 1;
        finish_job(&mut workspace);
        workspace.service_native_picker(&NoNativeParent, &context);
        let size = egui::vec2(1280.0, 800.0);
        native_workspace_frame(&context, &mut workspace, size, pass, vec![]);
        match workspace.prepare_message_export_capture(&context, &saved) {
            Ok(Some(ReadyScene::MessageExport(report))) => break report,
            Ok(Some(other)) => panic!("unexpected scene {other:?}"),
            Ok(None) => assert!(Instant::now() < deadline, "{}", workspace.status),
            Err(error) => panic!("{error}"),
        }
    };
    assert_eq!(report.archive_name, "Field mail.pst");
    assert_eq!(report.files_written, 10);
    assert_eq!(
        report.alert.question,
        "10 of 10 messages were exported, without what ArcForge could not read."
    );
    assert_eq!(report.alert.kind, "warning");
    assert_eq!(report.alert.default_button, "OK");
    assert!(report.alert.actions.is_empty());
    let detail = &report.alert.detail;
    assert!(
        detail.contains("Inbox/0003 Page.eml: image2.png: "),
        "{detail}"
    );
    assert!(detail.contains("wrong checksum"), "{detail}");
    assert!(
        report.status.starts_with("Exported 10 messages")
            && report
                .status
                .ends_with("Activity lists what could not be read"),
        "{}",
        report.status
    );
    assert!(workspace.capture_pending_alert().is_some());
    assert!(folder.join("Exported mail/Inbox/0003 Page.eml").is_file());

    answers.borrow_mut().take().unwrap()(NativeAlertAnswer::Cancel);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(!workspace.message_export.alert_on_screen());
}
