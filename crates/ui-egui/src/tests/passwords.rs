//! An encrypted RAR asks for its password with the platform's prompt, once
//! per document, and asks again after a wrong one (#49).

use std::collections::VecDeque;
use std::sync::Mutex;

use super::*;
use crate::password_prompt::{Pending, Retry};
use crate::{PasswordAnswer, PasswordRequest, Zeroizing};
use arcforge_core::archive::{PasswordEvidence, PasswordStatus};

/// Typed into the fake prompt; no status, error or request may contain it.
const SENTINEL: &str = "sentinel-5d1c-Пароль";

/// A copy of a rars fixture under `name` in an isolated directory.
pub(super) fn rar_copy(fixture: &str, name: &str) -> Fixture {
    fixture_copy(&format!("rars/{fixture}"), name)
}

fn fixture_copy(fixture: &str, name: &str) -> Fixture {
    let mut copy = Fixture::new(b"unused.txt");
    fs::remove_file(&copy.path).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(fixture);
    copy.path = copy.directory.join(name);
    fs::copy(source, &copy.path).unwrap();
    copy
}

/// A prompt that records each request and gives the queued answers.
pub(super) fn prompt_answers(
    workspace: &mut ArchiveWorkspace,
    answers: &[Option<&str>],
) -> Arc<Mutex<Vec<PasswordRequest>>> {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let recorder = asked.clone();
    let mut answers: VecDeque<_> = answers.iter().map(|text| text.map(str::to_owned)).collect();
    workspace.set_native_password_prompt(Box::new(move |request, _| {
        recorder.lock().unwrap().push(request);
        let answer = match answers.pop_front().flatten() {
            Some(text) => PasswordAnswer::Typed {
                password: Zeroizing::new(text),
                confirmation: None,
                remember: false,
            },
            None => PasswordAnswer::Cancel,
        };
        Box::pin(std::future::ready(answer))
    }));
    asked
}

/// The labels of the drawn buttons that take a click.
fn enabled_buttons(context: &egui::Context, workspace: &mut ArchiveWorkspace) -> Vec<String> {
    let size = egui::vec2(1280.0, 800.0);
    native_workspace_frame(context, workspace, size, 1, vec![])
        .platform_output
        .accesskit_update
        .expect("enabled accessibility tree")
        .nodes
        .iter()
        .filter(|(_, node)| node.role() == egui::accesskit::Role::Button && !node.is_disabled())
        .filter_map(|(_, node)| node.label().map(str::to_owned))
        .collect()
}

/// X11 sends the window input under a modal dialog, so the window itself
/// holds still, and all of its toolbar shows that (#751).
#[test]
fn the_window_holds_still_under_the_password_prompt() {
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = ArchiveWorkspace::default();
    let before = enabled_buttons(&context, &mut workspace);
    workspace.set_native_password_prompt(Box::new(|_, _| Box::pin(std::future::pending())));
    let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.password_on_screen());
    let under = enabled_buttons(&context, &mut workspace);
    // "Open" on Windows and Linux, "Open Archive…" on macOS.
    for label in ["Open", "New"] {
        let shows = |labels: &[String]| labels.iter().any(|found| found.starts_with(label));
        assert!(shows(&before), "{before:?}");
        assert!(!shows(&under), "{under:?}");
    }
    workspace.dispatch_command(WorkspaceCommand::NewArchive, &context);
    workspace.dispatch_command(WorkspaceCommand::OpenArchive, &context);
    assert!(workspace.new_archive.is_none());
    assert!(!workspace.native_picker_pending());

    // The panes keep their look, so the desktop application drops the input.
    let button = |pressed| egui::Event::PointerButton {
        pos: egui::pos2(1000.0, 150.0),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let input = || egui::RawInput {
        events: vec![
            egui::Event::PointerMoved(egui::pos2(1000.0, 150.0)),
            button(true),
            button(false),
            egui::Event::Text("x".into()),
        ],
        ..Default::default()
    };
    let mut held = input();
    workspace.hold_input_under_a_dialog(&mut held);
    assert_eq!(held.events, [input().events[0].clone(), button(false)]);
    let mut open = input();
    ArchiveWorkspace::default().hold_input_under_a_dialog(&mut open);
    assert_eq!(open.events, input().events);
}

/// Whether the command asked the platform to close the window.
fn closes_the_window(workspace: &mut ArchiveWorkspace) -> bool {
    let context = egui::Context::default();
    let mut output = context.run_ui(egui::RawInput::default(), |_| {
        workspace.dispatch_command(WorkspaceCommand::CloseWindow, &context);
    });
    output.textures_delta.clear();
    output
        .viewport_output
        .values()
        .flat_map(|viewport| &viewport.commands)
        .any(|command| *command == egui::ViewportCommand::Close)
}

/// Quit and Close Window withdraw a password prompt with the window; an
/// alert waits for its answer.
#[test]
fn the_window_closes_under_the_password_prompt_but_not_under_an_alert() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_password_prompt(Box::new(|_, _| Box::pin(std::future::pending())));
    let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.password_on_screen());
    assert!(closes_the_window(&mut workspace));

    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_alerts(Box::new(|_, _| Box::pin(std::future::pending())));
    workspace.dispatch_command(WorkspaceCommand::ResetWorkspaceSettings, &context);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.modal_archive_alert_pending());
    assert!(!closes_the_window(&mut workspace));
}

/// Run the worker and the prompt until neither has anything left to do.
pub(super) fn settle(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    for _ in 0..16 {
        finish_job(workspace);
        workspace.service_native_picker(&NoNativeParent, context);
        if workspace.current.is_none()
            && !workspace.operations.busy()
            && workspace.password_prompt.is_none()
            && workspace.resume_after_unlock.is_none()
        {
            return;
        }
    }
    panic!("the password prompt did not settle");
}

fn assert_no_sentinel(workspace: &ArchiveWorkspace, asked: &[PasswordRequest]) {
    let shown = format!("{} {:?} {asked:?}", workspace.status, workspace.error);
    assert!(!shown.contains(SENTINEL), "{shown}");
}

#[test]
fn open_by_path_waits_while_a_password_is_pending() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_open_path_attached(true);
    let asked = prompt_answers(&mut workspace, &[None]);
    workspace.ask_password(
        crate::password_prompt::Purpose::Open {
            path: "locked.rar".into(),
            generation: 0,
            open_as: None,
        },
        None,
    );

    assert!(workspace.toolbar_state().can_open);
    assert!(!workspace.toolbar_state().can_open_by_path);
    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    assert!(workspace.native_open_path_draft().is_none());

    workspace.service_native_picker(&NoNativeParent, &context);
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert!(workspace.toolbar_state().can_open_by_path);
    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    assert!(workspace.native_open_path_draft().is_some());
}

#[test]
fn a_waiting_password_prompt_opens_after_the_path_dialog_closes() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_open_path_attached(true);
    let asked = prompt_answers(&mut workspace, &[None]);
    workspace.dispatch_command(WorkspaceCommand::OpenByPath, &context);
    workspace.ask_password(
        crate::password_prompt::Purpose::Open {
            path: "locked.rar".into(),
            generation: 0,
            open_as: None,
        },
        Some(Retry::Wrong(PasswordEvidence::CheckValue)),
    );

    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(asked.lock().unwrap().is_empty());
    assert!(workspace.native_open_path_draft().is_some());

    workspace.answer_native_open_path(OsString::new(), false, &context);
    workspace.service_native_picker(&NoNativeParent, &context);
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].retry);
}

#[test]
fn encrypted_headers_ask_for_the_password_and_ask_again_after_a_wrong_one() {
    let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt_answers(&mut workspace, &[Some(SENTINEL), Some("password")]);

    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    // The failed open asks instead of reporting a failure.
    assert!(matches!(
        workspace.password_prompt,
        Some(Pending::Ask { .. })
    ));
    assert!(workspace.open_failure.is_none());
    assert_eq!(workspace.status, "Enter the password for “locked.rar”.");
    settle(&mut workspace, &context);

    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(asked[0].heading, "Enter the password for “locked.rar”.");
    assert!(!asked[0].retry);
    assert!(asked[0].detail.contains("list of files is encrypted"));
    assert!(asked[0].confirm.is_none());
    assert!(asked[1].retry);
    assert_eq!(
        asked[1].detail,
        Retry::Wrong(PasswordEvidence::CheckValue).text()
    );
    let document = workspace.document.as_ref().expect("the archive opened");
    assert!(!document.snapshot.entries.is_empty());
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
    assert_no_sentinel(&workspace, &asked);
}

/// An encrypted DMG asks as an archive with encrypted headers does (#1230).
#[test]
fn an_encrypted_dmg_asks_for_its_password_and_opens() {
    let packed = fixture_copy("disk/encrypted-aes-lzfse.dmg.gz", "Field.dmg");
    let mut image = Vec::new();
    let input = fs::File::open(&packed.path).unwrap();
    std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(input), &mut image).unwrap();
    fs::write(&packed.path, image).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt_answers(&mut workspace, &[Some(SENTINEL), Some("Пароль é ключ")]);

    workspace.open(packed.path.clone(), &context);
    finish_job(&mut workspace);
    assert!(workspace.open_failure.is_none());
    settle(&mut workspace, &context);
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(asked[0].heading, "Enter the password for “Field.dmg”.");
    assert!(asked[1].retry);
    let document = workspace.document.as_ref().expect("the image opened");
    let names: Vec<_> = document
        .snapshot
        .entries
        .iter()
        .map(|entry| &entry.name.display)
        .collect();
    assert_eq!(names, ["Logical disk.img"]);
    assert_no_sentinel(&workspace, &asked);
}

#[test]
#[cfg(target_os = "macos")]
fn macos_replacement_preserves_the_integrity_report_until_success() {
    let previous = Fixture::new(b"guide.txt");
    let locked = rar_copy("rar50/header_encrypted.rar", "locked.rar");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&previous, &context);
    workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
    }));
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.test_verdict(0).is_some());
    prompt_answers(&mut workspace, &[None, Some("password")]);
    workspace.open(locked.path.clone(), &context);
    settle(&mut workspace, &context);
    assert!(workspace.test_verdict(0).is_some());
    workspace.open(locked.path.clone(), &context);
    settle(&mut workspace, &context);
    assert!(workspace.test_verdict(0).is_none());
}

#[test]
#[cfg(target_os = "macos")]
fn macos_replacement_retries_a_wrong_password_without_losing_the_original_archive() {
    let previous = Fixture::new(b"guide.txt");
    let locked = rar_copy("rar50/header_encrypted.rar", "locked.rar");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&previous, &context);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let bytes = workspace.preview.as_ref().unwrap().preview.bytes.clone();
    let owner = workspace.document_token;
    let asked = prompt_answers(&mut workspace, &[Some(SENTINEL), None, Some("password")]);
    workspace.open(locked.path.clone(), &context);
    finish_job(&mut workspace);
    assert!(workspace.password_pending());
    let reserved: Vec<_> = workspace.archive_window_paths().collect();
    assert!(reserved.contains(&previous.path.as_path()));
    assert!(reserved.contains(&locked.path.as_path()));
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 2);
    assert_eq!(workspace.document_token, owner);
    assert_eq!(entry_name(&workspace, 0), "guide.txt");
    assert_eq!(workspace.selected, Some(0));
    assert!(Arc::ptr_eq(
        &bytes,
        &workspace.preview.as_ref().unwrap().preview.bytes
    ));
    assert!(
        !workspace
            .archive_window_paths()
            .any(|path| path == locked.path)
    );
    assert!(!workspace.recent_archives.contains(&locked.path));
    workspace.open(locked.path.clone(), &context);
    settle(&mut workspace, &context);
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        locked.path
    );
    assert_eq!(asked.lock().unwrap().len(), 3);
    assert_no_sentinel(&workspace, &asked.lock().unwrap());
    assert_ne!(workspace.document_token, owner);
    assert!(workspace.selected.is_none() && workspace.preview.is_none());
    assert!(!workspace.recent_archives.contains(&locked.path));
}

#[test]
fn cancel_leaves_the_encrypted_file_closed_without_a_failure_alert() {
    let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt_answers(&mut workspace, &[None]);
    workspace.open(fixture.path.clone(), &context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert!(workspace.document.is_none());
    assert!(workspace.open_failure.is_none());
    assert_eq!(
        workspace.status,
        "“locked.rar” was not opened without its password."
    );
}

#[test]
fn without_a_native_prompt_the_failure_alert_says_the_file_is_encrypted() {
    let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    assert!(workspace.password_prompt.is_none());
    let alert = workspace.open_failure_alert();
    // With no file manager or applications in the test there is nothing to
    // offer, so the window says it instead of an alert.
    assert!(alert.is_none_or(|alert| alert.question == "“locked.rar” is encrypted."));
    assert_eq!(workspace.status, "“locked.rar” is encrypted.");
}

#[test]
fn encrypted_files_ask_once_and_the_session_reuses_the_password() {
    let fixture = rar_copy("rar50/password_aes.rar", "files.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt_answers(&mut workspace, &[Some("wrong"), Some("password")]);
    // The test report's alert, where the platform shows one, is closed.
    workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
    }));
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    // The list is not encrypted, so the archive opens without a prompt.
    let document = workspace.document.clone().expect("the archive opened");
    assert!(asked.lock().unwrap().is_empty());
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Missing);
    assert!(crate::password_prompt::needed_for(&document, 0));

    // Test Archive asks first; the check value refuses the wrong password,
    // the prompt asks again, and the test runs with the right one.
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    assert!(
        workspace.current.is_none(),
        "nothing is read before the password"
    );
    settle(&mut workspace, &context);
    {
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 2, "{asked:?}");
        assert!(asked[0].detail.contains("files are encrypted"));
        assert_eq!(
            asked[1].detail,
            Retry::Wrong(PasswordEvidence::CheckValue).text()
        );
    }
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
    assert!(
        workspace
            .test_verdict(0)
            .is_some_and(arcforge_core::archive::EntryVerdict::verified),
        "{:?} {:?}",
        workspace.status,
        workspace.test_verdict(0)
    );

    // The preview of the same archive's entry needs no second prompt.
    workspace.selected = Some(0);
    workspace.preview_selected(&context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 2);
    assert!(
        workspace
            .preview
            .as_ref()
            .is_some_and(|preview| preview.preview.entry_id == 0),
        "{} {:?}",
        workspace.status,
        workspace.error
    );
}

#[test]
fn a_wrong_rar4_password_is_forgotten_so_the_next_read_asks_again() {
    let fixture = rar_copy("rar15_40/encrypted/rar4_password.rar", "old.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt_answers(&mut workspace, &[Some("wrong"), Some("password")]);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let document = workspace.document.clone().expect("the archive opened");

    // RAR 4 has no check value: the wrong password is taken, the preview
    // fails its checksum, and the prompt asks again for the same entry.
    workspace.selected = Some(0);
    workspace.ask_password(
        crate::password_prompt::Purpose::Unlock {
            document: document.clone(),
            entry: Some(0),
            resume: crate::password_prompt::Resume::Preview(0),
        },
        None,
    );
    settle(&mut workspace, &context);
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(
        asked[1].detail,
        Retry::Wrong(PasswordEvidence::Checksum).text()
    );
    assert!(
        workspace
            .preview
            .as_ref()
            .is_some_and(|preview| preview.preview.entry_id == 0),
        "{:?} {:?}",
        workspace.status,
        workspace.error
    );
    // The file decrypted with it and matched its checksum.
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
}

/// ARC does not mark a file with a password, so nothing asks before a file
/// failed. Then the preview offers the prompt, and the next command asks.
#[test]
fn an_arc_file_that_does_not_decode_can_be_given_a_password() {
    let fixture = fixture_copy("arc/garbled.arc", "old.arc");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt_answers(&mut workspace, &[None, Some("wrong"), Some("Secret")]);
    workspace.set_native_alerts(Box::new(|_, _| {
        Box::pin(std::future::ready(NativeAlertAnswer::Cancel))
    }));
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let document = workspace.document.clone().expect("the archive opened");
    let needed = || crate::password_prompt::needed_for(&document, 0);
    assert_eq!(
        document.snapshot.password_status(),
        PasswordStatus::Unmarked
    );
    assert!(!needed());

    // The preview says what is wrong, without a prompt.
    workspace.selected = Some(0);
    workspace.preview_selected(&context);
    settle(&mut workspace, &context);
    assert!(asked.lock().unwrap().is_empty());
    assert!(workspace.preview.is_none());
    assert!(needed());
    // Drawing the window does not ask either.
    native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1280.0, 800.0),
        2,
        vec![],
    );
    assert!(asked.lock().unwrap().is_empty());

    // A canceled prompt lets the next command read the file as it is.
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    settle(&mut workspace, &context);
    {
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert!(asked[0].detail.contains("damaged"), "{asked:?}");
    }
    assert!(!needed());
    workspace.dispatch_command(WorkspaceCommand::TestArchive, &context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert!(needed(), "the test found the file again");

    workspace.ask_password(
        crate::password_prompt::Purpose::Unlock {
            document: document.clone(),
            entry: Some(0),
            resume: crate::password_prompt::Resume::Preview(0),
        },
        None,
    );
    settle(&mut workspace, &context);
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 3, "{asked:?}");
    assert_eq!(
        asked[2].detail,
        Retry::Wrong(PasswordEvidence::Checksum).text()
    );
    assert!(
        workspace
            .preview
            .as_ref()
            .is_some_and(|preview| preview.preview.entry_id == 0),
        "{:?} {:?}",
        workspace.status,
        workspace.error
    );
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
}

#[test]
fn the_prompt_waits_for_a_running_job_instead_of_canceling_it() {
    let fixture = rar_copy("rar50/password_aes.rar", "files.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let _asked = prompt_answers(&mut workspace, &[Some("password")]);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let document = workspace.document.clone().unwrap();
    workspace.ask_password(
        crate::password_prompt::Purpose::Unlock {
            document: document.clone(),
            entry: None,
            resume: crate::password_prompt::Resume::Test,
        },
        None,
    );
    // Another job is current when the answer arrives.
    let busy = Ticket {
        generation: workspace.generation,
        request: workspace.request,
    };
    workspace.current = Some(busy);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(matches!(
        workspace.password_prompt,
        Some(Pending::Ready { .. })
    ));
    assert_eq!(
        workspace.current,
        Some(busy),
        "the running job keeps its ticket"
    );
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Missing);
    // Once it is done, the password goes to the worker.
    workspace.current = None;
    settle(&mut workspace, &context);
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
}

#[test]
fn revert_reopens_an_encrypted_file_without_asking() {
    let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt_answers(&mut workspace, &[Some("password")]);
    workspace.open(fixture.path.clone(), &context);
    settle(&mut workspace, &context);
    assert!(workspace.document.is_some());
    workspace.request_transition(crate::lifecycle::Transition::Revert, &context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 1, "Revert does not ask again");
    let document = workspace.document.as_ref().expect("reverted");
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
}

/// A prompt that stays on screen until the workspace withdraws it, then
/// answers Cancel, as the native presenters do with `close_requested`.
struct UntilWithdrawn(Arc<std::sync::atomic::AtomicBool>);

impl std::future::Future for UntilWithdrawn {
    type Output = PasswordAnswer;

    fn poll(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<PasswordAnswer> {
        if self.0.load(std::sync::atomic::Ordering::Relaxed) {
            std::task::Poll::Ready(PasswordAnswer::Cancel)
        } else {
            std::task::Poll::Pending
        }
    }
}

#[test]
fn a_newer_request_withdraws_the_prompt_on_screen_and_follows_it() {
    let first = rar_copy("rar50/header_encrypted.rar", "first.rar");
    let second = rar_copy("rar50/header_encrypted.rar", "second.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let recorder = asked.clone();
    workspace.set_native_password_prompt(Box::new(move |request: PasswordRequest, _| {
        let close = request
            .close_requested
            .clone()
            .expect("every prompt can be withdrawn");
        recorder.lock().unwrap().push(request.heading);
        Box::pin(UntilWithdrawn(close))
    }));
    workspace.open(first.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(matches!(
        workspace.password_prompt,
        Some(Pending::Asking { .. })
    ));

    // Opening another encrypted file while the first prompt is up.
    workspace.open(second.path.clone(), &context);
    finish_job(&mut workspace);
    for _ in 0..4 {
        workspace.service_native_picker(&NoNativeParent, &context);
    }
    assert_eq!(
        *asked.lock().unwrap(),
        [
            "Enter the password for “first.rar”.",
            "Enter the password for “second.rar”."
        ]
    );
    assert_eq!(workspace.status, "Enter the password for “second.rar”.");
    assert!(matches!(
        workspace.password_prompt,
        Some(Pending::Asking { .. })
    ));
}

#[test]
fn canceling_the_worker_drops_the_unlock_and_lets_the_user_ask_again() {
    let fixture = rar_copy("rar50/password_aes.rar", "files.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let _asked = prompt_answers(&mut workspace, &[Some("password")]);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let document = workspace.document.clone().unwrap();
    workspace.ask_password(
        crate::password_prompt::Purpose::Unlock {
            document,
            entry: Some(0),
            resume: crate::password_prompt::Resume::Test,
        },
        None,
    );
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.unlocking.is_some());
    assert!(workspace.blocks_selection, "a row click cannot cancel it");
    workspace.cancel_worker();
    assert!(workspace.unlocking.is_none());
    assert!(!workspace.password_pending());
    assert_eq!(
        workspace.status,
        "The password for “files.rar” was not checked."
    );
}

#[test]
fn a_typed_password_waits_while_the_workspace_is_busy() {
    let fixture = rar_copy("rar50/password_aes.rar", "files.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let _asked = prompt_answers(&mut workspace, &[Some("password")]);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let document = workspace.document.clone().unwrap();
    workspace.ask_password(
        crate::password_prompt::Purpose::Unlock {
            document: document.clone(),
            entry: None,
            resume: crate::password_prompt::Resume::Test,
        },
        None,
    );
    // An edit is being staged: submitting now would be refused.
    workspace.edit_pending = true;
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(matches!(
        workspace.password_prompt,
        Some(Pending::Ready { .. })
    ));
    workspace.edit_pending = false;
    settle(&mut workspace, &context);
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
}

mod remembered {
    //! Passwords remembered in the system's credential store (#49), with a
    //! store in memory in place of the user's own.

    use super::*;
    use arcforge_core::archive::ArchivePassword;
    use arcforge_core::archive::credentials::{
        CredentialKey, MemoryState, MemoryStore, RememberedPasswords, StoreKind,
    };

    const KIND: StoreKind = StoreKind::Keychain;

    /// A workspace with a store in memory, which the test keeps.
    fn with_store(workspace: &mut ArchiveWorkspace) -> Arc<MemoryStore> {
        let store = Arc::new(MemoryStore::new(KIND));
        workspace.set_credential_store(RememberedPasswords::new(store.clone()));
        store
    }

    /// A prompt that records each request and gives the queued answers,
    /// each with the remember choice as given.
    fn answers(
        workspace: &mut ArchiveWorkspace,
        answers: &[(&str, bool)],
    ) -> Arc<Mutex<Vec<PasswordRequest>>> {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let recorder = asked.clone();
        let mut answers: VecDeque<_> = answers
            .iter()
            .map(|(text, remember)| ((*text).to_owned(), *remember))
            .collect();
        workspace.set_native_password_prompt(Box::new(move |request, _| {
            recorder.lock().unwrap().push(request);
            let answer = match answers.pop_front() {
                Some((text, remember)) => PasswordAnswer::Typed {
                    password: Zeroizing::new(text),
                    confirmation: None,
                    remember,
                },
                None => PasswordAnswer::Cancel,
            };
            Box::pin(std::future::ready(answer))
        }));
        asked
    }

    #[test]
    fn the_window_holds_still_while_it_asks_to_forget_every_password() {
        let fixture = Fixture::new(b"notes.txt");
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        with_store(&mut workspace);
        workspace.set_native_alerts(Box::new(|_, _| Box::pin(std::future::pending())));
        assert!(workspace.workspace_idle());
        workspace.dispatch_command(WorkspaceCommand::ForgetAllRememberedPasswords, &context);
        workspace.service_native_picker(&NoNativeParent, &context);
        assert!(workspace.forget_all_dialog.is_some());
        assert!(!workspace.workspace_idle());
        assert!(workspace.hold_window_close());
        workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
        assert!(workspace.document.is_some());
    }

    /// Run the worker, the store and the prompt until nothing is left.
    fn settle_store(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
        for _ in 0..32 {
            workspace.wait_for_store();
            finish_job(workspace);
            workspace.service_native_picker(&NoNativeParent, context);
            if workspace.current.is_none()
                && !workspace.operations.busy()
                && workspace.password_prompt.is_none()
                && workspace.resume_after_unlock.is_none()
                && workspace.store_jobs.is_empty()
            {
                return;
            }
        }
        panic!("the password prompt and the store did not settle");
    }

    fn account(path: &Path) -> String {
        CredentialKey::for_archive(path)
            .unwrap()
            .account()
            .to_owned()
    }

    /// Put `text` in the store for the archive at `path`.
    fn remember(store: &Arc<MemoryStore>, path: &Path, text: &str) {
        RememberedPasswords::new(store.clone())
            .remember(
                &CredentialKey::for_archive(path).unwrap(),
                &ArchivePassword::new(text.into()).unwrap(),
            )
            .unwrap();
    }

    #[test]
    fn a_checked_choice_remembers_the_password_once_the_archive_accepts_it() {
        let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        let store = with_store(&mut workspace);
        let asked = answers(&mut workspace, &[(SENTINEL, true), ("password", true)]);
        workspace.open(fixture.path.clone(), &context);
        settle_store(&mut workspace, &context);

        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 2, "{asked:?}");
        // Opt-in: the first prompt starts unchecked, and asking again after
        // a wrong password keeps the user's choice.
        assert_eq!(
            asked[0].remember,
            Some(crate::RememberChoice {
                label: KIND.remember_label(),
                checked: false,
            })
        );
        assert!(asked[1].remember.is_some_and(|choice| choice.checked));
        assert!(workspace.document.is_some());
        let account = account(&fixture.path);
        // Looked up once, then written once the archive took the password;
        // the wrong one never reached the store.
        assert_eq!(
            store.calls(),
            [format!("read {account}"), format!("write {account}")]
        );
        assert!(store.holds(b"password"));
        assert!(!store.holds(SENTINEL.as_bytes()));
        assert!(
            workspace
                .status
                .contains("Password remembered in the keychain"),
            "{}",
            workspace.status
        );
        assert_no_sentinel(&workspace, &asked);
    }

    #[test]
    fn a_rar4_password_is_remembered_only_after_a_file_decrypts_with_it() {
        let fixture = rar_copy("rar15_40/encrypted/rar4_password.rar", "old.rar");
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        let store = with_store(&mut workspace);
        let asked = answers(&mut workspace, &[(SENTINEL, true), ("password", true)]);
        workspace.open(fixture.path.clone(), &context);
        settle_store(&mut workspace, &context);
        let document = workspace.document.clone().expect("the archive opened");
        workspace.selected = Some(0);
        workspace.ask_password(
            crate::password_prompt::Purpose::Unlock {
                document: document.clone(),
                entry: Some(0),
                resume: crate::password_prompt::Resume::Preview(0),
            },
            None,
        );
        settle_store(&mut workspace, &context);

        // RAR 4 takes any password until a file decrypts: the wrong one
        // was refused by the preview and never stored; the right one was
        // stored after the preview showed it.
        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 2, "{asked:?}");
        assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
        let account = account(&fixture.path);
        assert_eq!(
            store
                .calls()
                .iter()
                .filter(|call| **call == format!("write {account}"))
                .count(),
            1,
            "{:?}",
            store.calls()
        );
        assert!(store.holds(b"password"));
        assert!(!store.holds(SENTINEL.as_bytes()));
        assert_no_sentinel(&workspace, &asked);
    }

    #[test]
    fn an_unchecked_choice_keeps_the_password_for_the_session_only() {
        let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        let store = with_store(&mut workspace);
        let asked = answers(&mut workspace, &[("password", false)]);
        workspace.open(fixture.path.clone(), &context);
        settle_store(&mut workspace, &context);
        assert_eq!(asked.lock().unwrap().len(), 1);
        assert!(workspace.document.is_some());
        assert_eq!(store.calls(), [format!("read {}", account(&fixture.path))]);
        assert!(store.accounts().is_empty());
    }

    #[test]
    fn a_remembered_password_opens_the_archive_without_asking() {
        let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        let store = with_store(&mut workspace);
        remember(&store, &fixture.path, "password");
        let asked = answers(&mut workspace, &[]);
        workspace.open(fixture.path.clone(), &context);
        settle_store(&mut workspace, &context);

        assert!(asked.lock().unwrap().is_empty());
        let document = workspace.document.as_ref().expect("the archive opened");
        assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
        assert!(
            workspace
                .status
                .starts_with("Used the password remembered in the keychain."),
            "{}",
            workspace.status
        );
        let account = account(&fixture.path);
        assert_eq!(
            store.calls(),
            [format!("write {account}"), format!("read {account}")]
        );
    }

    #[test]
    fn a_wrong_remembered_password_leaves_the_store_and_the_right_one_replaces_it() {
        let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        let store = with_store(&mut workspace);
        remember(&store, &fixture.path, SENTINEL);
        let asked = answers(&mut workspace, &[("password", true)]);
        workspace.open(fixture.path.clone(), &context);
        settle_store(&mut workspace, &context);

        let asked = asked.lock().unwrap();
        // One attempt with the remembered password, then one prompt that
        // says why and starts with the choice to remember checked.
        assert_eq!(asked.len(), 1, "{asked:?}");
        assert!(asked[0].retry);
        assert_eq!(
            asked[0].detail,
            Retry::Remembered(KIND, PasswordEvidence::CheckValue).text()
        );
        assert!(asked[0].remember.is_some_and(|choice| choice.checked));
        assert!(workspace.document.is_some());
        let account = account(&fixture.path);
        assert_eq!(
            store.calls(),
            [
                format!("write {account}"),
                format!("read {account}"),
                format!("delete {account}"),
                format!("write {account}"),
            ]
        );
        assert!(store.holds(b"password"));
        assert!(!store.holds(SENTINEL.as_bytes()));
        assert_no_sentinel(&workspace, &asked);
    }

    #[test]
    fn a_locked_store_asks_says_so_and_reports_that_nothing_was_remembered() {
        let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        let store = with_store(&mut workspace);
        store.set_state(MemoryState::Locked);
        let asked = answers(&mut workspace, &[("password", true)]);
        workspace.open(fixture.path.clone(), &context);
        settle_store(&mut workspace, &context);

        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert!(
            asked[0].detail.ends_with(
                "The keychain is locked, so ArcForge could not look for a remembered password."
            ),
            "{}",
            asked[0].detail
        );
        // A locked store can still be unlocked to remember the password.
        assert!(asked[0].remember.is_some());
        assert!(
            workspace.document.is_some(),
            "the session keeps the password"
        );
        assert!(store.accounts().is_empty());
        assert_eq!(
            workspace.error.as_deref(),
            Some(
                "The password for “locked.rar” was not remembered: The keychain is locked. ArcForge keeps it only while the archive is open."
            )
        );
    }

    #[test]
    fn an_unavailable_store_offers_no_choice_to_remember() {
        let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        let store = with_store(&mut workspace);
        store.set_state(MemoryState::Unavailable);
        let asked = answers(&mut workspace, &[("wrong", true), ("password", true)]);
        workspace.open(fixture.path.clone(), &context);
        settle_store(&mut workspace, &context);

        let asked = asked.lock().unwrap();
        assert_eq!(asked.len(), 2);
        assert!(asked[0].remember.is_none());
        assert_eq!(
            asked[0].detail,
            "Its list of files is encrypted. ArcForge keeps the password only while the archive is open. \
             The keychain cannot be used now, so the password cannot be remembered."
        );
        // Asked again after the wrong password, without a new lookup.
        assert!(asked[1].remember.is_none());
        assert_eq!(asked[1].detail, "The password is not correct. Try again.");
        assert!(workspace.document.is_some());
        // Only the lookup reached the store.
        assert_eq!(store.calls().len(), 1);
    }

    #[test]
    fn forget_removes_the_open_archives_password_and_keeps_the_session() {
        let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        let store = with_store(&mut workspace);
        remember(&store, &fixture.path, "password");
        answers(&mut workspace, &[]);
        workspace.open(fixture.path.clone(), &context);
        settle_store(&mut workspace, &context);
        assert!(workspace.toolbar_state().remembers_passwords);
        assert!(workspace.toolbar_state().can_forget_password);

        workspace.dispatch_command(WorkspaceCommand::ForgetRememberedPassword, &context);
        settle_store(&mut workspace, &context);
        assert!(store.accounts().is_empty());
        assert_eq!(
            workspace.status,
            "Forgot the password remembered in the keychain for “locked.rar”."
        );
        let document = workspace.document.as_ref().expect("still open");
        assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);

        // Again: nothing is left to forget.
        workspace.dispatch_command(WorkspaceCommand::ForgetRememberedPassword, &context);
        settle_store(&mut workspace, &context);
        assert_eq!(
            workspace.status,
            "No password for “locked.rar” was remembered in the keychain."
        );
    }

    #[test]
    fn without_a_store_no_choice_is_offered_and_no_command_exists() {
        let fixture = rar_copy("rar50/header_encrypted.rar", "locked.rar");
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        let asked = answers(&mut workspace, &[("password", true)]);
        workspace.open(fixture.path.clone(), &context);
        settle_store(&mut workspace, &context);
        assert!(asked.lock().unwrap()[0].remember.is_none());
        let toolbar = workspace.toolbar_state();
        assert!(!toolbar.remembers_passwords);
        assert!(!toolbar.can_forget_password);
        assert!(!toolbar.can_forget_all_passwords);
    }
}

/// Open the RAR 4 sample whose file is encrypted behind readable headers,
/// with its one file renamed.
fn renamed_rar4(context: &egui::Context, workspace: &mut ArchiveWorkspace) -> Fixture {
    let fixture = rar_copy("rar15_40/encrypted/rar4_password.rar", "old.rar");
    workspace.open(fixture.path.clone(), context);
    settle(workspace, context);
    workspace.edit(
        crate::edits::EditAction::Rename {
            key: RowKey::Entry(0),
            name: "renamed.txt".into(),
        },
        context,
    );
    settle(workspace, context);
    assert!(workspace.has_staged_edits(), "{:?}", workspace.error);
    fixture
}

/// A save writes encrypted files again with the session's password, so it
/// asks for one first. A RAR 4 file shows a wrong password only once it is
/// decoded, which the save does before it writes anything; it then asks
/// again and saves with the right one (#507).
#[test]
fn a_save_asks_for_the_password_again_after_a_wrong_one_and_then_saves() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt_answers(&mut workspace, &[Some(SENTINEL), Some("password")]);
    let fixture = renamed_rar4(&context, &mut workspace);
    assert!(
        asked.lock().unwrap().is_empty(),
        "readable headers open as they are"
    );
    let original = fs::read(&fixture.path).unwrap();
    let output = fixture.directory.join("saved.rar");
    workspace.start_save(SaveDestination::NewFile(output.clone()), &context);
    settle(&mut workspace, &context);

    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(
        asked[1].detail,
        Retry::Wrong(PasswordEvidence::Checksum).text()
    );
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(!workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    let saved = arcforge_core::archive::open_archive_with_password(
        &output,
        &arcforge_core::archive::FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &arcforge_core::archive::CancellationToken::new(),
        Some(&arcforge_core::archive::ArchivePassword::new("password".into()).unwrap()),
    )
    .unwrap();
    assert!(
        saved
            .entries
            .iter()
            .any(|entry| entry.name.display == "renamed.txt" && entry.encrypted)
    );
    assert_no_sentinel(&workspace, &asked);
}

/// A RAR 5 archive whose files are plain and whose comment is encrypted
/// with `edit-sentinel-507-Пароль`, as rars wrote it for the core tests.
fn encrypted_comment_rar() -> Fixture {
    let mut fixture = Fixture::new(b"unused.txt");
    fs::remove_file(&fixture.path).unwrap();
    fixture.path = fixture.directory.join("comment.rar");
    let hex: String = include_str!("../../../../tests/fixtures/rar-encrypted-comment.hex")
        .split_whitespace()
        .collect();
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect();
    fs::write(&fixture.path, bytes).unwrap();
    fixture
}

/// Only the comment is encrypted, so no file's check value refuses a wrong
/// password when it is typed. The save refuses it when it reads the
/// comment, naming no entry, and then asks again and saves (#507).
#[test]
fn a_save_asks_again_when_the_encrypted_comment_refuses_the_password() {
    const PASSWORD: &str = "edit-sentinel-507-Пароль";
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt_answers(&mut workspace, &[Some(SENTINEL), Some(PASSWORD)]);
    let fixture = encrypted_comment_rar();
    workspace.open(fixture.path.clone(), &context);
    settle(&mut workspace, &context);
    workspace.edit(
        crate::edits::EditAction::Rename {
            key: RowKey::Entry(0),
            name: "renamed.txt".into(),
        },
        &context,
    );
    settle(&mut workspace, &context);
    assert!(workspace.has_staged_edits(), "{:?}", workspace.error);
    let original = fs::read(&fixture.path).unwrap();
    let output = fixture.directory.join("saved.rar");
    workspace.start_save(SaveDestination::NewFile(output.clone()), &context);
    settle(&mut workspace, &context);

    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked[0].detail.starts_with("Its comment is encrypted"));
    assert_eq!(
        asked[1].detail,
        Retry::Wrong(PasswordEvidence::Checksum).text()
    );
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(!workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    let saved = arcforge_core::archive::open_archive_with_password(
        &output,
        &arcforge_core::archive::FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &arcforge_core::archive::CancellationToken::new(),
        Some(&arcforge_core::archive::ArchivePassword::new(PASSWORD.into()).unwrap()),
    )
    .unwrap();
    assert_eq!(saved.entries[0].name.display, "renamed.txt");
    assert_no_sentinel(&workspace, &asked);
}

#[test]
fn a_canceled_password_prompt_saves_nothing_and_keeps_the_edits() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt_answers(&mut workspace, &[None]);
    let fixture = renamed_rar4(&context, &mut workspace);
    let original = fs::read(&fixture.path).unwrap();
    workspace.start_save(SaveDestination::ReplaceSource, &context);
    settle(&mut workspace, &context);

    assert_eq!(asked.lock().unwrap().len(), 1);
    assert!(workspace.has_staged_edits());
    assert!(workspace.saving.is_none());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert_eq!(
        fs::read_dir(&fixture.directory).unwrap().count(),
        1,
        "nothing but the archive"
    );
}

/// Save in the close alert waits for the password a save asks for, then
/// saves and closes.
#[test]
fn closing_with_save_waits_for_the_password_then_saves_and_closes() {
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt_answers(&mut workspace, &[Some("password")]);
    let fixture = renamed_rar4(&context, &mut workspace);
    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    workspace.answer_transition(Decision::Save, &context);
    assert!(workspace.password_pending());
    workspace.resume_transition(&context);
    assert!(workspace.transition.is_some(), "{}", workspace.status);
    for _ in 0..16 {
        if workspace.document.is_none() {
            break;
        }
        workspace.service_native_picker(&NoNativeParent, &context);
        finish_job(&mut workspace);
        workspace.resume_transition(&context);
    }
    assert!(workspace.document.is_none(), "{}", workspace.status);
    assert!(workspace.transition.is_none());
    assert_eq!(asked.lock().unwrap().len(), 1);
    let saved = arcforge_core::archive::open_archive_with_password(
        &fixture.path,
        &arcforge_core::archive::FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &arcforge_core::archive::CancellationToken::new(),
        Some(&arcforge_core::archive::ArchivePassword::new("password".into()).unwrap()),
    )
    .unwrap();
    assert_eq!(saved.entries[0].name.display, "renamed.txt");
}

/// The bytes of a rars fixture.
fn rar_bytes(fixture: &str) -> Vec<u8> {
    fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rars")
            .join(fixture),
    )
    .unwrap()
}

/// An archive inside another whose list of files is encrypted asks with
/// the native prompt, naming it and its parent, and again after a wrong
/// password (#54). The store names files, so it is not offered.
#[test]
fn an_archive_inside_another_asks_for_its_own_password_naming_its_parent() {
    let context = egui::Context::default();
    let fixture = Fixture::new(b"unused.txt");
    let locked = rar_bytes("rar50/header_encrypted.rar");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"docs/locked.rar", &locked)]),
    )
    .unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    let parent = workspace.document.clone().unwrap();
    let asked = prompt_answers(&mut workspace, &[Some(SENTINEL), Some("password")]);
    workspace.open_entry_as_archive(0, &context);
    finish_job(&mut workspace);
    assert!(workspace.open_failure.is_none());
    assert_eq!(workspace.levels.depth(), 0, "nothing opens without it");
    settle(&mut workspace, &context);

    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(
        asked[0].heading,
        "Enter the password for “locked.rar” in “fixture.zip”."
    );
    assert!(asked[0].detail.contains("list of files is encrypted"));
    assert!(asked[0].remember.is_none());
    assert!(!asked[0].retry);
    assert!(asked[1].retry);
    assert_eq!(workspace.levels.depth(), 1, "{}", workspace.status);
    let document = workspace.document.as_ref().unwrap();
    assert!(!Arc::ptr_eq(document, &parent));
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
    assert_eq!(workspace.toolbar_state().title, "locked.rar");
    assert!(!workspace.can_forget_remembered_password());
    assert_no_sentinel(&workspace, &asked);
}

/// An entry encrypted in its parent is read with the parent's password,
/// asked first with the parent's prompt; the open then goes on (#54).
#[test]
fn an_encrypted_entry_asks_for_the_parent_s_password_before_it_is_copied() {
    let fixture = rar_copy("rar50/password_aes.rar", "files.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let asked = prompt_answers(&mut workspace, &[Some("password")]);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let document = workspace.document.clone().expect("the archive opened");
    assert!(crate::password_prompt::needed_for(&document, 0));

    workspace.open_entry_as_archive(0, &context);
    assert!(
        workspace.current.is_none(),
        "nothing is read before the password"
    );
    settle(&mut workspace, &context);
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1, "{asked:?} {:?}", workspace.error);
    assert_eq!(asked[0].heading, "Enter the password for “files.rar”.");
    assert!(asked[0].detail.contains("files are encrypted"));
    assert_eq!(document.snapshot.password_status(), PasswordStatus::Checked);
    // The entry was decrypted and copied; its content is no archive.
    assert_eq!(workspace.levels.depth(), 0);
    assert!(
        workspace.status.contains("” in “files.rar” is"),
        "{} {:?}",
        workspace.status,
        workspace.error
    );
}

/// The status line names the archive a password was for: inside another,
/// the child, as its prompt does (#54).
#[test]
fn a_password_for_an_archive_inside_another_names_it_in_the_status() {
    use crate::password_prompt::{Resume, Source, Unlocking};
    let context = egui::Context::default();
    let fixture = Fixture::new(b"unused.txt");
    let files = rar_bytes("rar50/password_aes.rar");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"docs/files.rar", &files)]),
    )
    .unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.open_entry_as_archive(0, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.levels.depth(), 1, "{}", workspace.status);
    let child = workspace.document.clone().unwrap();
    let unlocking = |workspace: &ArchiveWorkspace| Unlocking {
        ticket: Ticket {
            generation: workspace.generation,
            request: 1,
        },
        document: Arc::clone(&child),
        entry: Some(0),
        resume: Resume::Preview(0),
        source: Source::Typed { remember: false },
    };
    workspace.finish_unlock(unlocking(&workspace), Ok(()));
    assert_eq!(workspace.status, "Password accepted for “files.rar”.");
    workspace.finish_unlock(unlocking(&workspace), Err(ArchiveError::Cancelled));
    assert_eq!(
        workspace.status,
        "The password for “files.rar” was not checked."
    );
    workspace.unlocking = Some(unlocking(&workspace));
    workspace.status.clear();
    workspace.unlock_canceled();
    assert_eq!(
        workspace.status,
        "The password for “files.rar” was not checked."
    );
}

#[test]
fn windows_replacement_waits_for_a_password_without_losing_the_previous_view() {
    let current = Fixture::new(b"Keep.txt");
    let locked = rar_copy("rar50/header_encrypted.rar", "locked.rar");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&current, &context);
    workspace.windows_workspace = true;
    select_entry(&mut workspace, "Keep.txt");
    let token = workspace.document_token;
    let asked = prompt_answers(&mut workspace, &[None, Some("wrong"), Some("password")]);
    workspace.open(locked.path.clone(), &context);
    settle(&mut workspace, &context);
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        current.path
    );
    assert!(workspace.selected.is_some());
    assert_eq!(workspace.document_token, token);
    workspace.open(locked.path.clone(), &context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 3);
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        locked.path
    );
    assert!(workspace.selected.is_none());
    assert_ne!(workspace.document_token, token);
}
