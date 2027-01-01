//! Temporary copies for other apps (#39): a decrypted copy goes with its
//! document, every copy is released when ArcForge quits, a changed one is
//! asked about with a native alert first, and what a crashed session left
//! is offered for recovery without naming decrypted files.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::*;
use crate::file_picker::{FilePickerFuture, FilePickerMode, FilePickerRequest};
use crate::open_with::{Application, Applications, ChooserFuture};
use crate::temporary_copies::Why;
use crate::{PasswordAnswer, Zeroizing};
use arcforge_core::archive::temporary::{CopyOrigin, Sensitivity, Session};
use arcforge_core::archive::{ArchivePassword, open_archive_with_password};

/// An app that records the files it was handed.
#[derive(Default)]
struct Opener(Mutex<Vec<PathBuf>>);

impl Applications for Opener {
    fn list(&self, _: &str, _: Option<u16>) -> Result<Vec<Application>, String> {
        Ok(Vec::new())
    }

    fn open(&self, path: &Path, _: &str, _app: &Application) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        if _app.id == "reject-test-copy" {
            return Err(format!("Could not open {}", path.display()));
        }
        self.0.lock().unwrap().push(path.to_path_buf());
        Ok(())
    }

    fn chooser(&self, _: AlertParent) -> Option<ChooserFuture> {
        None
    }

    fn has_chooser(&self) -> bool {
        false
    }
}

fn editor() -> Application {
    Application {
        id: "/apps/Zed".into(),
        name: "Zed".into(),
        default: false,
        #[cfg(windows)]
        windows_icon: None,
    }
}

thread_local! {
    static PANEL_ANSWER: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static PANEL_REQUESTS: RefCell<Vec<FilePickerRequest>> = const { RefCell::new(Vec::new()) };
}

/// The native panel: records the request and answers what the test set.
fn panel(request: &FilePickerRequest, _: AlertParent) -> Option<FilePickerFuture> {
    PANEL_REQUESTS.with(|requests| requests.borrow_mut().push(request.clone()));
    let answer = PANEL_ANSWER.with(|answer| answer.borrow().clone());
    Some(Box::pin(std::future::ready(Ok(
        answer.map(|path| crate::file_picker::Picked::paths(vec![path]))
    ))))
}

/// Native alerts that record each one and give the queued answers, then
/// Cancel.
pub(super) fn script_alerts(
    workspace: &mut ArchiveWorkspace,
    answers: &[NativeAlertAnswer],
) -> Arc<Mutex<Vec<NativeAlert>>> {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let recorder = asked.clone();
    let mut answers: VecDeque<_> = answers.iter().cloned().collect();
    workspace.set_native_alerts(Box::new(move |alert, _| {
        recorder.lock().unwrap().push(alert);
        let answer = answers.pop_front().unwrap_or(NativeAlertAnswer::Cancel);
        Box::pin(std::future::ready(answer))
    }));
    workspace.set_native_file_picker(panel);
    asked
}

/// Run the worker, the background file work and the prompts until nothing
/// is left to do.
pub(super) fn settle(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    for _ in 0..32 {
        finish_job(workspace);
        workspace.finish_temporary_work();
        workspace.service_native_picker(&NoNativeParent, context);
        if workspace.current.is_none()
            && workspace.password_prompt.is_none()
            && workspace.resume_after_unlock.is_none()
            && workspace.temporary.settled()
        {
            return;
        }
    }
    panic!("the workspace did not settle");
}

fn take_recovery_open(workspace: &mut ArchiveWorkspace, context: &egui::Context) -> PathBuf {
    (0..32)
        .find_map(|_| {
            workspace.finish_temporary_work();
            workspace.service_native_picker(&NoNativeParent, context);
            workspace.take_window_open_request()
        })
        .expect("recovery asked the desktop to route the archive")
}

fn route_recovery_open(workspace: &mut ArchiveWorkspace, context: &egui::Context, source: &Path) {
    let path = take_recovery_open(workspace, context);
    assert_eq!(path, source);
    // The target may paint again while the host resolves its file identity.
    workspace.service_native_picker(&NoNativeParent, context);
    assert!(workspace.document.is_none());
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(workspace.finish_window_open_request(&path));
    workspace.open_routed_archive(path, context);
    settle(workspace, context);
}

#[test]
fn recovery_keeps_the_edited_copy_when_another_window_owns_the_archive() {
    let fixture = Fixture::new(b"notes.txt");
    let original = fs::read(&fixture.path).unwrap();
    let root = fixture.directory.join("sessions");
    let copy = left_dragged_edit(&fixture, &root);
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_managed_windows();
    workspace.temporary.set_root(root);
    let _asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(2)]);

    workspace.begin_temporary_session(&context);
    let path = take_recovery_open(&mut workspace, &context);
    assert_eq!(path, fixture.path);
    assert!(workspace.finish_window_open_request(&path));
    workspace.keep_recovery_for_other_archive_window(&path);
    settle(&mut workspace, &context);

    assert!(workspace.document.is_none());
    assert!(
        workspace
            .error
            .as_deref()
            .is_some_and(|error| error.contains("already open in another ArcForge window"))
    );
    assert_eq!(fs::read(copy).unwrap(), b"editor saved after quit");
    assert_eq!(fs::read(path).unwrap(), original);
}

/// A copy of the AES RAR 5 fixture, whose files are encrypted with the
/// password "password".
fn encrypted_fixture() -> Fixture {
    let mut fixture = Fixture::new(b"unused.txt");
    fs::remove_file(&fixture.path).unwrap();
    fixture.path = fixture.directory.join("files.rar");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rars/rar50/password_aes.rar"),
        &fixture.path,
    )
    .unwrap();
    fixture
}

/// The workspace with `fixture` open, a temporary root of its own, and the
/// password prompt answering "password".
pub(super) fn workspace_for(fixture: &Fixture, context: &egui::Context) -> ArchiveWorkspace {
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
    workspace.open(fixture.path.clone(), context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_some(), "{:?}", workspace.error);
    workspace
}

/// Open the archive's first file in a fake app and return the copy's path.
fn open_first_file(workspace: &mut ArchiveWorkspace, context: &egui::Context) -> PathBuf {
    let document = workspace.document.clone().unwrap();
    let opener = Arc::new(Opener::default());
    workspace.submit_open_file(
        document,
        0,
        Arc::new(open_file::Handoff::Application(opener.clone(), editor())),
        "Opening…",
        context,
    );
    settle(workspace, context);
    let opened = opener.0.lock().unwrap().clone();
    let [path] = opened.as_slice() else {
        panic!("{:?} {:?}", workspace.status, workspace.error);
    };
    path.clone()
}

fn first_name(workspace: &ArchiveWorkspace) -> String {
    let document = workspace.document.as_ref().unwrap();
    let name = &document.snapshot.entries[0].name.display;
    Path::new(name)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

fn sample_editor(workspace: &mut ArchiveWorkspace, now: &mut Instant) {
    *now = (*now).max(Instant::now()) + Duration::from_secs(1);
    if let Some(reason) = workspace.temporary.editors.sample(*now) {
        workspace.error = Some(reason);
    }
}

fn show_editor_offer(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    workspace.service_native_picker(&NoNativeParent, context);
}

#[test]
fn an_editor_document_package_is_preserved_and_explained() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[]);
    let path = open_first_file(&mut workspace, &context);
    let mut now = Instant::now();
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    let document = path.join("data");
    fs::write(&document, b"saved document bundle").unwrap();

    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    let error = workspace.error.as_deref().unwrap();
    assert!(error.contains("document package") && error.contains("Use Save As in the editor"));
    assert!(asked.lock().unwrap().is_empty());
    assert!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .edits
            .files()
            .replaced
            .is_empty()
    );
    assert_eq!(fs::read(document).unwrap(), b"saved document bundle");
}

#[test]
fn opt_in_cannot_hide_a_conflict_with_an_unconfirmed_editor_save() {
    use crate::row_menu::{MenuCommand, MenuEntry};
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[]);
    let path = open_first_file(&mut workspace, &context);
    let mut now = Instant::now();
    workspace.run_menu_command(
        MenuCommand::SetAutomaticEditorSaves {
            entry: 0,
            enabled: true,
        },
        &context,
    );
    fs::write(&path, b"unconfirmed editor work").unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    workspace.source_changed = true;
    let row = workspace
        .rows
        .iter()
        .position(|row| row.entry == Some(0))
        .unwrap();
    workspace.select_row(row, egui::Modifiers::NONE);
    let document = workspace.document.as_ref().unwrap();
    let menu = workspace.row_menu(document, &RowKey::Entry(0));
    assert!(menu.iter().any(|item| matches!(
        item,
        MenuEntry::Item {
            command: MenuCommand::SetAutomaticEditorSaves {
                entry: 0,
                enabled: false
            },
            enabled: true,
            checked: Some(true),
            ..
        }
    )));
    show_editor_offer(&mut workspace, &context);
    let alert = asked.lock().unwrap()[0].clone();
    assert_eq!(alert.actions[0].label, "Keep…");
    assert_eq!(
        alert.question,
        "Do you want to keep the changes to “notes.txt”?"
    );
    assert!(
        alert
            .detail
            .starts_with("“fixture.zip” cannot be updated. The original archive has changed."),
        "{}",
        alert.detail
    );
    assert!(!workspace.toolbar_state().dirty);
}

#[test]
fn only_a_completed_save_is_staged_automatically_after_opt_in() {
    use crate::row_menu::MenuCommand::SetAutomaticEditorSaves;
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[]);
    let path = open_first_file(&mut workspace, &context);
    let session = workspace.temporary.session().unwrap();
    let mut now = Instant::now();

    workspace.run_menu_command(
        SetAutomaticEditorSaves {
            entry: 0,
            enabled: true,
        },
        &context,
    );
    assert!(workspace.status.contains("editor's save hook"));
    let peer = path.with_extension("editor-replacement");
    fs::write(&peer, b"paused").unwrap();
    fs::rename(&peer, &path).unwrap();
    for _ in 0..4 {
        sample_editor(&mut workspace, &mut now);
    }
    show_editor_offer(&mut workspace, &context);
    assert!(!workspace.toolbar_state().dirty);
    assert!(asked.lock().unwrap().is_empty());

    fs::write(&path, b"finished version").unwrap();
    // Fingerprint of the bytes reported by the cooperating test editor.
    let completed = [
        180, 225, 92, 8, 97, 213, 134, 202, 51, 57, 118, 169, 191, 45, 132, 67, 33, 91, 151, 185,
        17, 218, 34, 180, 17, 126, 159, 225, 43, 109, 251, 226,
    ];
    assert!(
        session
            .record_editor_save(&path, completed, &CancellationToken::default())
            .unwrap()
    );
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    finish_job(&mut workspace);
    assert!(asked.lock().unwrap().is_empty());
    let files = workspace.document.as_ref().unwrap().edits.files();
    assert_eq!(
        fs::read(&files.replaced[&0].source).unwrap(),
        b"finished version"
    );

    // The receipt cannot authorize a later save. Disabling while the
    // editor has moved its copy aside restores manual review.
    fs::rename(&path, &peer).unwrap();
    sample_editor(&mut workspace, &mut now);
    workspace.run_menu_command(
        SetAutomaticEditorSaves {
            entry: 0,
            enabled: false,
        },
        &context,
    );
    fs::write(&path, b"new output").unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap()[0].actions[0].label, "Update");
}

#[test]
fn a_directly_recreated_editor_file_does_not_stage_during_a_paused_write() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(0), NativeAlertAnswer::Action(0)],
    );
    let path = open_first_file(&mut workspace, &context);
    let mut now = Instant::now();
    let moved = path.with_extension("backup");
    fs::rename(&path, &moved).unwrap();
    // Some editors temporarily remove the working path before writing the
    // replacement. Its absence cannot become an empty staged entry.
    for _ in 0..2 {
        sample_editor(&mut workspace, &mut now);
    }
    show_editor_offer(&mut workspace, &context);
    assert!(asked.lock().unwrap().is_empty());
    assert!(!workspace.toolbar_state().dirty);

    fs::write(&path, b"partial").unwrap();
    for _ in 0..4 {
        sample_editor(&mut workspace, &mut now);
    }
    show_editor_offer(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert!(!workspace.toolbar_state().dirty);

    // The editor completes the save while the review is still open.
    fs::write(&path, b"finished in-place save").unwrap();
    settle(&mut workspace, &context);
    assert!(!workspace.toolbar_state().dirty);
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 2);
    let updated = &workspace.document.as_ref().unwrap().edits.files().replaced[&0].source;
    assert_eq!(fs::read(updated).unwrap(), b"finished in-place save");
}

#[test]
fn a_large_editor_save_is_offered_only_after_its_contents_settle() {
    let fixture = Fixture::new(b"notes.txt");
    let untouched = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(0)]);
    let path = open_first_file(&mut workspace, &context);
    let mut now = Instant::now();
    let edited_size = 32 * 1024 * 1024 + 1;
    fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(edited_size)
        .unwrap();

    // The first probe reads only part of the file, and the second completes
    // one observation. Neither is enough by itself to offer a save.
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    assert!(asked.lock().unwrap().is_empty());

    // Some volumes require another fingerprint because the file stamp
    // cannot support reuse of the first observation.
    for _ in 0..2 {
        workspace.finish_temporary_work();
        sample_editor(&mut workspace, &mut now);
        show_editor_offer(&mut workspace, &context);
        if !asked.lock().unwrap().is_empty() {
            break;
        }
    }
    assert_eq!(asked.lock().unwrap()[0].actions[0].label, "Update");
    settle(&mut workspace, &context);
    let document = workspace.document.as_ref().unwrap();
    let pinned = &document.edits.files().replaced[&0];
    assert_eq!(fs::metadata(&pinned.source).unwrap().len(), edited_size);
    assert_eq!(fs::read(&fixture.path).unwrap(), untouched);
}

#[test]
fn editor_save_stages_the_approved_bytes_for_one_entry_and_can_be_undone() {
    let fixture = Fixture::new(b"unused.txt");
    let original = stored_zip_entries(&[(b"A/notes.txt", b"first"), (b"B/notes.txt", b"second")]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(
        &mut workspace,
        &[
            NativeAlertAnswer::Action(0),
            NativeAlertAnswer::Action(0),
            NativeAlertAnswer::Action(0),
        ],
    );
    let path = open_first_file(&mut workspace, &context);
    let mut now = Instant::now();

    fs::write(&path, b"").unwrap();
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    assert!(asked.lock().unwrap().is_empty());
    fs::write(&path, b"first changed").unwrap();
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    assert!(asked.lock().unwrap().is_empty());
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    let update_mnemonics: Vec<_> = asked.lock().unwrap()[0]
        .actions
        .iter()
        .map(|action| crate::zenity::with_mnemonic(&action.label, action.access_key))
        .collect();
    assert_eq!(update_mnemonics, ["_Update", "Stop _Watching", "_Not Now"]);
    assert_eq!(
        asked.lock().unwrap()[0].question,
        "Do you want to update “notes.txt” in “fixture.zip”?"
    );
    settle(&mut workspace, &context);
    assert!(workspace.toolbar_state().dirty, "{:?}", workspace.error);

    // Another save from the same editor can update its own replacement.
    let peer = path.with_extension("editor-replacement");
    fs::write(&peer, b"latest approved").unwrap();
    fs::rename(&peer, &path).unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 2);

    // Restoring the original text still supersedes the earlier staged edit.
    fs::write(&path, b"first").unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 3);
    for (command, expected) in [
        (WorkspaceCommand::Undo, &b"latest approved"[..]),
        (WorkspaceCommand::Redo, &b"first"[..]),
    ] {
        workspace.dispatch_command(command, &context);
        finish_job(&mut workspace);
        let files = workspace.document.as_ref().unwrap().edits.files();
        assert_eq!(files.replaced.len(), 1);
        assert_eq!(fs::read(&files.replaced[&0].source).unwrap(), expected);
    }

    fs::write(&path, b"another unsaved-to-archive version").unwrap();
    let saved = fixture.directory.join("edited.zip");
    workspace.start_save_as(saved.clone(), &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.path(), saved);
    for (entry, expected) in [(0, &b"first"[..]), (1, &b"second"[..])] {
        let payload = arcforge_core::archive::preview_entry_payload(
            &document.source,
            entry,
            &ArchiveLimits::default(),
            &CancellationToken::default(),
        )
        .unwrap();
        assert_eq!(payload.bytes.as_slice(), expected);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_delete_restores_the_staged_replacement_and_its_selection() {
    let fixture = Fixture::new(b"unused.txt");
    let original = stored_zip_entries(&[(b"B.txt", b"second"), (b"C.txt", b"third")]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(0)]);
    let path = open_first_file(&mut workspace, &context);
    let mut now = Instant::now();
    fs::write(&path, b"edited").unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert_eq!(staged_bytes(&workspace).unwrap(), b"edited");
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    for (command, id) in [
        (WorkspaceCommand::DeleteSelected, 1),
        (WorkspaceCommand::Undo, 0),
        (WorkspaceCommand::Redo, 1),
    ] {
        workspace.dispatch_command(command, &context);
        finish_job(&mut workspace);
        assert_eq!(workspace.selected, Some(id));
        assert_eq!(workspace.keyboard_row_key(), Some(RowKey::Entry(id)));
        assert_eq!(
            staged_bytes(&workspace),
            (id == 0).then(|| b"edited".to_vec())
        );
        assert_eq!(fs::read(&fixture.path).unwrap(), original);
    }
}

#[test]
fn editor_follows_a_folder_rename_and_preserves_its_copy_after_deletion() {
    let fixture = Fixture::new(b"unused.txt");
    let original = stored_zip_entries(&[(b"A/notes.txt", b"first"), (b"B/notes.txt", b"second")]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(0), NativeAlertAnswer::Action(0)],
    );
    let path = open_first_file(&mut workspace, &context);
    workspace.edit(
        EditAction::Rename {
            key: RowKey::Folder("A/".into()),
            name: "Renamed".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);

    let mut now = Instant::now();
    fs::write(&path, b"edit for A").unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    settle(&mut workspace, &context);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(
        document.edits.changes().renamed.get(&0).map(AsRef::as_ref),
        Some("Renamed/notes.txt")
    );
    assert_eq!(document.edits.files().replaced.len(), 1);
    assert_eq!(
        fs::read(&document.edits.files().replaced[&0].source).unwrap(),
        b"edit for A"
    );

    workspace.edit(
        EditAction::Delete {
            ids: BTreeSet::from([0]),
            folders: BTreeSet::new(),
            staged: BTreeSet::new(),
        },
        &context,
    );
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().unwrap();
    assert!(document.entry(0).is_none());

    let destination = fixture.directory.join("kept.txt");
    PANEL_ANSWER.with(|answer| *answer.borrow_mut() = Some(destination.clone()));
    fs::write(&path, b"edit after deletion").unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    settle(&mut workspace, &context);

    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[0].actions[0].label, "Update");
    assert_eq!(asked[1].actions[0].label, "Keep…");
    assert!(asked[1].detail.contains("original entry has been removed"));
    assert_eq!(fs::read(destination).unwrap(), b"edit after deletion");
    assert_eq!(fs::read(path).unwrap(), b"edit after deletion");
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    let document = workspace.document.as_ref().unwrap();
    assert!(document.edits.files().replaced.is_empty());
    assert!(document.entry(0).is_none());
    assert_eq!(document.entry(1).unwrap().name.display, "B/notes.txt");
    drop(asked);

    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    let restored = &workspace.document.as_ref().unwrap().edits.files().replaced[&0];
    assert_eq!(fs::read(&restored.source).unwrap(), b"edit for A");
    workspace.dispatch_command(WorkspaceCommand::Redo, &context);
    finish_job(&mut workspace);

    let saved = fixture.directory.join("edited.zip");
    workspace.start_save_as(saved.clone(), &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.path(), saved);
    assert_eq!(document.snapshot.entries.len(), 1);
    assert_eq!(document.snapshot.entries[0].name.display, "B/notes.txt");
    let remaining = arcforge_core::archive::preview_entry_payload(
        &document.source,
        0,
        &ArchiveLimits::default(),
        &CancellationToken::default(),
    )
    .unwrap();
    assert_eq!(remaining.bytes.as_slice(), b"second");
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn ignoring_an_editor_save_watches_for_the_next_and_stopping_preserves_the_copy() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(2), NativeAlertAnswer::Action(1)],
    );
    let path = open_first_file(&mut workspace, &context);
    let original = fs::read(&path).unwrap();
    let mut now = Instant::now();
    fs::write(&path, b"ignore these edits").unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    settle(&mut workspace, &context);

    // Save the same bytes via a different file identity and skip a missing
    // sample, as happens while a rename-based editor swaps the files.
    let peer = path.with_extension("editor-replacement");
    fs::rename(&path, &peer).unwrap();
    sample_editor(&mut workspace, &mut now);
    fs::write(&path, fs::read(&peer).unwrap()).unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 1);

    // Restore the baseline, then make the first edit again. Not Now
    // applies only until an intervening stable save.
    fs::write(&path, original).unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 1);
    fs::write(&path, b"ignore these edits").unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 2);
    assert_eq!(fs::read(&path).unwrap(), b"ignore these edits");
    assert!(!workspace.toolbar_state().dirty);
    assert_eq!(workspace.temporary.copies().len(), 1);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert_eq!(asked.lock().unwrap().len(), 2);
}

#[test]
fn external_archive_change_routes_editor_bytes_to_save_copy() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(0), NativeAlertAnswer::Action(0)],
    );
    let path = open_first_file(&mut workspace, &context);
    let destination = fixture.directory.join("kept.txt");
    PANEL_ANSWER.with(|answer| *answer.borrow_mut() = Some(destination.clone()));
    let mut now = Instant::now();
    fs::write(&path, b"editor contents").unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    let other_archive = stored_zip_entries(&[(b"other.txt", b"someone else's archive")]);
    fs::write(&fixture.path, &other_archive).unwrap();
    settle(&mut workspace, &context);
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[1].actions[0].label, "Keep…");
    assert!(asked[1].detail.contains("original archive has changed"));
    assert_eq!(fs::read(destination).unwrap(), b"editor contents");
    assert_eq!(fs::read(&path).unwrap(), b"editor contents");
    assert_eq!(workspace.temporary.copies().len(), 1);
    assert_eq!(fs::read(&fixture.path).unwrap(), other_archive);
    assert!(!workspace.toolbar_state().dirty);
}

#[cfg(target_os = "macos")]
#[test]
fn mac_canceling_keep_after_save_as_returns_to_the_original_editor_decision() {
    let fixture = Fixture::new(b"Notes.txt");
    let original = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(0), NativeAlertAnswer::Action(0)],
    );
    let path = open_first_file(&mut workspace, &context);
    let mut now = Instant::now();
    fs::write(&path, b"first revision").unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    settle(&mut workspace, &context);
    assert!(workspace.has_staged_edits());
    let saved = fixture.directory.join("Separate.zip");
    workspace.start_save_as(saved.clone(), &context);
    settle(&mut workspace, &context);
    assert_eq!(workspace.document.as_ref().unwrap().snapshot.path(), saved);
    let separate = fs::read(&saved).unwrap();
    PANEL_ANSWER.with(|answer| *answer.borrow_mut() = None);
    PANEL_REQUESTS.with(|requests| requests.borrow_mut().clear());
    fs::write(&path, b"second revision").unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    settle(&mut workspace, &context);
    show_editor_offer(&mut workspace, &context);
    let alerts = asked.lock().unwrap();
    assert_eq!(alerts[1].actions[0].label, "Keep…", "{alerts:?}");
    assert!(
        alerts[1].question.contains("fixture.zip") || alerts[1].detail.contains("fixture.zip"),
        "{alerts:?}"
    );
    PANEL_REQUESTS.with(|requests| assert_eq!(requests.borrow().len(), 1));
    assert_eq!(alerts.len(), 3, "Cancel should restore the Keep decision");
    assert_eq!(alerts[1].detail, alerts[2].detail);
    assert_eq!(alerts[1].question, alerts[2].question);
    drop(alerts);
    settle(&mut workspace, &context);
    assert_eq!(fs::read(path).unwrap(), b"second revision");
    assert_eq!(fs::read(saved).unwrap(), separate);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert!(!workspace.has_staged_edits());
}

#[cfg(target_os = "macos")]
#[test]
fn mac_a_new_save_while_canceling_keep_replaces_the_old_offer() {
    let fixture = Fixture::new(b"Notes.txt");
    let original = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(0), NativeAlertAnswer::Action(0)],
    );
    let path = open_first_file(&mut workspace, &context);
    let mut now = Instant::now();
    workspace.source_changed = true;
    PANEL_ANSWER.with(|answer| *answer.borrow_mut() = None);
    PANEL_REQUESTS.with(|requests| requests.borrow_mut().clear());
    fs::write(&path, b"old revision").unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    show_editor_offer(&mut workspace, &context);
    PANEL_REQUESTS.with(|requests| assert_eq!(requests.borrow().len(), 1));
    // The first Save panel is waiting to return Cancel.
    fs::write(&path, b"a later revision").unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    let kept = fixture.directory.join("kept.txt");
    PANEL_ANSWER.with(|answer| *answer.borrow_mut() = Some(kept.clone()));
    settle(&mut workspace, &context);
    PANEL_REQUESTS.with(|requests| assert_eq!(requests.borrow().len(), 2));
    let alerts = asked.lock().unwrap();
    assert_eq!(alerts.len(), 2);
    assert!(alerts.iter().all(|alert| alert.actions[0].label == "Keep…"));
    assert_eq!(fs::read(kept).unwrap(), b"a later revision");
    assert_eq!(fs::read(path).unwrap(), b"a later revision");
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert!(!workspace.has_staged_edits());
}

#[test]
fn a_new_editor_save_during_confirmation_gets_its_own_update_offer() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(0), NativeAlertAnswer::Action(0)],
    );
    let path = open_first_file(&mut workspace, &context);
    let mut now = Instant::now();
    fs::write(&path, b"version first offered").unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    fs::write(&path, b"newer version").unwrap();
    settle(&mut workspace, &context);
    assert!(!workspace.toolbar_state().dirty);
    assert_eq!(asked.lock().unwrap().len(), 1);

    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    settle(&mut workspace, &context);
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[1].actions[0].label, "Update");
    let files = workspace.document.as_ref().unwrap().edits.files();
    assert_eq!(
        fs::read(&files.replaced[&0].source).unwrap(),
        b"newer version"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn the_mac_asks_before_an_external_app_receives_a_decrypted_copy() {
    for answer in [
        NativeAlertAnswer::Cancel,
        NativeAlertAnswer::Unavailable("No window".into()),
        NativeAlertAnswer::Action(0),
    ] {
        let fixture = encrypted_fixture();
        const MARK: &str = "0081;00000000;ArcForge test;";
        assert!(download_mark::set(&fixture.path, MARK));
        let original = fs::read(&fixture.path).unwrap();
        let context = egui::Context::default();
        let mut workspace = workspace_for(&fixture, &context);
        let name = first_name(&workspace);
        let opener = Arc::new(Opener::default());
        workspace.set_applications(opener.clone());
        let approved = matches!(answer, NativeAlertAnswer::Action(0));
        let asked = script_alerts(&mut workspace, &[answer]);
        workspace.open_file_in(0, open_file::OpenTarget::Application(editor()), &context);
        assert!(workspace.native_alert_pending());
        assert!(workspace.current.is_none());
        assert!(workspace.temporary.copies().is_empty());
        assert!(opener.0.lock().unwrap().is_empty());
        settle(&mut workspace, &context);
        let alerts = asked.lock().unwrap();
        assert_eq!(alerts.len(), 1);
        let prompt = &alerts[0];
        assert!(prompt.question.contains("Decrypted Copy") && prompt.question.contains("Zed"));
        assert!(prompt.detail.contains("unencrypted") && prompt.detail.contains("recent"));
        assert!(!prompt.question.contains(&name) && !prompt.detail.contains(&name));
        assert!(prompt.loses_data);
        assert_eq!(action_labels(prompt), ["Open Copy"]);
        assert_eq!(opener.0.lock().unwrap().len(), usize::from(approved));
        assert_eq!(workspace.temporary.copies().len(), usize::from(approved));
        assert!(!workspace.status.contains(&name), "{}", workspace.status);
        if approved {
            let copy = &workspace.temporary.copies()[0];
            assert_eq!(copy.sensitivity(), Sensitivity::Sensitive);
            assert_eq!(download_mark::get(copy.path()).as_deref(), Some(MARK));
            assert_eq!(opener.0.lock().unwrap()[0], copy.path());
            assert!(copy.path().starts_with(fixture.directory.join("sessions")));
        } else {
            assert!(workspace.password_prompt.is_none());
            assert!(!fixture.directory.join("sessions").exists());
        }
        assert_eq!(fs::read(&fixture.path).unwrap(), original);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_mac_editor_error_does_not_disclose_a_protected_copy_path() {
    let fixture = encrypted_fixture();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let name = first_name(&workspace);
    workspace.set_applications(Arc::new(Opener::default()));
    let _asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(0)]);
    let app = Application {
        id: "reject-test-copy".into(),
        ..editor()
    };
    workspace.open_file_in(0, open_file::OpenTarget::Application(app), &context);
    settle(&mut workspace, &context);
    let error = workspace
        .error
        .as_deref()
        .expect("the editor refused the copy");
    assert!(!error.contains(&name) && !error.contains("sessions"));
    assert!(!workspace.status.contains(&name));
    assert!(workspace.temporary.copies().is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn a_mac_copy_confirmation_cannot_follow_the_same_entry_id_into_a_new_generation() {
    let fixture = encrypted_fixture();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let opener = Arc::new(Opener::default());
    workspace.set_applications(opener.clone());
    workspace.set_native_alerts(Box::new(|_, _| {
        let mut shown = false;
        Box::pin(std::future::poll_fn(move |cx| {
            if shown {
                return std::task::Poll::Ready(NativeAlertAnswer::Action(0));
            }
            shown = true;
            cx.waker().wake_by_ref();
            std::task::Poll::Pending
        }))
    }));
    workspace.open_file_in(0, open_file::OpenTarget::Application(editor()), &context);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(workspace.native_alert_pending());
    workspace.generation += 1;
    settle(&mut workspace, &context);
    assert!(!workspace.native_alert_pending());
    assert!(workspace.password_prompt.is_none());
    assert!(workspace.temporary.copies().is_empty());
    assert!(opener.0.lock().unwrap().is_empty());
}

#[test]
fn a_decrypted_copy_is_removed_when_its_archive_closes() {
    let fixture = encrypted_fixture();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[]);
    let path = open_first_file(&mut workspace, &context);
    let [copy] = workspace.temporary.copies() else {
        panic!("the copy is owned");
    };
    assert_eq!(copy.sensitivity(), Sensitivity::Sensitive);
    assert!(path.starts_with(fixture.directory.join("sessions")));

    workspace.close(&context);
    settle(&mut workspace, &context);
    assert!(workspace.temporary.copies().is_empty());
    assert!(!path.exists(), "removed when the archive closed");
    assert!(
        asked.lock().unwrap().is_empty(),
        "an unchanged copy needs no question"
    );
}

/// RAR archives cannot be rewritten, so the question says that and offers
/// Keep… without naming the decrypted file.
#[test]
fn a_decrypted_copy_from_an_archive_that_cannot_be_rewritten_offers_keep() {
    let fixture = encrypted_fixture();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let name = first_name(&workspace);
    let asked = script_alerts(&mut workspace, &[]);
    let path = open_first_file(&mut workspace, &context);
    let mut now = Instant::now();
    fs::write(&path, b"edited in another app").unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);

    let asked = asked.lock().unwrap();
    let [alert] = asked.as_slice() else {
        panic!("one question: {asked:?}");
    };
    assert_eq!(
        alert.question,
        "Do you want to keep the changes to a decrypted file from “files.rar”?"
    );
    assert!(
        alert.detail.starts_with(
            "“files.rar” cannot be updated. ArcForge cannot rewrite archives in this format."
        ),
        "{}",
        alert.detail
    );
    // The alert's text can reach a helper process's command line.
    assert!(!alert.question.contains(&name) && !alert.detail.contains(&name));
    let labels: Vec<_> = alert.actions.iter().map(|action| &action.label).collect();
    assert_eq!(labels, ["Keep…", "Stop Watching", "Not Now"]);
}

#[test]
#[cfg(target_os = "macos")]
fn macos_replacement_keeps_the_open_archives_decrypted_copy_until_success() {
    let fixture = encrypted_fixture();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    script_alerts(&mut workspace, &[]);
    let path = open_first_file(&mut workspace, &context);
    let expected = fs::read(&path).unwrap();
    let locked = super::passwords::rar_copy("rar50/header_encrypted.rar", "locked.rar");
    let asked = super::passwords::prompt_answers(&mut workspace, &[None, Some("password")]);
    workspace.open(locked.path.clone(), &context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert_eq!(fs::read(&path).unwrap(), expected);
    assert_eq!(workspace.temporary.copies().len(), 1);
    workspace.open(locked.path.clone(), &context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 2);
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        locked.path
    );
    assert!(!path.exists());
    assert!(workspace.temporary.copies().is_empty());
}

#[test]
fn opening_another_archive_releases_the_decrypted_copies_of_the_first() {
    let fixture = encrypted_fixture();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    script_alerts(&mut workspace, &[]);
    let path = open_first_file(&mut workspace, &context);
    let other = Fixture::new(b"other.txt");
    workspace.open(other.path.clone(), &context);
    settle(&mut workspace, &context);
    assert!(!path.exists());
    assert!(workspace.temporary.copies().is_empty());
}

#[test]
fn a_changed_decrypted_copy_is_asked_about_and_kept_where_the_user_chooses() {
    let fixture = encrypted_fixture();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let name = first_name(&workspace);
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(0)]);
    let path = open_first_file(&mut workspace, &context);
    fs::write(&path, b"edited in another app").unwrap();
    let kept = fixture.directory.join("kept.txt");
    PANEL_ANSWER.with(|answer| *answer.borrow_mut() = Some(kept.clone()));

    workspace.close(&context);
    settle(&mut workspace, &context);
    {
        let asked = asked.lock().unwrap();
        let [alert] = asked.as_slice() else {
            panic!("one question: {asked:?}");
        };
        assert_eq!(
            alert.question,
            "Do you want to keep the changes made to a decrypted file from “files.rar”?"
        );
        assert!(
            alert.detail.contains("when their archive closes"),
            "{}",
            alert.detail
        );
        // The alert's text can reach a helper process's command line.
        assert!(!alert.question.contains(&name) && !alert.detail.contains(&name));
        assert_eq!(alert.actions[0].label, "Keep…");
        assert_eq!(alert.actions[1].label, "Delete");
        assert_eq!(alert.destructive, Some(1));
        // macOS draws Delete in red too (#503).
        assert_eq!(alert.macos_destructive(), Some(1));
        assert_eq!(alert.dismiss, Dismiss::Cancel);
    }
    let requests = PANEL_REQUESTS.with(|requests| requests.borrow().clone());
    let [request] = requests.as_slice() else {
        panic!("{requests:?}");
    };
    assert!(matches!(&request.mode, FilePickerMode::Save { name: proposed } if *proposed == name));
    assert_eq!(
        request.directory.as_deref(),
        Some(fixture.directory.as_path())
    );
    assert_eq!(fs::read(&kept).unwrap(), b"edited in another app");
    assert!(!path.exists());
    assert_eq!(workspace.status, "Kept “kept.txt”.");
}

#[test]
fn delete_removes_a_changed_copy_and_cancel_keeps_it_until_quitting() {
    let fixture = encrypted_fixture();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Cancel, NativeAlertAnswer::Action(1)],
    );
    let path = open_first_file(&mut workspace, &context);
    fs::write(&path, b"edited").unwrap();

    workspace.close(&context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert!(path.exists(), "Cancel decides later");
    assert_eq!(workspace.temporary.copies().len(), 1);

    // Quitting asks again, for quitting, and Delete removes the copy.
    assert!(workspace.hold_window_close());
    settle(&mut workspace, &context);
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert!(
        asked[1].detail.contains("when it quits"),
        "{}",
        asked[1].detail
    );
    assert!(!path.exists());
    assert!(workspace.temporary.exit_done());
    assert!(!workspace.hold_window_close(), "the window may close now");
}

#[test]
fn a_forgotten_password_releases_the_decrypted_copies_of_its_document() {
    let fixture = encrypted_fixture();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(1)]);
    let path = open_first_file(&mut workspace, &context);
    fs::write(&path, b"edited").unwrap();
    workspace.release_sensitive_copies(workspace.document_token, Why::PasswordForgotten);
    settle(&mut workspace, &context);
    let asked = asked.lock().unwrap();
    assert!(asked[0].detail.contains("forgets the archive's password"));
    assert!(!path.exists());
    assert!(workspace.document.is_some(), "the archive stays open");
}

#[test]
fn an_unchanged_copy_is_removed_when_arcforge_quits() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[]);
    let path = open_first_file(&mut workspace, &context);
    assert_eq!(
        workspace.temporary.copies()[0].sensitivity(),
        Sensitivity::Ordinary
    );
    // An ordinary copy outlives its document, as before.
    workspace.close(&context);
    settle(&mut workspace, &context);
    assert!(path.exists());

    assert!(
        workspace.hold_window_close(),
        "quitting waits for the release"
    );
    settle(&mut workspace, &context);
    assert!(!path.exists());
    assert!(workspace.temporary.exit_done());
    assert!(!workspace.hold_window_close());
    assert!(asked.lock().unwrap().is_empty());
}

/// Quitting ends the session itself once its copies are released, through
/// the same path the CLI uses on Ctrl+C: the session's folder, marker and
/// lock are gone while the window still holds the session, so an app that
/// ends without dropping it leaves nothing behind.
#[test]
fn quitting_removes_the_session_folder_while_the_window_still_holds_it() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[]);
    let path = open_first_file(&mut workspace, &context);
    let sessions = fixture.directory.join("sessions");
    let session_folder = path
        .ancestors()
        .find(|folder| folder.parent() == Some(sessions.as_path()))
        .unwrap()
        .to_path_buf();
    assert!(session_folder.join("session.json").exists());
    assert!(workspace.hold_window_close());
    settle(&mut workspace, &context);
    assert!(workspace.temporary.exit_done());
    assert!(!session_folder.exists(), "the session folder was left");
    assert_eq!(fs::read_dir(&sessions).unwrap().count(), 0);
    assert!(asked.lock().unwrap().is_empty());
}

#[test]
fn without_copies_the_window_closes_at_once() {
    let mut workspace = ArchiveWorkspace::default();
    assert!(!workspace.hold_window_close());
}

#[test]
fn quitting_with_a_changed_copy_asks_and_cancel_keeps_arcforge_open() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Cancel]);
    let path = open_first_file(&mut workspace, &context);
    fs::write(&path, b"changed in another app").unwrap();
    assert!(workspace.hold_window_close());
    settle(&mut workspace, &context);
    {
        let asked = asked.lock().unwrap();
        assert_eq!(
            asked[0].question,
            "Do you want to keep the changes made to “notes.txt”?"
        );
    }
    assert!(!workspace.temporary.exit_done());
    assert_eq!(fs::read(&path).unwrap(), b"changed in another app");
    assert_eq!(workspace.temporary.copies().len(), 1);
    assert_eq!(
        workspace.status,
        "Quitting was canceled. The temporary copies are kept."
    );
}

fn action_labels(alert: &NativeAlert) -> Vec<&str> {
    alert.actions.iter().map(|action| &*action.label).collect()
}

/// Open the first file in an app, save an edit there, and answer the
/// update question with Not Now, so the change stays undecided.
fn undecided_edit(
    workspace: &mut ArchiveWorkspace,
    context: &egui::Context,
    now: &mut Instant,
) -> PathBuf {
    let path = open_first_file(workspace, context);
    fs::write(&path, b"changed in another app").unwrap();
    sample_editor(workspace, now);
    sample_editor(workspace, now);
    show_editor_offer(workspace, context);
    settle(workspace, context);
    path
}

fn staged_bytes(workspace: &ArchiveWorkspace) -> Option<Vec<u8>> {
    let document = workspace.document.as_ref()?;
    let input = document.edits.files().replaced.get(&0)?;
    Some(fs::read(&input.source).unwrap())
}

#[test]
fn quitting_with_an_undecided_edit_offers_to_update_the_archive_instead() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    // Not Now for the editor's question, then Update in Archive.
    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(2), NativeAlertAnswer::Action(2)],
    );
    let original = fs::read(&fixture.path).unwrap();
    let mut now = Instant::now();
    let path = undecided_edit(&mut workspace, &context, &mut now);

    assert!(workspace.hold_window_close());
    settle(&mut workspace, &context);
    {
        let asked = asked.lock().unwrap();
        let [_, quit] = asked.as_slice() else {
            panic!("{asked:?}");
        };
        assert_eq!(
            quit.question,
            "Do you want to keep the changes made to “notes.txt”?"
        );
        assert_eq!(
            action_labels(quit),
            ["Keep…", "Delete", "Update in Archive"]
        );
        assert!(
            quit.detail.ends_with(
                "Update in Archive cancels quitting and stages “notes.txt” in “fixture.zip”. Save the archive to apply it."
            ),
            "{}",
            quit.detail
        );
    }
    // ArcForge stays open with the edit staged; Save writes it.
    assert!(!workspace.temporary.exit_done());
    assert_eq!(
        staged_bytes(&workspace).as_deref(),
        Some(&b"changed in another app"[..])
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert_eq!(fs::read(&path).unwrap(), b"changed in another app");
    assert_eq!(workspace.temporary.copies().len(), 1);
}

#[test]
fn quitting_offers_no_update_for_a_change_the_archive_cannot_take() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(2)]);
    let mut now = Instant::now();
    undecided_edit(&mut workspace, &context, &mut now);
    // The archive changes on disk: the edit cannot be staged any more.
    workspace.source_changed = true;

    assert!(workspace.hold_window_close());
    settle(&mut workspace, &context);
    let asked = asked.lock().unwrap();
    assert_eq!(action_labels(&asked[1]), ["Keep…", "Delete"]);
    assert!(!asked[1].detail.contains("Update in Archive"));
}

#[test]
fn closing_with_an_undecided_edit_asks_first_and_update_keeps_the_archive_open() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(2), NativeAlertAnswer::Action(0)],
    );
    let mut now = Instant::now();
    undecided_edit(&mut workspace, &context, &mut now);

    workspace.request_transition(Transition::CloseArchive, &context);
    settle(&mut workspace, &context);
    {
        let asked = asked.lock().unwrap();
        let [_, close] = asked.as_slice() else {
            panic!("{asked:?}");
        };
        assert_eq!(
            close.question,
            "Do you want to update “notes.txt” in “fixture.zip” before closing it?"
        );
        assert_eq!(action_labels(close), ["Update in Archive", "Don't Update"]);
    }
    assert!(workspace.document.is_some());
    assert_eq!(
        staged_bytes(&workspace).as_deref(),
        Some(&b"changed in another app"[..])
    );
}

#[test]
fn don_t_update_closes_the_archive_and_keeps_the_edited_file() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(2), NativeAlertAnswer::Action(1)],
    );
    let mut now = Instant::now();
    let path = undecided_edit(&mut workspace, &context, &mut now);

    workspace.request_transition(Transition::CloseArchive, &context);
    settle(&mut workspace, &context);
    assert!(workspace.document.is_none());
    assert_eq!(asked.lock().unwrap().len(), 2);
    assert_eq!(fs::read(&path).unwrap(), b"changed in another app");
    assert_eq!(workspace.temporary.copies().len(), 1);
}

#[test]
fn canceling_the_question_before_closing_keeps_the_archive_and_stages_nothing() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(2), NativeAlertAnswer::Cancel],
    );
    let mut now = Instant::now();
    undecided_edit(&mut workspace, &context, &mut now);

    workspace.request_transition(Transition::CloseArchive, &context);
    settle(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap().len(), 2);
    assert!(workspace.document.is_some());
    assert_eq!(staged_bytes(&workspace), None);
    assert_eq!(workspace.status, "ArcForge kept the archive open.");
}

#[test]
fn a_staged_edit_is_not_asked_about_again_before_closing() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    // Update for the editor's question.
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(0)]);
    let path = open_first_file(&mut workspace, &context);
    let mut now = Instant::now();
    fs::write(&path, b"changed in another app").unwrap();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    settle(&mut workspace, &context);
    assert!(staged_bytes(&workspace).is_some());

    workspace.request_transition(Transition::CloseArchive, &context);
    settle(&mut workspace, &context);
    // The staged edit makes Close ask Save or Don't Save, not this question;
    // the script cancels it.
    let questions = asked
        .lock()
        .unwrap()
        .iter()
        .map(|alert| alert.question.clone())
        .collect::<Vec<_>>();
    assert_eq!(questions.len(), 2, "{questions:?}");
    assert!(questions[1].contains("save"), "{questions:?}");
    assert!(workspace.document.is_some());
}

/// Leave what a crashed session would have left in `root`: a changed copy
/// of an encrypted entry and one of an ordinary entry, or only a private
/// folder of another component.
fn crashed_session(root: &Path, encrypted: &Fixture, ordinary: &Fixture, folder_only: bool) {
    let session = Session::start(root).unwrap();
    let cancel = CancellationToken::new();
    if folder_only {
        let folder = session.path().join("work-9");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("inner.zip"), b"spool").unwrap();
    } else {
        let snapshot = open_archive_with_password(
            &encrypted.path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &cancel,
            Some(&ArchivePassword::new("password".into()).unwrap()),
        )
        .unwrap();
        let (copy, _) = session
            .copy_entry(&snapshot, 0, CopyOrigin::default(), &cancel, |_| Ok(()))
            .unwrap();
        fs::write(copy.path(), b"decrypted and edited").unwrap();
        copy.retain().unwrap();
        let (copy, _) = session
            .copy_entry(
                &ordinary.document().snapshot,
                0,
                CopyOrigin::default(),
                &cancel,
                |_| Ok(()),
            )
            .unwrap();
        fs::write(copy.path(), b"edited").unwrap();
        copy.retain().unwrap();
    }
    // The process ends: its lock goes, its marker and work stay.
    drop(session);
}

fn left_dragged_edit(fixture: &Fixture, root: &Path) -> PathBuf {
    let document = fixture.document();
    let session = Session::start(root).unwrap();
    let (mut copy, _) = session
        .copy_entry(
            &document.snapshot,
            0,
            CopyOrigin::default(),
            &CancellationToken::new(),
            |_| Ok(()),
        )
        .unwrap();
    let path = copy.path().to_owned();
    copy.mark_dragged_out(&document.snapshot).unwrap();
    assert!(matches!(
        copy.release(Instant::now()),
        arcforge_core::archive::temporary::Released::Retained
    ));
    drop(session);
    fs::write(&path, b"editor saved after quit").unwrap();
    path
}

fn hand_off_dragged_file(workspace: &mut ArchiveWorkspace, entry: EntryId) -> PathBuf {
    let document = workspace.document.as_ref().unwrap().clone();
    let session = workspace.temporary.session().unwrap();
    let (mut copy, _) = session
        .copy_entry(
            &document.snapshot,
            entry,
            CopyOrigin {
                document: workspace.document_token,
                generation: workspace.generation,
            },
            &CancellationToken::new(),
            |_| Ok(()),
        )
        .unwrap();
    let path = copy.path().to_owned();
    copy.mark_dragged_out(&document.snapshot).unwrap();
    workspace.temporary.adopt(copy, true);
    path
}

#[cfg(target_os = "macos")]
#[test]
fn canceling_keep_for_a_decrypted_copy_returns_to_the_private_quit_question() {
    let fixture = encrypted_fixture();
    let original = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let name = first_name(&workspace);
    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(0), NativeAlertAnswer::Cancel],
    );
    let path = open_first_file(&mut workspace, &context);
    fs::write(&path, b"private changes").unwrap();
    PANEL_ANSWER.with(|answer| *answer.borrow_mut() = None);
    PANEL_REQUESTS.with(|requests| requests.borrow_mut().clear());
    assert!(workspace.hold_window_close());
    settle(&mut workspace, &context);
    let alerts = asked.lock().unwrap();
    assert_eq!(alerts.len(), 2);
    for alert in alerts.iter() {
        assert!(alert.question.contains("a decrypted file from “files.rar”"));
        assert!(!alert.question.contains(&name) && !alert.detail.contains(&name));
        assert_eq!(action_labels(alert), ["Keep…", "Delete"]);
        assert_eq!(alert.destructive, Some(1));
        assert_eq!(alert.dismiss, Dismiss::Cancel);
    }
    PANEL_REQUESTS.with(|requests| {
        let requests = requests.borrow();
        assert_eq!(requests.len(), 1);
        assert!(matches!(requests[0].mode, FilePickerMode::Save { .. }));
    });
    assert!(workspace.window_close_canceled);
    assert_eq!(workspace.temporary.copies().len(), 1);
    assert_eq!(fs::read(path).unwrap(), b"private changes");
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[cfg(target_os = "macos")]
#[test]
fn canceling_an_earlier_quit_question_also_resumes_the_busy_drag_edit() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Cancel]);
    let ordinary = open_first_file(&mut workspace, &context);
    let busy = hand_off_dragged_file(&mut workspace, 0);
    fs::write(&ordinary, b"first").unwrap();
    fs::write(&busy, b"second").unwrap();
    let editor = fs::File::open(&busy).unwrap();
    editor.try_lock().unwrap();
    assert!(workspace.hold_window_close());
    settle(&mut workspace, &context);
    let alerts = asked.lock().unwrap();
    assert_eq!(alerts.len(), 1);
    assert_eq!(
        alerts[0].question,
        "Do you want to keep the changes made to “notes.txt”?"
    );
    assert!(workspace.window_close_canceled);
    assert!(!workspace.temporary.asks());
    assert_eq!(workspace.temporary.copies().len(), 2);
    assert_eq!(fs::read(ordinary).unwrap(), b"first");
    assert_eq!(fs::read(busy).unwrap(), b"second");
}

#[cfg(target_os = "macos")]
#[test]
fn quitting_rechecks_a_busy_drag_edit_and_cancel_resumes_tracking_it() {
    let fixture = Fixture::new(b"notes.txt");
    let original = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(0), NativeAlertAnswer::Cancel],
    );
    let path = hand_off_dragged_file(&mut workspace, 0);
    fs::write(&path, b"being edited").unwrap();
    let editor = fs::File::open(&path).unwrap();
    editor.try_lock().unwrap();
    assert!(workspace.hold_window_close());
    settle(&mut workspace, &context);
    {
        let alerts = asked.lock().unwrap();
        assert_eq!(alerts.len(), 2);
        for alert in alerts.iter() {
            assert_eq!(alert.question, "“notes.txt” is still open in another app.");
            assert_eq!(action_labels(alert), ["Try Again", "Quit Anyway"]);
            assert!(alert.detail.contains("restart"));
        }
    }
    assert!(workspace.window_close_canceled);
    assert!(!workspace.temporary.exit_done());
    assert!(!workspace.temporary.asks());
    assert_eq!(workspace.temporary.copies().len(), 1);
    assert_eq!(workspace.temporary.copies()[0].path(), path);
    drop(editor);
    fs::write(&path, b"final edit").unwrap();
    assert!(workspace.hold_window_close());
    settle(&mut workspace, &context);
    let alerts = asked.lock().unwrap();
    assert_eq!(alerts.len(), 3);
    assert!(alerts[2].question.contains("keep the changes"));
    assert!(!workspace.temporary.exit_done());
    assert_eq!(fs::read(path).unwrap(), b"final edit");
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

// A transiently busy file can produce Try Again before the delete
// question. Action 1 on that alert would mean Quit Anyway, not Delete.
#[cfg(target_os = "macos")]
fn change_during_delete_question(
    workspace: &mut ArchiveWorkspace,
    context: &egui::Context,
    mut initial_editor: Option<fs::File>,
    change: impl Fn() + 'static,
) -> NativeAlert {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let recorded = asked.clone();
    let mut retries = 0;
    workspace.set_native_alerts(Box::new(move |alert, _| {
        let mut questions = recorded.lock().unwrap();
        let labels = action_labels(&alert);
        if questions.is_empty() && labels == ["Try Again", "Quit Anyway"] {
            assert!(retries < 3, "Still blocked before Delete: {}", alert.detail);
            retries += 1;
            drop(initial_editor.take());
            return Box::pin(std::future::ready(NativeAlertAnswer::Action(0)));
        }
        let answer = if questions.is_empty() {
            assert!(initial_editor.is_none(), "Delete offered while locked");
            assert!(labels.starts_with(&["Keep…", "Delete"]), "{labels:?}");
            assert_eq!(alert.destructive, Some(1));
            change();
            NativeAlertAnswer::Action(1)
        } else {
            assert_eq!(labels, ["Try Again", "Quit Anyway"]);
            NativeAlertAnswer::Cancel
        };
        questions.push(alert);
        Box::pin(std::future::ready(answer))
    }));
    assert!(workspace.hold_window_close());
    settle(workspace, context);
    let mut alerts = asked.lock().unwrap();
    assert_eq!(alerts.len(), 2, "{alerts:?}");
    assert!(workspace.window_close_canceled);
    assert!(!workspace.temporary.exit_done());
    alerts.pop().unwrap()
}

#[cfg(target_os = "macos")]
#[test]
fn an_editor_can_reopen_a_busy_drag_edit_while_the_delete_question_is_visible() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let path = hand_off_dragged_file(&mut workspace, 0);
    fs::write(&path, b"still being edited").unwrap();
    let editor = fs::File::open(&path).unwrap();
    change_during_delete_question(&mut workspace, &context, None, move || {
        editor.try_lock().unwrap();
    });
    assert_eq!(fs::read(path).unwrap(), b"still being edited");
}

#[cfg(target_os = "macos")]
#[test]
fn a_replacement_during_the_quit_question_needs_a_new_decision() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let path = hand_off_dragged_file(&mut workspace, 0);
    fs::write(&path, b"first").unwrap();
    let edit = path.clone();
    // Require a real Try Again before racing the later Delete.
    let initial_editor = fs::File::open(&path).unwrap();
    initial_editor.try_lock().unwrap();
    let blocked =
        change_during_delete_question(&mut workspace, &context, Some(initial_editor), move || {
            let temp = edit.with_extension("tmp");
            fs::write(&temp, b"newer").unwrap();
            fs::rename(&temp, &edit).unwrap();
        });
    assert!(blocked.detail.contains("file changed"));
    assert_eq!(fs::read(path).unwrap(), b"newer");
}

#[cfg(target_os = "macos")]
#[test]
fn quitting_anyway_leaves_the_busy_drag_edit_for_recovery() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(1)]);
    let path = hand_off_dragged_file(&mut workspace, 0);
    fs::write(&path, b"unsaved").unwrap();
    let editor = fs::File::open(&path).unwrap();
    editor.try_lock().unwrap();
    assert!(workspace.hold_window_close());
    settle(&mut workspace, &context);
    let alerts = asked.lock().unwrap();
    assert_eq!(alerts.len(), 1);
    assert_eq!(action_labels(&alerts[0]), ["Try Again", "Quit Anyway"]);
    assert!(workspace.temporary.exit_done());
    assert!(!workspace.temporary.asks());
    drop(editor);
    assert_eq!(fs::read(path).unwrap(), b"unsaved");
}

#[test]
fn updating_a_dragged_file_reopens_the_closed_archive_without_saving_it() {
    let fixture = Fixture::new(b"notes.txt");
    let original = stored_zip_entries(&[(b"notes.txt", b"old"), (b"keep.txt", b"untouched")]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    workspace.set_managed_windows();
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(0)]);
    let path = hand_off_dragged_file(&mut workspace, 0);
    workspace.close(&context);
    assert!(workspace.document.is_none());
    assert!(path.exists());

    fs::write(&path, b"editor saved after closing the archive").unwrap();
    let mut now = Instant::now();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    assert_eq!(asked.lock().unwrap()[0].actions[0].label, "Update");
    route_recovery_open(&mut workspace, &context, &fixture.path);

    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.source.path(), fixture.path);
    let files = document.edits.files();
    assert_eq!(files.replaced.len(), 1);
    assert_eq!(
        fs::read(&files.replaced[&0].source).unwrap(),
        fs::read(&path).unwrap()
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);

    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    settle(&mut workspace, &context);
    let archive = fixture.document();
    for (entry, expected) in [
        (0, &b"editor saved after closing the archive"[..]),
        (1, &b"untouched"[..]),
    ] {
        let payload = arcforge_core::archive::preview_entry_payload(
            &archive.snapshot,
            entry,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(payload.bytes.as_slice(), expected);
    }
    assert!(path.exists());
}

fn saved_entry(fixture: &Fixture, entry: EntryId) -> Vec<u8> {
    arcforge_core::archive::preview_entry_payload(
        &fixture.document().snapshot,
        entry,
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
    .bytes
    .to_vec()
}

/// Save `bytes` in the "editor", `minutes` after a fixed time, so that each
/// save has a modification time of its own, as it has outside a test.
fn save_edit(
    workspace: &mut ArchiveWorkspace,
    context: &egui::Context,
    now: &mut Instant,
    path: &Path,
    (bytes, minutes): (&[u8], u64),
) {
    fs::write(path, bytes).unwrap();
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + minutes * 60))
        .unwrap();
    sample_editor(workspace, now);
    sample_editor(workspace, now);
    show_editor_offer(workspace, context);
    settle(workspace, context);
}

/// The Save that writes an update also renames the entry and deletes the
/// one before it, so the entry has a new name and ID in the saved archive;
/// the next change updates it there.
#[test]
fn a_change_after_save_follows_the_entry_to_its_new_name_and_id() {
    let fixture = Fixture::new(b"notes.txt");
    let original = stored_zip_entries(&[
        (b"gone.txt", b"deleted"),
        (b"notes.txt", b"old"),
        (b"keep.txt", b"untouched"),
    ]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[const { NativeAlertAnswer::Action(0) }; 2]);
    let document = workspace.document.clone().unwrap();
    let opener = Arc::new(Opener::default());
    workspace.submit_open_file(
        document,
        1,
        Arc::new(open_file::Handoff::Application(opener.clone(), editor())),
        "Opening…",
        &context,
    );
    settle(&mut workspace, &context);
    let [path] = opener.0.lock().unwrap().clone().try_into().unwrap();
    let mut now = Instant::now();

    save_edit(
        &mut workspace,
        &context,
        &mut now,
        &path,
        (b"first edit", 1),
    );
    workspace.edit(
        EditAction::Rename {
            key: RowKey::Entry(1),
            name: "renamed.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    workspace.edit(
        EditAction::Delete {
            ids: BTreeSet::from([0]),
            folders: BTreeSet::new(),
            staged: BTreeSet::new(),
        },
        &context,
    );
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    settle(&mut workspace, &context);
    let names = |fixture: &Fixture| {
        fixture
            .document()
            .snapshot
            .entries
            .iter()
            .map(|entry| entry.name.display.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&fixture), ["renamed.txt", "keep.txt"]);
    assert_eq!(saved_entry(&fixture, 0), b"first edit");

    save_edit(
        &mut workspace,
        &context,
        &mut now,
        &path,
        (b"second edit", 2),
    );
    let questions: Vec<_> = asked
        .lock()
        .unwrap()
        .iter()
        .map(|alert| alert.question.clone())
        .collect();
    assert_eq!(questions.len(), 2, "{questions:?}");
    // The question names the file being edited, which keeps its name.
    assert_eq!(
        questions[1],
        "Do you want to update “notes.txt” in “fixture.zip”?"
    );
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    settle(&mut workspace, &context);
    assert_eq!(names(&fixture), ["renamed.txt", "keep.txt"]);
    assert_eq!(saved_entry(&fixture, 0), b"second edit");
    assert_eq!(saved_entry(&fixture, 1), b"untouched");
}

#[test]
fn a_change_after_save_updates_the_saved_archive_again() {
    let fixture = Fixture::new(b"notes.txt");
    let original = stored_zip_entries(&[(b"notes.txt", b"old"), (b"keep.txt", b"untouched")]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[const { NativeAlertAnswer::Action(0) }; 3]);
    let path = open_first_file(&mut workspace, &context);
    let mut now = Instant::now();

    save_edit(
        &mut workspace,
        &context,
        &mut now,
        &path,
        (b"first edit", 1),
    );
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    settle(&mut workspace, &context);
    assert_eq!(saved_entry(&fixture, 0), b"first edit");

    // Save rewrote the archive, and the copy follows its entry there.
    save_edit(
        &mut workspace,
        &context,
        &mut now,
        &path,
        (b"second edit", 2),
    );
    let questions: Vec<_> = asked
        .lock()
        .unwrap()
        .iter()
        .map(|alert| alert.question.clone())
        .collect();
    assert_eq!(questions.len(), 2, "{questions:?}");
    assert_eq!(
        questions[1],
        "Do you want to update “notes.txt” in “fixture.zip”?"
    );
    assert!(workspace.toolbar_state().dirty, "{:?}", workspace.error);
    // The first Save gave the entry a modification time of its own, which
    // the second one replaces: nothing is lost, so nothing is reviewed.
    workspace.set_native_input_review(Box::new(|alert, _| {
        panic!("unexpected review: {} {:?}", alert.question, alert.details)
    }));
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    settle(&mut workspace, &context);
    assert_eq!(saved_entry(&fixture, 0), b"second edit");

    // Back to the bytes the copy started with is a change to the saved entry.
    save_edit(&mut workspace, &context, &mut now, &path, (b"old", 3));
    assert_eq!(asked.lock().unwrap().len(), 3);
    assert!(workspace.toolbar_state().dirty, "{:?}", workspace.error);
    assert_eq!(saved_entry(&fixture, 1), b"untouched");
}

#[test]
fn a_dragged_file_saved_into_its_archive_updates_it_after_closing() {
    let fixture = Fixture::new(b"notes.txt");
    let original = stored_zip_entries(&[(b"notes.txt", b"old"), (b"keep.txt", b"untouched")]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[const { NativeAlertAnswer::Action(0) }; 2]);
    let path = hand_off_dragged_file(&mut workspace, 0);
    let mut now = Instant::now();

    save_edit(
        &mut workspace,
        &context,
        &mut now,
        &path,
        (b"first edit", 1),
    );
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    settle(&mut workspace, &context);
    assert_eq!(saved_entry(&fixture, 0), b"first edit");
    workspace.close(&context);
    assert!(workspace.document.is_none());

    save_edit(
        &mut workspace,
        &context,
        &mut now,
        &path,
        (b"second edit", 2),
    );
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert_eq!(asked[1].actions[0].label, "Update", "{}", asked[1].detail);
    let document = workspace
        .document
        .as_ref()
        .expect("Update reopened the saved archive");
    assert_eq!(document.source.path(), fixture.path);
    assert_eq!(document.edits.files().replaced.len(), 1);
    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    settle(&mut workspace, &context);
    assert_eq!(saved_entry(&fixture, 0), b"second edit");
    assert_eq!(saved_entry(&fixture, 1), b"untouched");
}

#[test]
fn replacing_the_closed_archive_with_identical_bytes_offers_to_keep_the_edit() {
    let fixture = Fixture::new(b"notes.txt");
    let original = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(0)]);
    let path = hand_off_dragged_file(&mut workspace, 0);
    workspace.close(&context);

    let peer = fixture.directory.join("replacement.zip");
    fs::write(&peer, &original).unwrap();
    fs::rename(peer, &fixture.path).unwrap();
    fs::write(&path, b"keep these editor changes").unwrap();
    let destination = fixture.directory.join("kept.txt");
    PANEL_ANSWER.with(|answer| *answer.borrow_mut() = Some(destination.clone()));
    let mut now = Instant::now();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    {
        let alert = &asked.lock().unwrap()[0];
        assert_eq!(alert.actions[0].label, "Keep…");
        assert!(alert.detail.contains("The original archive has changed."));
    }
    settle(&mut workspace, &context);
    assert!(workspace.document.is_none());
    assert_eq!(fs::read(destination).unwrap(), b"keep these editor changes");
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn a_second_settled_drag_copy_waits_until_the_first_reopen_is_staged() {
    let fixture = Fixture::new(b"notes.txt");
    let original = stored_zip_entries(&[(b"notes.txt", b"old"), (b"more.txt", b"previous")]);
    fs::write(&fixture.path, &original).unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(0), NativeAlertAnswer::Action(0)],
    );
    let notes = hand_off_dragged_file(&mut workspace, 0);
    let more = hand_off_dragged_file(&mut workspace, 1);
    workspace.close(&context);

    fs::write(&notes, b"new notes").unwrap();
    fs::write(&more, b"another edit").unwrap();
    let mut now = Instant::now();
    for _ in 0..4 {
        sample_editor(&mut workspace, &mut now);
    }
    show_editor_offer(&mut workspace, &context);
    settle(&mut workspace, &context);

    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2);
    assert!(asked.iter().all(|alert| alert.actions[0].label == "Update"));
    let document = workspace.document.as_ref().unwrap();
    let files = document.edits.files();
    assert_eq!(files.replaced.len(), 2);
    assert_eq!(fs::read(&files.replaced[&0].source).unwrap(), b"new notes");
    assert_eq!(
        fs::read(&files.replaced[&1].source).unwrap(),
        b"another edit"
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn reopening_for_an_edit_asks_again_before_leaving_a_different_dirty_archive() {
    let fixture = Fixture::new(b"notes.txt");
    let other = Fixture::new(b"other.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let path = hand_off_dragged_file(&mut workspace, 0);
    workspace.open(other.path.clone(), &context);
    finish_job(&mut workspace);
    workspace.edit(
        EditAction::Rename {
            key: RowKey::Entry(0),
            name: "renamed.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    assert!(workspace.has_unsaved_changes());

    workspace.close(&context);
    workspace.answer_transition(crate::lifecycle::Decision::Unavailable, &context);
    assert_eq!(workspace.alert_unavailable, Some(workspace.generation));

    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(0), NativeAlertAnswer::Cancel],
    );
    fs::write(&path, b"editor version with another archive open").unwrap();
    let mut now = Instant::now();
    sample_editor(&mut workspace, &mut now);
    sample_editor(&mut workspace, &mut now);
    show_editor_offer(&mut workspace, &context);
    settle(&mut workspace, &context);

    let asked = asked.lock().unwrap();
    assert_eq!(asked[0].actions[0].label, "Update");
    assert!(asked[1].actions.iter().any(|action| action.label == "Save"));
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.source.path(), other.path);
    assert!(workspace.has_unsaved_changes());
    assert_eq!(
        fs::read(&path).unwrap(),
        b"editor version with another archive open"
    );
}

#[test]
fn a_startup_recovery_update_opens_the_zip_and_stages_only_the_edit() {
    let fixture = Fixture::new(b"notes.txt");
    let original = stored_zip_entries(&[(b"notes.txt", b"old"), (b"keep.txt", b"untouched")]);
    fs::write(&fixture.path, &original).unwrap();
    let root = fixture.directory.join("sessions");
    let path = left_dragged_edit(&fixture, &root);
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_managed_windows();
    workspace.temporary.set_root(root.clone());
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(2)]);
    workspace.begin_temporary_session(&context);
    route_recovery_open(&mut workspace, &context, &fixture.path);

    {
        let asked = asked.lock().unwrap();
        let [alert] = asked.as_slice() else {
            panic!("{asked:?}")
        };
        assert_eq!(
            alert.question,
            "Do you want to recover 1 file from a previous session?"
        );
        assert_eq!(alert.actions[2].label, "Update in Archive");
        assert!(alert.detail.contains("stages “notes.txt” in “fixture.zip”"));
    }
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.source.path(), fixture.path);
    assert_eq!(document.edits.files().replaced.len(), 1);
    assert!(document.edits.files().replaced.contains_key(&0));
    assert_eq!(
        workspace.status,
        "Staged the edited file. Save to update the archive."
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert_eq!(fs::read(&path).unwrap(), b"editor saved after quit");

    workspace.dispatch_command(WorkspaceCommand::Save, &context);
    settle(&mut workspace, &context);
    assert!(
        !workspace.has_unsaved_changes(),
        "{} {:?}",
        workspace.status,
        workspace.error
    );
    let reopened = fixture.document();
    let snapshot = &reopened.snapshot;
    assert_eq!(snapshot.entries.len(), 2);
    let read = |name| {
        let entry = snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == name)
            .unwrap();
        arcforge_core::archive::preview_entry_payload(
            snapshot,
            entry.id,
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap()
        .bytes
    };
    assert_eq!(read("notes.txt").as_slice(), b"editor saved after quit");
    assert_eq!(read("keep.txt").as_slice(), b"untouched");
    assert_eq!(fs::read(&path).unwrap(), b"editor saved after quit");
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    drop(workspace);

    let next = Session::start(&root).unwrap();
    let cancel = CancellationToken::new();
    let limits = arcforge_core::archive::temporary::ScanLimits::default();
    assert!(next.scan(&limits, &cancel).sessions.is_empty());
    assert!(path.is_file());
    fs::write(&path, b"a newer edit after the recovered save").unwrap();
    let scan = next.scan(&limits, &cancel);
    let [session] = scan.sessions.as_slice() else {
        panic!("{scan:?}")
    };
    assert_eq!(session.copies.len(), 1);
    assert_eq!(
        session.copies[0].state,
        arcforge_core::archive::temporary::FoundState::Changed
    );
    assert_eq!(
        fs::read(path).unwrap(),
        b"a newer edit after the recovered save"
    );
}

#[test]
fn recovery_of_a_replaced_archive_keeps_the_file_and_refuses_the_update() {
    let fixture = Fixture::new(b"notes.txt");
    let root = fixture.directory.join("sessions");
    let path = left_dragged_edit(&fixture, &root);
    let replacement = stored_zip_entries(&[(b"notes.txt", b"different archive")]);
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.temporary.set_root(root);
    let shown = Arc::new(Mutex::new(Vec::new()));
    let seen = shown.clone();
    let replaced = fixture.path.clone();
    let new_contents = replacement.clone();
    workspace.set_native_alerts(Box::new(move |alert, _| {
        seen.lock().unwrap().push(alert.clone());
        let answer = if alert
            .actions
            .iter()
            .any(|action| action.label == "Update in Archive")
        {
            fs::write(&replaced, &new_contents).unwrap();
            NativeAlertAnswer::Action(2)
        } else {
            NativeAlertAnswer::Cancel
        };
        Box::pin(std::future::ready(answer))
    }));
    workspace.begin_temporary_session(&context);
    settle(&mut workspace, &context);
    let shown = shown.lock().unwrap();
    assert_eq!(shown.len(), 2);
    assert_eq!(shown[0].actions[2].label, "Update in Archive");
    assert_eq!(shown[1].actions.len(), 2);
    assert_eq!(shown[1].actions[0].label, "Recover…");
    assert!(!workspace.has_unsaved_changes());
    assert_eq!(fs::read(&path).unwrap(), b"editor saved after quit");
    assert_eq!(fs::read(&fixture.path).unwrap(), replacement);
}

#[test]
fn recovery_offers_a_crashed_sessions_changed_copies_without_naming_decrypted_files() {
    let encrypted = encrypted_fixture();
    let ordinary = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let root = encrypted.directory.join("sessions");
    crashed_session(&root, &encrypted, &ordinary, false);
    let secret = {
        let document = workspace_for(&encrypted, &context);
        first_name(&document)
    };

    let mut workspace = ArchiveWorkspace::default();
    workspace.temporary.set_root(root.clone());
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(0)]);
    let recovered = encrypted.directory.join("recovered");
    fs::create_dir(&recovered).unwrap();
    PANEL_ANSWER.with(|answer| *answer.borrow_mut() = Some(recovered.clone()));
    workspace.begin_temporary_session(&context);
    settle(&mut workspace, &context);
    {
        let asked = asked.lock().unwrap();
        let [alert] = asked.as_slice() else {
            panic!("{asked:?}");
        };
        assert_eq!(
            alert.question,
            "Do you want to recover 2 files from a session that ended unexpectedly?"
        );
        assert!(
            alert.detail.contains("1 decrypted file from “files.rar”"),
            "{}",
            alert.detail
        );
        assert!(
            alert.detail.contains("“notes.txt” from “fixture.zip”"),
            "{}",
            alert.detail
        );
        assert!(!alert.detail.contains(&secret) && !alert.question.contains(&secret));
        assert_eq!(alert.actions[0].label, "Recover…");
        // Discard deletes the copies, and macOS draws it in red (#503).
        assert_eq!(alert.macos_destructive(), Some(1));
        assert_eq!(alert.actions[1].label, "Discard");
    }
    assert_eq!(workspace.status, "Recovered 2 files to “recovered”.");
    let mut names: Vec<_> = fs::read_dir(&recovered)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names.len(), 2);
    assert!(names.contains(&"notes.txt".to_owned()));
    // Only this window's own session is left in the root.
    let sessions: Vec<_> = fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(sessions.len(), 1, "{sessions:?}");
}

#[test]
fn a_crashed_session_s_private_folders_are_only_offered_for_deletion() {
    let encrypted = encrypted_fixture();
    let ordinary = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let root = encrypted.directory.join("sessions");
    crashed_session(&root, &encrypted, &ordinary, true);
    let mut workspace = ArchiveWorkspace::default();
    workspace.temporary.set_root(root.clone());
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(0)]);
    workspace.begin_temporary_session(&context);
    settle(&mut workspace, &context);
    let asked = asked.lock().unwrap();
    let [alert] = asked.as_slice() else {
        panic!("{asked:?}");
    };
    assert_eq!(
        alert.question,
        "Do you want to delete 1 temporary folder that ArcForge left when it ended unexpectedly?"
    );
    assert_eq!(alert.actions.len(), 1);
    assert_eq!(alert.actions[0].label, "Delete");
    assert_eq!(
        workspace.status,
        "Deleted the files ArcForge left when it ended unexpectedly."
    );
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
}

#[test]
fn canceling_recovery_keeps_the_work_for_the_next_start() {
    let encrypted = encrypted_fixture();
    let ordinary = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let root = encrypted.directory.join("sessions");
    crashed_session(&root, &encrypted, &ordinary, false);
    for _ in 0..2 {
        let mut workspace = ArchiveWorkspace::default();
        workspace.temporary.set_root(root.clone());
        let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Cancel]);
        workspace.begin_temporary_session(&context);
        settle(&mut workspace, &context);
        assert_eq!(
            asked.lock().unwrap().len(),
            1,
            "offered again at each start"
        );
    }
}

/// Leave in a session under `root` a save of `fixture` whose new archive
/// could not be put in place: its stage beside the archive holds a copy
/// with `bytes`, and its record stays when the session ends. Returns the
/// stage.
fn unfinished_save(root: &Path, fixture: &Fixture, bytes: &[u8]) -> PathBuf {
    let session = Session::start(root).unwrap();
    let name = format!(".arcforge-save-{}", "5a".repeat(16));
    let stage = fixture.directory.join(&name);
    fs::create_dir(&stage).unwrap();
    fs::write(stage.join("archive.zip"), bytes).unwrap();
    let mut journal = session.journal_save(&fixture.path, &name).unwrap();
    journal
        .verified(&[(
            Path::new("archive.zip"),
            Path::new(fixture.path.file_name().unwrap()),
        )])
        .unwrap();
    journal.retain().unwrap();
    drop(journal);
    drop(session);
    stage
}

#[cfg(target_os = "macos")]
#[test]
fn an_unfinished_save_offer_never_discards_a_replacement_or_an_extra_file() {
    for replace in [true, false] {
        let fixture = Fixture::new(b"notes.txt");
        let root = fixture.directory.join("sessions");
        let stage = unfinished_save(&root, &fixture, b"checked new archive");
        let next = Session::start(&root).unwrap();
        let mut scan = next.scan(&Default::default(), &CancellationToken::new());
        let offer = scan.sessions.pop().unwrap();
        let checked = stage.join("archive.zip");
        let extra = if replace {
            fs::rename(&checked, fixture.directory.join("checked.zip")).unwrap();
            checked.clone()
        } else {
            stage.join("new.txt")
        };
        fs::write(&extra, b"unrelated").unwrap();
        assert!(offer.discard().is_err());
        assert_eq!(fs::read(extra).unwrap(), b"unrelated");
        if !replace {
            assert_eq!(fs::read(checked).unwrap(), b"checked new archive");
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn an_unfinished_save_offer_rejects_an_in_place_edit_even_with_the_same_length_and_date() {
    for recover in [true, false] {
        let fixture = Fixture::new(b"notes.txt");
        let original = fs::read(&fixture.path).unwrap();
        let root = fixture.directory.join("sessions");
        let stage = unfinished_save(&root, &fixture, b"first");
        let next = Session::start(&root).unwrap();
        let mut scan = next.scan(&Default::default(), &CancellationToken::new());
        let offer = scan.sessions.pop().unwrap();
        let file = stage.join("archive.zip");
        let modified = fs::metadata(&file).unwrap().modified().unwrap();
        fs::write(&file, b"other").unwrap();
        fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        if recover {
            let result = offer.recover_into(&fixture.directory);
            assert!(result.moved.is_empty());
            assert_eq!(result.failed.len(), 1);
            assert!(!fixture.directory.join("fixture (recovered).zip").exists());
        } else {
            assert!(offer.discard().is_err());
        }
        assert_eq!(fs::read(&fixture.path).unwrap(), original);
        assert_eq!(fs::read(&file).unwrap(), b"other");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn startup_recovery_cannot_take_the_blank_window_from_a_finder_open() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let root = fixture.directory.join("sessions");
    let stage = unfinished_save(&root, &fixture, b"verified");
    let mut workspace = ArchiveWorkspace::default();
    workspace.temporary.set_root(root);
    workspace.set_managed_windows();
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Cancel]);
    workspace.begin_independent_temporary_session(&context, true);
    // Let the scan beat the desktop's background file identity lookup.
    workspace.set_open_routing_pending(true);
    workspace.finish_temporary_work();
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(
        workspace.toolbar_state().can_open,
        "Finder would open a second window over the recovery sheet"
    );
    assert!(asked.lock().unwrap().is_empty());

    workspace.open_files_from_system(vec![fixture.path.clone()], 0, &context);
    workspace.set_open_routing_pending(false);
    workspace.service_native_picker(&NoNativeParent, &context);
    assert!(
        asked.lock().unwrap().is_empty(),
        "Still reading the document"
    );
    settle(&mut workspace, &context);
    assert_eq!(
        workspace.document.as_ref().unwrap().source.path(),
        fixture.path
    );
    let shown = asked.lock().unwrap();
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].actions[0].label, "Recover…");
    assert_eq!(fs::read(stage.join("archive.zip")).unwrap(), b"verified");
}

#[test]
fn a_save_that_did_not_finish_is_offered_and_recovered_beside_the_original() {
    let fixture = Fixture::new(b"notes.txt");
    let original = fs::read(&fixture.path).unwrap();
    let saved = stored_zip_entries(&[(b"notes.txt", b"edited and saved")]);
    let context = egui::Context::default();
    let root = fixture.directory.join("sessions");
    let stage = unfinished_save(&root, &fixture, &saved);

    let mut workspace = ArchiveWorkspace::default();
    workspace.temporary.set_root(root.clone());
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Action(0)]);
    let recovered = fixture.directory.join("recovered");
    fs::create_dir(&recovered).unwrap();
    PANEL_ANSWER.with(|answer| *answer.borrow_mut() = Some(recovered.clone()));
    PANEL_REQUESTS.with(|requests| requests.borrow_mut().clear());
    workspace.begin_temporary_session(&context);
    settle(&mut workspace, &context);
    {
        let asked = asked.lock().unwrap();
        let [alert] = asked.as_slice() else {
            panic!("{asked:?}");
        };
        assert_eq!(
            alert.question,
            "Do you want to recover an archive that ArcForge did not finish saving?"
        );
        let folder = archive_label(&fixture.directory);
        #[cfg(target_os = "macos")]
        assert_eq!(
            alert.detail,
            format!(
                "ArcForge did not finish saving this archive:\n\n“fixture.zip” in “{folder}”. The existing file stays in place.\n\nRecover saves the archive under a free name in a folder you choose. Discard deletes only the offered copy. Cancel asks again the next time ArcForge starts."
            )
        );
        #[cfg(not(target_os = "macos"))]
        assert_eq!(
            alert.detail,
            format!(
                "ArcForge did not finish saving this archive:\n\n“fixture.zip” in “{folder}”, which is unchanged on disk\n\nRecover moves it to a folder you choose. Discard deletes it."
            )
        );
        assert_eq!(alert.actions[0].label, "Recover…");
        assert_eq!(alert.actions[1].label, "Discard");
        assert_eq!(alert.destructive, Some(1));
    }
    // The folder panel starts where the archive is.
    let requests = PANEL_REQUESTS.with(|requests| requests.borrow().clone());
    let [request] = requests.as_slice() else {
        panic!("{requests:?}");
    };
    assert_eq!(
        request.directory.as_deref(),
        Some(fixture.directory.as_path())
    );
    assert_eq!(workspace.status, "Recovered 1 file to “recovered”.");
    assert_eq!(fs::read(recovered.join("fixture.zip")).unwrap(), saved);
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert!(!stage.exists());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
}

#[test]
fn discarding_a_save_that_did_not_finish_deletes_only_its_stage() {
    let fixture = Fixture::new(b"notes.txt");
    let original = fs::read(&fixture.path).unwrap();
    let context = egui::Context::default();
    let root = fixture.directory.join("sessions");
    let stage = unfinished_save(&root, &fixture, b"checked new archive");
    // Canceling keeps it for the next start.
    for answer in [NativeAlertAnswer::Cancel, NativeAlertAnswer::Action(1)] {
        let mut workspace = ArchiveWorkspace::default();
        workspace.temporary.set_root(root.clone());
        let asked = script_alerts(&mut workspace, &[answer]);
        workspace.begin_temporary_session(&context);
        settle(&mut workspace, &context);
        assert_eq!(asked.lock().unwrap().len(), 1);
    }
    assert!(!stage.exists());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn an_archive_inside_the_recovery_root_stays_out_of_recent_archives() {
    let session = arcforge_core::archive::temporary::process_session().unwrap();
    let folder = session
        .private_folder("test", Sensitivity::Ordinary)
        .unwrap();
    let path = folder.path().join("inner.zip");
    fs::write(&path, stored_zip(b"notes.txt", b"notes")).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(path.clone(), &context);
    finish_job(&mut workspace);
    assert!(workspace.document.is_some());
    assert!(!workspace.recent_archives.contains(&path));
}

#[cfg(unix)]
#[test]
fn a_link_to_a_recovery_copy_stays_out_of_recent_archives() {
    let session = arcforge_core::archive::temporary::process_session().unwrap();
    let folder = session
        .private_folder("test", Sensitivity::Ordinary)
        .unwrap();
    let path = folder.path().join("inner.zip");
    fs::write(&path, stored_zip(b"notes.txt", b"notes")).unwrap();

    let fixture = Fixture::new(b"fixture.txt");
    let link = fixture.directory.join("alias.zip");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    let settings = fixture.directory.join("settings.json");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.load_settings(settings.clone(), &context);
    workspace.open(link, &context);
    finish_job(&mut workspace);
    workspace.poll_background(&context);
    assert!(workspace.document.is_some());
    assert!(workspace.recent_archives.is_empty());
    drop(workspace);
    assert!(
        Settings::load(&settings)
            .unwrap()
            .recent_archives()
            .is_empty()
    );
}

#[cfg(windows)]
#[test]
fn a_copy_another_app_holds_open_is_reported_and_asked_about_when_quitting() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(0), NativeAlertAnswer::Action(1)],
    );
    let path = open_first_file(&mut workspace, &context);
    // FILE_SHARE_READ only, as an editor that keeps its file open does.
    let held = fs::File::options()
        .read(true)
        .share_mode(1)
        .open(&path)
        .unwrap();
    assert!(workspace.hold_window_close());
    settle(&mut workspace, &context);
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "Try Again, then Quit Anyway: {asked:?}");
    assert_eq!(
        asked[0].question,
        "“notes.txt” is still open in another app."
    );
    assert_eq!(asked[0].actions[0].label, "Try Again");
    assert_eq!(asked[0].actions[1].label, "Quit Anyway");
    assert!(workspace.temporary.exit_done());
    assert_eq!(workspace.temporary.blocked(), 0);
    drop(held);
}

/// A folder without write permission holds its files.
#[cfg(unix)]
#[test]
fn a_copy_that_cannot_be_removed_is_asked_about_when_quitting() {
    use std::os::unix::fs::PermissionsExt as _;

    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(
        &mut workspace,
        &[NativeAlertAnswer::Action(0), NativeAlertAnswer::Action(1)],
    );
    let path = open_first_file(&mut workspace, &context);
    let folder = path.parent().unwrap().to_owned();
    let permissions = fs::metadata(&folder).unwrap().permissions();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();
    assert!(workspace.hold_window_close());
    settle(&mut workspace, &context);
    fs::set_permissions(&folder, permissions).unwrap();
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 2, "Try Again, then Quit Anyway: {asked:?}");
    assert_eq!(
        asked[0].question,
        "ArcForge could not remove the remaining temporary copies."
    );
    assert!(workspace.temporary.exit_done());
}

/// An alert that stays on screen until the test answers it.
#[cfg(feature = "native-capture")]
struct Held(Arc<Mutex<Option<NativeAlertAnswer>>>);

#[cfg(feature = "native-capture")]
impl std::future::Future for Held {
    type Output = NativeAlertAnswer;

    fn poll(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<NativeAlertAnswer> {
        self.0
            .lock()
            .unwrap()
            .take()
            .map_or(std::task::Poll::Pending, std::task::Poll::Ready)
    }
}

/// Scene 84 is the last scene on Windows and Linux, where the observer
/// closes the alert from outside: the presenters report closing the window
/// as Cancel. The capture cleans up when the run ends, and also after
/// Discard.
#[cfg(feature = "native-capture")]
#[test]
fn capture_scenes_83_and_84_clean_up_when_the_last_alert_is_canceled() {
    capture_scenes_83_and_84(NativeAlertAnswer::Cancel);
}

#[cfg(feature = "native-capture")]
#[test]
fn capture_scenes_83_and_84_clean_up_when_the_last_alert_is_discarded() {
    capture_scenes_83_and_84(NativeAlertAnswer::Action(1));
}

#[cfg(feature = "native-capture")]
fn capture_scenes_83_and_84(recovery_answer: NativeAlertAnswer) {
    use crate::filesystem::FilesystemBrowser;
    use crate::native_capture::{ReadyScene, Scene};

    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Documents/Handbook.txt", b"Handbook\n"),
            (b"Field Notes/Data/readings.csv", b"time,depth\n09:00,4.2\n"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    workspace.filesystem =
        Some(FilesystemBrowser::without_platform_places(context.clone()).unwrap());
    workspace.filesystem_initialized = true;
    // Scene 10 opened the same file twice.
    let document = workspace.document.clone().unwrap();
    let opener = Arc::new(Opener::default());
    for _ in 0..2 {
        workspace.submit_open_file(
            document.clone(),
            0,
            Arc::new(open_file::Handoff::Application(opener.clone(), editor())),
            "Opening…",
            &context,
        );
        finish_job(&mut workspace);
    }
    let [first, second] = workspace.temporary.copies() else {
        panic!("scene 10 leaves two copies: {:?}", workspace.error);
    };
    let (unchanged, changed) = (first.path().to_path_buf(), second.path().to_path_buf());
    let original = fs::read(&changed).unwrap();

    let answer = Arc::new(Mutex::new(None));
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (slot, recorder) = (answer.clone(), asked.clone());
    workspace.set_native_alerts(Box::new(move |alert, _| {
        recorder.lock().unwrap().push(alert.question.clone());
        Box::pin(Held(slot.clone()))
    }));
    let saved_copy = fixture.directory.join("unused.zip");
    let mut frame = 0;
    let mut ready = |workspace: &mut ArchiveWorkspace, scene: Scene| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            native_workspace_frame(
                &context,
                workspace,
                egui::vec2(1280.0, 800.0),
                frame,
                Vec::new(),
            );
            frame += 1;
            let prepared = workspace
                .prepare_native_capture(scene, &context, &saved_copy)
                .unwrap_or_else(|_| panic!("failed to prepare capture {}", scene.name()));
            if let Some(prepared) = prepared {
                return prepared;
            }
            workspace.service_native_picker(&NoNativeParent, &context);
            assert!(
                std::time::Instant::now() < deadline,
                "{} did not become ready",
                scene.name()
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    };

    // Scene 83: quitting removes the unchanged copy and asks about the
    // changed one.
    let ReadyScene::TemporaryAlert(question) = ready(&mut workspace, Scene::ChangedCopyQuestion)
    else {
        panic!("scene 83 must report its alert");
    };
    assert_eq!(question.archive_name, "fixture.zip");
    assert_eq!(question.file_name, "Handbook.txt");
    assert_eq!(
        question.question,
        "Do you want to keep the changes made to “Handbook.txt”?"
    );
    assert!(
        question.detail.starts_with(
            "It was opened from “fixture.zip” and changed in another app. ArcForge deletes its temporary copies when it quits."
        ),
        "{}",
        question.detail
    );
    assert_eq!(question.actions, ["Keep…", "Delete"]);
    assert_eq!((question.kind, question.destructive), ("warning", Some(1)));
    assert_eq!((question.copies, question.held_copies), (1, 0));
    assert!(question.quitting && question.unchanged_copy_removed);
    assert!(question.abandoned_session.is_none() && question.error.is_none());
    assert!(!unchanged.exists());
    assert!(
        fs::read(&changed)
            .unwrap()
            .ends_with(b"Edited in another app.\n")
    );
    *answer.lock().unwrap() = Some(NativeAlertAnswer::Cancel);

    // Scene 84 starts once Cancel kept the copy and the capture undid its
    // edit; the scan finds the session the capture left.
    let ReadyScene::TemporaryAlert(recovery) = ready(&mut workspace, Scene::RecoveryAlert) else {
        panic!("scene 84 must report its alert");
    };
    assert_eq!(fs::read(&changed).unwrap(), original);
    let [kept] = workspace.temporary.copies() else {
        panic!("Cancel keeps the changed copy");
    };
    assert_eq!(
        kept.state().unwrap(),
        arcforge_core::archive::temporary::CopyState::Unmodified
    );
    assert_eq!(recovery.archive_name, "fixture.zip");
    assert_eq!(recovery.file_name, "readings.csv");
    assert_eq!(
        recovery.question,
        "Do you want to recover 1 file from a session that ended unexpectedly?"
    );
    assert!(
        recovery
            .detail
            .contains("“readings.csv” from “fixture.zip”"),
        "{}",
        recovery.detail
    );
    assert_eq!(recovery.actions, ["Recover…", "Discard"]);
    assert_eq!((recovery.kind, recovery.destructive), ("warning", Some(1)));
    assert_eq!((recovery.copies, recovery.held_copies), (1, 1));
    assert!(!recovery.quitting && recovery.error.is_none());
    let ended = fixture
        .directory
        .join("sessions")
        .join(recovery.abandoned_session.as_deref().unwrap());
    assert!(ended.is_dir());
    *answer.lock().unwrap() = Some(recovery_answer);

    // The capture handles the answer and waits for normal window-close
    // cleanup before reporting a completed run.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !workspace
        .finish_native_capture(&context)
        .unwrap_or_else(|error| panic!("finishing the capture: {error}"))
    {
        native_workspace_frame(
            &context,
            &mut workspace,
            egui::vec2(1280.0, 800.0),
            frame,
            Vec::new(),
        );
        frame += 1;
        workspace.service_native_picker(&NoNativeParent, &context);
        assert!(
            std::time::Instant::now() < deadline,
            "the capture did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(!ended.exists());
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(
        *asked.lock().unwrap(),
        [question.question.clone(), recovery.question.clone()]
    );
    assert!(workspace.temporary.exit_done());
    assert!(!changed.exists(), "capture exit releases the restored copy");
}

/// A RAR of `inner.zip`, which holds `notes.txt` in the plain, encrypted
/// with the password "password"; `encrypt_names` encrypts its list of
/// files too.
pub(super) fn encrypted_outer(encrypt_names: bool) -> Fixture {
    use arcforge_core::archive::rar::RarWriteOptions;
    use arcforge_core::archive::{
        CreateFormat, CreateOptions, InputLimits, NewArchiveEncryption, StreamLimits,
        create_archive_encrypted, plan_new_archive_inputs,
    };
    let mut fixture = Fixture::new(b"unused.txt");
    fs::remove_file(&fixture.path).unwrap();
    let inner = fixture.directory.join("inner.zip");
    fs::write(&inner, stored_zip(b"notes.txt", b"plain notes\n")).unwrap();
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(
        std::slice::from_ref(&inner),
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    fixture.path = fixture.directory.join("locked.rar");
    create_archive_encrypted(
        &inputs,
        &fixture.path,
        &CreateOptions {
            format: CreateFormat::Rar(RarWriteOptions::default()),
            ..CreateOptions::default()
        },
        Some(&NewArchiveEncryption {
            password: ArchivePassword::new("password".into()).unwrap(),
            encrypt_names,
        }),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    fs::remove_file(&inner).unwrap();
    fixture
}

/// A file opened from an archive inside an encrypted one was decrypted to
/// be read, as the encrypted archive's own files are, whether the entry or
/// the list of files was encrypted: its copy is sensitive, keeps no name in
/// its record and goes when the window leaves that archive (#54).
#[test]
fn a_copy_from_inside_an_encrypted_archive_goes_with_its_level() {
    for encrypt_names in [false, true] {
        let fixture = encrypted_outer(encrypt_names);
        let context = egui::Context::default();
        // As `workspace_for`, settling the prompt an encrypted list of files
        // asks before the archive opens.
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
        let asked = script_alerts(&mut workspace, &[]);
        workspace.open(fixture.path.clone(), &context);
        settle(&mut workspace, &context);
        assert!(workspace.document.is_some(), "{:?}", workspace.error);
        let inner = workspace
            .document
            .as_ref()
            .unwrap()
            .snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == "inner.zip")
            .expect("the RAR holds inner.zip")
            .id;
        workspace.open_entry_as_archive(inner, &context);
        settle(&mut workspace, &context);
        assert_eq!(workspace.levels.depth(), 1, "{}", workspace.status);
        let path = open_first_file(&mut workspace, &context);
        let [copy] = workspace.temporary.copies() else {
            panic!("the copy is owned");
        };
        assert_eq!(
            copy.sensitivity(),
            Sensitivity::Sensitive,
            "names encrypted: {encrypt_names}"
        );

        workspace.dispatch_command(WorkspaceCommand::GoBack, &context);
        settle(&mut workspace, &context);
        assert_eq!(workspace.levels.depth(), 0);
        assert!(workspace.temporary.copies().is_empty());
        assert!(!path.exists(), "removed when its level was left");
        assert!(asked.lock().unwrap().is_empty());
    }
}

/// Filename choices for an archive inside an encrypted one stay in the
/// session, as the encrypted archive's do: Remember for this archive is
/// off in the native review and in the window's own, and an Apply asked
/// to remember anyway applies the choice and writes nothing (#54).
#[test]
fn filename_choices_inside_an_encrypted_archive_are_not_remembered() {
    use crate::filename_review::ReviewScope;
    use arcforge_core::archive::{FilenameChoice, FilenameEncoding};
    use egui::accesskit::Role;
    for encrypt_names in [false, true] {
        let fixture = encrypted_outer(encrypt_names);
        let preferences = fixture
            .directory
            .join("private-preferences")
            .join("filenames.json");
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut workspace = ArchiveWorkspace {
            filename_preferences_path: Some(preferences.clone()),
            ..Default::default()
        };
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
        let asked = script_alerts(&mut workspace, &[]);
        workspace.open(fixture.path.clone(), &context);
        settle(&mut workspace, &context);
        let inner = workspace
            .document
            .as_ref()
            .expect("the RAR opens")
            .snapshot
            .entries
            .iter()
            .find(|entry| entry.name.display == "inner.zip")
            .expect("the RAR holds inner.zip")
            .id;
        workspace.open_entry_as_archive(inner, &context);
        settle(&mut workspace, &context);
        assert_eq!(workspace.levels.depth(), 1, "{}", workspace.status);

        // The window's own review.
        workspace.dispatch_command(WorkspaceCommand::FilenameEncoding, &context);
        finish_job(&mut workspace);
        assert!(workspace.filename_review.open);
        let mut remember_disabled = None;
        for frame in 0..3 {
            let update = super::native_workspace_frame(
                &context,
                &mut workspace,
                egui::vec2(1100.0, 800.0),
                frame,
                Vec::new(),
            )
            .platform_output
            .accesskit_update
            .expect("enabled accessibility tree");
            remember_disabled = update
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.role() == Role::CheckBox
                        && node.label() == Some("Remember for this archive")
                })
                .map(|(_, node)| node.is_disabled());
        }
        assert_eq!(remember_disabled, Some(true), "names: {encrypt_names}");

        // The native review.
        workspace.set_native_filename_review_attached(true);
        let view = workspace
            .native_filename_review()
            .expect("the review is open");
        assert!(!view.can_remember, "names: {encrypt_names}");
        workspace.answer_native_filename_review(FilenameReviewAction::Remember(true), &context);
        assert!(!workspace.filename_review.remember);

        workspace.preview_filename_choice(
            ReviewScope::Archive,
            FilenameChoice {
                encoding: Some(FilenameEncoding::Cp437),
                ..FilenameChoice::default()
            },
            &context,
        );
        finish_job(&mut workspace);
        workspace.filename_review.remember = true;
        accept_filename_review(&mut workspace, &context);
        let document = workspace.document.as_ref().unwrap();
        assert_eq!(
            document.snapshot.policy.archive.encoding,
            Some(FilenameEncoding::Cp437)
        );
        assert!(!document.filename_preferences.active);
        assert!(!preferences.exists(), "names: {encrypt_names}");
        assert!(asked.lock().unwrap().is_empty());
    }
}

/// Hold a native drag of the archive's first row, as dragging the row out
/// of the window does.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(super) fn drag_first_row(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    workspace.set_native_archive_drag_attached(true);
    let payload = workspace.drag_payload(&RowKey::Entry(0), 0).unwrap();
    egui::DragAndDrop::set_payload(context, payload);
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn a_stopped_write_reports_cancellation_but_a_refused_gesture_keeps_the_status() {
    for started in [false, true] {
        let fixture = Fixture::new(b"notes.txt");
        let context = egui::Context::default();
        let mut workspace = workspace_for(&fixture, &context);
        drag_first_row(&mut workspace, &context);
        #[cfg(windows)]
        let (request, work) = workspace.prepare_windows_archive_drag(&context).unwrap();
        #[cfg(target_os = "linux")]
        let (request, work) = workspace.prepare_linux_archive_drag(&context).unwrap();
        workspace.native_archive_drag_started(work, &context);
        workspace.status = "Ready".into();
        if started {
            #[cfg(windows)]
            (request.writing)();
            #[cfg(target_os = "linux")]
            let _copies = ((request.plan)().unwrap().write)().unwrap().unwrap();
            assert!(workspace.archive_drag_writing());
            assert!(workspace.stop_archive_drag());
        }
        #[cfg(windows)]
        (request.complete)(Ok(crate::DropOutcome::Canceled));
        #[cfg(target_os = "linux")]
        (request.complete)(Ok(false));
        workspace.update_archive_drag();
        assert!(!workspace.archive_drag_writing());
        assert_eq!(
            workspace.status,
            if started {
                "Canceled the drop"
            } else {
                "Ready"
            }
        );
        assert!(workspace.error.is_none());
        assert!(workspace.temporary.copies().is_empty());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_file_manager_controls_the_copy_after_handoff() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    drag_first_row(&mut workspace, &context);
    let (request, work) = workspace.prepare_linux_archive_drag(&context).unwrap();
    workspace.native_archive_drag_started(work, &context);
    let copies = ((request.plan)().unwrap().write)().unwrap().unwrap();
    assert!(workspace.can_stop_archive_drag());
    copies.hand_off().unwrap();
    assert!(!workspace.can_stop_archive_drag());
    assert!(!workspace.archive_drag_writing());
    (request.complete)(Ok(true));
    workspace.update_archive_drag();
    assert_eq!(
        workspace.status,
        "Sent file paths. If a file opens empty, use Extract…"
    );
    assert_eq!(workspace.temporary.copies().len(), 1);
}

#[cfg(target_os = "linux")]
#[test]
fn the_receiver_can_decline_after_reading_the_file_list() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    drag_first_row(&mut workspace, &context);
    let (request, work) = workspace.prepare_linux_archive_drag(&context).unwrap();
    workspace.native_archive_drag_started(work, &context);
    let copies = ((request.plan)().unwrap().write)().unwrap().unwrap();
    copies.hand_off().unwrap();
    // An intervening repaint adopts the handed-off copies before XdndFinished.
    workspace.update_archive_drag();
    assert_eq!(workspace.temporary.copies().len(), 1);
    (request.complete)(Ok(false));
    workspace.update_archive_drag();
    assert_eq!(
        workspace.status,
        "Drop not confirmed. If a file opens empty, use Extract…"
    );
    assert_eq!(workspace.temporary.copies().len(), 1);
    assert!(workspace.error.is_none());
}

#[cfg(target_os = "linux")]
#[test]
fn stopping_the_linux_writer_before_the_first_copy_is_not_a_write_error() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    drag_first_row(&mut workspace, &context);
    let (request, work) = workspace.prepare_linux_archive_drag(&context).unwrap();
    workspace.native_archive_drag_started(work, &context);
    let planned = (request.plan)().unwrap();
    workspace.cancel_pending_archive_drags();
    let result = (planned.write)();
    assert!(
        matches!(result, Ok(None)),
        "user cancellation was returned as a writer failure"
    );
    assert!(!planned.paths[0].exists());
}

/// Edit a copy as its app would, and give the update question its turn.
#[cfg(any(target_os = "macos", windows))]
fn edit_in_app(workspace: &mut ArchiveWorkspace, context: &egui::Context, path: &Path) {
    fs::write(path, b"saved in the app").unwrap();
    let mut now = Instant::now();
    sample_editor(workspace, &mut now);
    sample_editor(workspace, &mut now);
    show_editor_offer(workspace, context);
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[test]
fn apps_are_offered_files_that_hold_at_most_128_mib_together() {
    use crate::moving::outbound::{APP_DRAG_LIMIT, within_app_limit};
    assert_eq!(APP_DRAG_LIMIT, 128 * 1024 * 1024);
    assert!(within_app_limit([Some(APP_DRAG_LIMIT)]));
    assert!(within_app_limit([Some(APP_DRAG_LIMIT - 1), Some(1)]));
    assert!(!within_app_limit([Some(APP_DRAG_LIMIT), Some(1)]));
    assert!(!within_app_limit([Some(u64::MAX), Some(u64::MAX)]));
    // A folder, or an entry the document no longer has.
    assert!(!within_app_limit([Some(1), None]));
}

#[cfg(target_os = "macos")]
#[test]
fn a_file_whose_name_has_a_backslash_is_dragged_out() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"dev\\x2d.mount", b"first"), (b"What?.txt", b"second")]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    workspace.select_all_visible(&context);
    workspace.set_native_archive_drag_attached(true);
    let key = workspace.selected_keys()[0].clone();
    let payload = workspace.drag_payload(&key, 0).unwrap();
    egui::DragAndDrop::set_payload(&context, payload);
    let (requests, _ended, _work) = workspace.prepare_native_archive_drag(&context).unwrap();
    assert_eq!(requests.len(), 2);
}

#[cfg(target_os = "macos")]
#[test]
fn a_dragged_folder_goes_only_to_finder() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"A/notes.txt", b"first"), (b"small.txt", b"second")]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    workspace.select_all_visible(&context);
    workspace.set_native_archive_drag_attached(true);
    let key = workspace.selected_keys()[0].clone();
    let payload = workspace.drag_payload(&key, 0).unwrap();
    egui::DragAndDrop::set_payload(&context, payload);
    let (requests, _ended, _work) = workspace.prepare_native_archive_drag(&context).unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests.iter().any(|request| request.directory));
    // One folder keeps every item from apps, so none gets a partial drop.
    assert!(requests.iter().all(|request| request.open.is_none()));
}

/// A Wayland receiver that asks for the list during motion gets files
/// written then only when they fit the limit that apps get on macOS; a
/// folder waits for the drop.
#[cfg(target_os = "linux")]
#[test]
fn a_linux_drag_writes_early_only_files_within_the_app_limit() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"A/notes.txt", b"first"), (b"small.txt", b"second")]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    workspace.set_native_archive_drag_attached(true);
    let small = workspace
        .document
        .as_ref()
        .unwrap()
        .snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == "small.txt")
        .unwrap()
        .id;
    workspace.selected_entries = std::collections::BTreeSet::from([small]);
    let payload = workspace.drag_payload(&RowKey::Entry(small), 1).unwrap();
    egui::DragAndDrop::set_payload(&context, payload);
    let (request, _work) = workspace.prepare_linux_archive_drag(&context).unwrap();
    assert!(request.early);

    // A folder in the selection keeps every item for the drop.
    workspace.set_native_archive_drag_attached(true);
    workspace.select_all_visible(&context);
    let key = workspace.selected_keys()[0].clone();
    let payload = workspace.drag_payload(&key, 0).unwrap();
    egui::DragAndDrop::set_payload(&context, payload);
    let (request, _work) = workspace.prepare_linux_archive_drag(&context).unwrap();
    assert!(!request.early);
}

/// Apps are offered a TAR's file, which a raw TAR reads on its own, but
/// not a hard link to it, whose size the TAR does not record.
#[cfg(target_os = "macos")]
#[test]
fn a_hard_link_goes_only_to_finder() {
    let mut fixture = Fixture::new(b"unused.txt");
    fixture.path = fixture.directory.join("links.tar");
    let mut tar = super::large_open::ustar(&[("notes.txt", b"linked data")]);
    tar.truncate(tar.len() - 1024);
    let mut header = [0_u8; 512];
    header[..9].copy_from_slice(b"notes.lnk");
    header[100..107].copy_from_slice(b"0000644");
    header[108..115].copy_from_slice(b"0000000");
    header[116..123].copy_from_slice(b"0000000");
    header[124..135].copy_from_slice(b"00000000000");
    header[136..147].copy_from_slice(b"00000000000");
    header[148..156].copy_from_slice(b"        ");
    header[156] = b'1';
    header[157..166].copy_from_slice(b"notes.txt");
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    let sum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    tar.extend_from_slice(&header);
    tar.resize(tar.len() + 1024, 0);
    fs::write(&fixture.path, tar).unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let document = workspace.document.as_ref().unwrap();
    let mut ids = document
        .snapshot
        .entries
        .iter()
        .map(|entry| (entry.name.display.clone(), entry.id))
        .collect::<Vec<_>>();
    ids.sort();
    assert_eq!(ids.len(), 2, "{ids:?}");
    // The rows are sorted by name, as `ids` is.
    for (index, (name, id)) in ids.into_iter().enumerate() {
        workspace.set_native_archive_drag_attached(true);
        let payload = workspace.drag_payload(&RowKey::Entry(id), index).unwrap();
        egui::DragAndDrop::set_payload(&context, payload);
        let (requests, _ended, _work) = workspace.prepare_native_archive_drag(&context).unwrap();
        let [request] = requests.as_slice() else {
            panic!("one dragged row makes one item");
        };
        assert_eq!(request.name, name);
        assert_eq!(request.open.is_some(), name == "notes.txt", "{name}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_numbered_finder_destination_waits_for_the_conflict_choice() {
    use crate::MacPromiseDelivery;

    for (answer, keeps_both) in [
        (NativeAlertAnswer::Cancel, false),
        (NativeAlertAnswer::Action(0), true),
    ] {
        let fixture = Fixture::new(b"notes.txt");
        let context = egui::Context::default();
        let mut workspace = workspace_for(&fixture, &context);
        drag_first_row(&mut workspace, &context);
        let (mut requests, ended, work) = workspace.prepare_native_archive_drag(&context).unwrap();
        let request = requests.pop().unwrap();
        (request.claimed)();
        ended(true);
        workspace.native_archive_drag_started(work, &context);

        let original = fixture.directory.join("notes.txt");
        fs::write(&original, b"existing content").unwrap();
        let numbered = fixture.directory.join("notes 2.txt");
        let before = original.clone();
        let after = numbered.clone();
        let questions = Arc::new(Mutex::new(Vec::new()));
        let asked = Arc::clone(&questions);
        workspace.set_native_alerts(Box::new(move |alert, _| {
            assert_eq!(fs::read(&before).unwrap(), b"existing content");
            assert!(!after.exists());
            asked.lock().unwrap().push(alert.question);
            Box::pin(std::future::ready(answer.clone()))
        }));

        let (done, result) = std::sync::mpsc::channel();
        let target = numbered.clone();
        let writer = std::thread::spawn(move || {
            done.send((request.write)(&target, true)).unwrap();
        });
        let until = Instant::now() + Duration::from_secs(5);
        let outcome = loop {
            workspace.service_native_picker(&NoNativeParent, &context);
            match result.recv_timeout(Duration::from_millis(10)) {
                Ok(outcome) => break Some(outcome),
                Err(_) if Instant::now() < until => continue,
                Err(_) => break None,
            }
        };
        workspace.cancel_pending_archive_drags();
        writer.join().unwrap();

        let outcome = outcome
            .expect("the answer should release the writer")
            .unwrap();
        assert_eq!(
            *questions.lock().unwrap(),
            ["Keep both items named “notes.txt”?"]
        );
        assert_eq!(matches!(outcome, MacPromiseDelivery::Written), keeps_both);
        assert_eq!(fs::read(original).unwrap(), b"existing content");
        assert_eq!(numbered.exists(), keeps_both);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_finder_conflict_can_cancel_the_whole_selection_before_any_file_is_written() {
    use crate::MacPromiseDelivery;

    let fixture = Fixture::new(b"first.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"first.txt", b"first bytes"),
            (b"notes.txt", b"notes bytes"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    workspace.select_row(0, egui::Modifiers::NONE);
    workspace.select_row(1, egui::Modifiers::COMMAND);
    drag_first_row(&mut workspace, &context);
    let (mut requests, ended, work) = workspace.prepare_native_archive_drag(&context).unwrap();
    assert_eq!(requests.len(), 2);
    requests.sort_by(|first, second| first.name.cmp(&second.name));
    for request in &requests {
        (request.claimed)();
    }
    ended(true);
    workspace.native_archive_drag_started(work, &context);

    let original = fixture.directory.join("notes.txt");
    fs::write(&original, b"existing content").unwrap();
    let first = fixture.directory.join("first.txt");
    let numbered = fixture.directory.join("notes 2.txt");
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Cancel]);
    let (done, result) = std::sync::mpsc::channel();
    let targets = [first.clone(), numbered.clone()];
    let writer = std::thread::spawn(move || {
        let answers = requests
            .into_iter()
            .zip(targets)
            .enumerate()
            .map(|(index, (request, path))| (request.write)(&path, index == 1))
            .collect::<Vec<_>>();
        done.send(answers).unwrap();
    });
    let until = Instant::now() + Duration::from_secs(5);
    let answers = loop {
        workspace.service_native_picker(&NoNativeParent, &context);
        match result.recv_timeout(Duration::from_millis(10)) {
            Ok(answers) => break Some(answers),
            Err(_) if Instant::now() < until => continue,
            Err(_) => break None,
        }
    };
    workspace.cancel_pending_archive_drags();
    writer.join().unwrap();

    let answers = answers.expect("the answer should release both writers");
    assert!(
        answers
            .into_iter()
            .all(|answer| matches!(answer, Ok(MacPromiseDelivery::Cancelled)))
    );
    assert_eq!(asked.lock().unwrap().len(), 1);
    assert_eq!(fs::read(original).unwrap(), b"existing content");
    assert!(!first.exists());
    assert!(!numbered.exists());
}

#[cfg(target_os = "macos")]
#[test]
fn a_finder_conflict_waits_for_an_open_file_picker_to_deliver_its_choice() {
    let fixture = Fixture::new(b"notes.txt");
    let other = Fixture::new(b"another.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[NativeAlertAnswer::Cancel]);
    drag_first_row(&mut workspace, &context);
    let (mut requests, ended, work) = workspace.prepare_native_archive_drag(&context).unwrap();
    let request = requests.pop().unwrap();
    (request.claimed)();
    ended(true);
    workspace.native_archive_drag_started(work, &context);

    let (choose, picked) = std::sync::mpsc::channel::<PathBuf>();
    workspace.native_picker = Some(PendingNativePicker {
        generation: workspace.generation,
        purpose: NativePickerPurpose::OpenArchive,
        future: Box::pin(std::future::poll_fn(move |_| match picked.try_recv() {
            Ok(path) => Poll::Ready(Ok(Some(crate::Picked::paths(vec![path])))),
            Err(std::sync::mpsc::TryRecvError::Empty) => Poll::Pending,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Poll::Ready(Ok(None)),
        })),
        waker: Waker::noop().clone(),
    });
    let target = fixture.directory.join("notes 2.txt");
    let writer = std::thread::spawn(move || (request.write)(&target, true));
    let until = Instant::now() + Duration::from_secs(5);
    while !workspace.can_stop_archive_drag() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    let pending = workspace.can_stop_archive_drag();
    workspace.service_native_picker(&NoNativeParent, &context);
    let asked_before_choice = !asked.lock().unwrap().is_empty();
    choose.send(other.path.clone()).unwrap();
    workspace.service_native_picker(&NoNativeParent, &context);
    finish_job(&mut workspace);
    workspace.cancel_pending_archive_drags();
    writer.join().unwrap().unwrap();

    assert!(
        pending,
        "the native callback should be waiting for its conflict choice"
    );
    assert!(
        !asked_before_choice,
        "the Finder review must wait for the file picker"
    );
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        other.path
    );
}

#[cfg(target_os = "macos")]
fn wait_for_drag_result(mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < end, "the drag worker did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(target_os = "macos")]
fn ready_drag_path(workspace: &mut ArchiveWorkspace, context: &egui::Context) -> PathBuf {
    drag_first_row(workspace, context);
    workspace.prepare_drag_file_urls(context);
    wait_for_drag_result(|| workspace.drag_file_urls.paths().is_some());
    let path = workspace.drag_file_urls.paths().unwrap()[0].clone();
    assert_eq!(fs::read(&path).unwrap(), b"Fixture preview\n");
    // More frames in the same gesture must not start more writes.
    workspace.prepare_drag_file_urls(context);
    assert_eq!(
        workspace.drag_file_urls.paths().unwrap(),
        std::slice::from_ref(&path)
    );
    assert!(workspace.temporary.copies().is_empty());
    path
}

#[cfg(target_os = "macos")]
#[test]
fn ready_drag_uses_one_promise_and_watches_the_exact_file_an_app_drops() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[]);
    let path = ready_drag_path(&mut workspace, &context);
    let (requests, ended, work) = workspace.prepare_native_archive_drag(&context).unwrap();
    workspace.native_archive_drag_started(work, &context);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].immediate.as_ref(), Some(&path));
    assert!(requests[0].open.is_none());
    ended(true);
    wait_for_drag_result(|| {
        workspace.update_archive_drag();
        workspace.temporary.copies().len() == 1
            && workspace.status == "Gave the dropped items to the app"
    });
    workspace.close(&context);
    assert!(path.exists());
    edit_in_app(&mut workspace, &context, &path);
    assert_eq!(
        asked.lock().unwrap()[0].question,
        "Do you want to update “notes.txt” in “fixture.zip”?"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn ready_drag_withdraws_when_finder_claims_the_promise_or_the_drag_is_canceled() {
    for finder in [false, true] {
        let fixture = Fixture::new(b"notes.txt");
        let context = egui::Context::default();
        let mut workspace = workspace_for(&fixture, &context);
        let path = ready_drag_path(&mut workspace, &context);
        let (requests, ended, work) = workspace.prepare_native_archive_drag(&context).unwrap();
        workspace.native_archive_drag_started(work, &context);
        assert!(requests[0].open.is_none());
        if finder {
            (requests[0].claimed)();
        }
        ended(finder);
        wait_for_drag_result(|| !path.exists());
        if finder {
            let target = fixture.directory.join("Finder").join("notes.txt");
            fs::create_dir(target.parent().unwrap()).unwrap();
            (requests[0].write)(&target, false).unwrap();
            assert_eq!(fs::read(target).unwrap(), b"Fixture preview\n");
        }
        workspace.update_archive_drag();
        assert!(workspace.temporary.copies().is_empty());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn ready_drag_never_reuses_a_copy_for_another_gesture_or_an_internal_move() {
    for replacement in [false, true] {
        let fixture = Fixture::new(b"notes.txt");
        let context = egui::Context::default();
        let mut workspace = workspace_for(&fixture, &context);
        let path = ready_drag_path(&mut workspace, &context);
        if replacement {
            drag_first_row(&mut workspace, &context);
            let (requests, _, _) = workspace.prepare_native_archive_drag(&context).unwrap();
            assert!(requests[0].immediate.is_none());
            assert!(requests[0].open.is_some());
        } else {
            egui::DragAndDrop::clear_payload(&context);
            workspace.prepare_drag_file_urls(&context);
        }
        wait_for_drag_result(|| !path.exists());
        assert!(workspace.temporary.copies().is_empty());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn ready_drag_does_not_prepare_ordinary_selection_changes() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    workspace.set_native_archive_drag_attached(true);
    workspace.select_row(0, egui::Modifiers::NONE);
    workspace.prepare_drag_file_urls(&context);
    assert!(!workspace.drag_file_urls.started());
}

#[cfg(target_os = "macos")]
#[test]
fn ready_drag_budgets_the_whole_selection_and_keeps_on_demand_urls_available() {
    const FOUR_MIB: usize = 4 * 1024 * 1024;
    for (count, size, last_extra, starts) in [
        (32, 1, 0, true),
        (33, 1, 0, false),
        (2, FOUR_MIB, 0, true),
        (2, FOUR_MIB, 1, false),
    ] {
        let fixture = Fixture::new(b"unused.txt");
        let body = vec![b'x'; size + last_extra];
        let names: Vec<_> = (0..count).map(|id| format!("File{id:02}.txt")).collect();
        let files: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(index, name)| {
                let len = if index + 1 == count { body.len() } else { size };
                (name.as_bytes(), &body[..len])
            })
            .collect();
        fs::write(&fixture.path, stored_zip_entries(&files)).unwrap();
        let context = egui::Context::default();
        let mut workspace = workspace_for(&fixture, &context);
        workspace.select_all_visible(&context);
        drag_first_row(&mut workspace, &context);
        workspace.prepare_drag_file_urls(&context);
        assert_eq!(
            workspace.drag_file_urls.started(),
            starts,
            "files={count} last={}",
            body.len()
        );
        if !starts {
            let (requests, ended, _work) = workspace.prepare_native_archive_drag(&context).unwrap();
            assert_eq!(requests.len(), count);
            assert!(
                requests
                    .iter()
                    .all(|item| item.immediate.is_none() && item.open.is_some())
            );
            ended(false);
        }
        wait_for_drag_result(|| !workspace.hold_window_close());
        assert!(workspace.temporary.copies().is_empty());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn ready_drag_is_bound_to_the_source_window_even_when_row_ids_and_generations_match() {
    let first = Fixture::new(b"first.txt");
    let second = Fixture::new(b"second.txt");
    let context = egui::Context::default();
    let mut source = workspace_for(&first, &context);
    let mut other = workspace_for(&second, &context);
    assert_eq!(source.generation, other.generation);
    other.set_native_archive_drag_attached(true);
    drag_first_row(&mut source, &context);
    other.prepare_drag_file_urls(&context);
    assert!(!other.drag_file_urls.started());
    assert!(other.prepare_native_archive_drag(&context).is_none());
    assert!(source.prepare_native_archive_drag(&context).is_some());
}

#[cfg(target_os = "macos")]
#[test]
fn ready_drag_cannot_outlive_a_close_request_before_the_native_drag_started() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let path = ready_drag_path(&mut workspace, &context);
    let held = workspace.hold_window_close();
    assert!(held || !path.exists(), "withdraw before allowing close");
    assert!(workspace.drag_file_urls.paths().is_none());
    wait_for_drag_result(|| {
        workspace.update_archive_drag();
        !workspace.hold_window_close()
    });
    assert!(!path.exists());
    assert!(workspace.temporary.copies().is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn an_app_that_reads_the_file_url_gets_one_copy_that_stays_watched_after_closing() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[]);
    drag_first_row(&mut workspace, &context);
    let (requests, ended, work) = workspace.prepare_native_archive_drag(&context).unwrap();
    workspace.native_archive_drag_started(work, &context);
    let [request] = requests.as_slice() else {
        panic!("one dragged row makes one item");
    };
    // The Dock reads the URL while the pointer is over an app's icon, and
    // the app reads it again when it opens the file.
    let path = (request.open.as_ref().unwrap())().unwrap();
    assert_eq!((request.open.as_ref().unwrap())().unwrap(), path);
    assert_eq!(path.file_name().unwrap(), "notes.txt");
    assert!(path.starts_with(fixture.directory.join("sessions")));
    ended(true);
    workspace.update_archive_drag();
    assert_eq!(workspace.status, "Gave the dropped items to the app");
    assert_eq!(workspace.temporary.copies().len(), 1);

    workspace.close(&context);
    assert!(workspace.document.is_none());
    assert!(path.exists());
    edit_in_app(&mut workspace, &context, &path);
    assert_eq!(
        asked.lock().unwrap()[0].question,
        "Do you want to update “notes.txt” in “fixture.zip”?"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_file_url_read_while_the_drag_was_held_goes_when_no_app_took_the_drop() {
    for finder_took_the_promise in [false, true] {
        let fixture = Fixture::new(b"notes.txt");
        let context = egui::Context::default();
        let mut workspace = workspace_for(&fixture, &context);
        drag_first_row(&mut workspace, &context);
        let (requests, ended, work) = workspace.prepare_native_archive_drag(&context).unwrap();
        workspace.native_archive_drag_started(work, &context);
        let path = (requests[0].open.as_ref().unwrap())().unwrap();
        assert!(path.exists());
        // Finder asks for the file's name when it takes the promise; it
        // may write it only after AppKit has ended the drag.
        if finder_took_the_promise {
            (requests[0].claimed)();
        }
        ended(finder_took_the_promise);
        workspace.update_archive_drag();
        assert!(!path.exists(), "{finder_took_the_promise}");
        assert!(workspace.temporary.copies().is_empty());
        let promised = fixture.directory.join("Finder").join("notes.txt");
        if finder_took_the_promise {
            fs::create_dir(promised.parent().unwrap()).unwrap();
            (requests[0].write)(&promised, false).unwrap();
            workspace.update_archive_drag();
            assert_eq!(fs::read(&promised).unwrap(), b"Fixture preview\n");
            assert_eq!(workspace.status, "Extracted to the drop destination");
        }
    }
}

/// A file that can run as a program gets no copy for an app. When the drop
/// then goes to Finder, which extracts it, the drag reports no failure.
#[cfg(target_os = "macos")]
#[test]
fn a_file_url_refused_while_held_is_reported_only_for_a_drop_on_an_app() {
    for finder_took_the_promise in [true, false] {
        let fixture = Fixture::new(b"build.sh");
        let context = egui::Context::default();
        let mut workspace = workspace_for(&fixture, &context);
        drag_first_row(&mut workspace, &context);
        let (requests, ended, work) = workspace.prepare_native_archive_drag(&context).unwrap();
        workspace.native_archive_drag_started(work, &context);
        assert!((requests[0].open.as_ref().unwrap())().is_err());
        workspace.update_archive_drag();
        assert!(
            workspace.error.is_none(),
            "reported while the button was held"
        );
        if finder_took_the_promise {
            (requests[0].claimed)();
            let promised = fixture.directory.join("Finder").join("build.sh");
            fs::create_dir(promised.parent().unwrap()).unwrap();
            (requests[0].write)(&promised, false).unwrap();
        }
        ended(true);
        workspace.update_archive_drag();
        assert_eq!(
            workspace.error.is_some(),
            !finder_took_the_promise,
            "{:?}",
            workspace.error
        );
        assert!(workspace.temporary.copies().is_empty());
    }
}

/// A receiver may read the file URL after AppKit has ended the drag. It
/// uses the copy, so the copy is recorded and watched at once.
#[cfg(target_os = "macos")]
#[test]
fn a_file_url_read_after_the_drag_ended_gives_a_watched_copy() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    drag_first_row(&mut workspace, &context);
    let (requests, ended, work) = workspace.prepare_native_archive_drag(&context).unwrap();
    workspace.native_archive_drag_started(work, &context);
    ended(true);
    workspace.update_archive_drag();
    let path = (requests[0].open.as_ref().unwrap())().unwrap();
    workspace.update_archive_drag();
    assert!(path.exists());
    assert_eq!(workspace.status, "Gave the dropped items to the app");
    let [copy] = workspace.temporary.copies() else {
        panic!("the late copy is watched");
    };
    assert_eq!(copy.path(), path);
    workspace.close(&context);
    assert!(path.exists(), "an app may have the late copy open");
}

#[cfg(target_os = "macos")]
#[test]
fn a_late_file_url_request_after_rejection_leaves_no_recovery_copy() {
    for (finder_took_the_promise, read_during_hover) in
        [(false, false), (false, true), (true, false), (true, true)]
    {
        let fixture = Fixture::new(b"notes.txt");
        let context = egui::Context::default();
        let mut workspace = workspace_for(&fixture, &context);
        drag_first_row(&mut workspace, &context);
        let (requests, ended, work) = workspace.prepare_native_archive_drag(&context).unwrap();
        workspace.native_archive_drag_started(work, &context);
        let open = requests[0].open.as_ref().unwrap();
        let held = read_during_hover.then(|| open().unwrap());
        if finder_took_the_promise {
            (requests[0].claimed)();
        }
        ended(finder_took_the_promise);
        assert!(
            open().is_err(),
            "a late URL was offered after the drag ended"
        );
        workspace.update_archive_drag();

        assert!(workspace.temporary.copies().is_empty());
        assert!(held.is_none_or(|path| !path.exists()));
        assert!(workspace.error.is_none());
    }
}

#[cfg(windows)]
#[test]
fn explorer_folder_drops_can_extract_script_files() {
    let fixture = Fixture::new(b"example.CMD");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    drag_first_row(&mut workspace, &context);
    let (request, _work) = workspace.prepare_windows_archive_drag(&context).unwrap();
    assert!(!request.explorer_copies);
    assert!((request.open)(false).is_err());
    let drop = (request.stage)().unwrap();
    assert_eq!(drop.paths[0].file_name().unwrap(), "example.CMD");
    assert_eq!(fs::read(&drop.paths[0]).unwrap(), b"Fixture preview\n");
}

#[cfg(windows)]
#[test]
fn explorer_prepared_copy_keeps_the_archived_modification_time() {
    const UTC_SECONDS: u32 = 1_655_209_800;
    let fixture = Fixture::new(b"notes.txt");
    fs::write(
        &fixture.path,
        stored_zip_records(
            &[(b"notes.txt", b"Fixture preview\n", 0)],
            Some((UTC_SECONDS, 0o100644)),
        ),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    drag_first_row(&mut workspace, &context);
    let (request, _work) = workspace.prepare_windows_archive_drag(&context).unwrap();
    assert!(request.explorer_copies);
    let copies = (request.open)(true).unwrap();
    let modified = fs::metadata(&copies.paths()[0])
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(
        modified,
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(u64::from(UTC_SECONDS))
    );
}

#[cfg(target_os = "macos")]
#[test]
fn an_accepted_macos_file_url_survives_failure_to_record_the_handoff() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    drag_first_row(&mut workspace, &context);
    let (requests, ended, work) = workspace.prepare_native_archive_drag(&context).unwrap();
    workspace.native_archive_drag_started(work, &context);
    let payload = (requests[0].open.as_ref().unwrap())().unwrap();
    let (record, backup) = block_drag_handoff_record(&payload);
    fs::write(&payload, b"The app saved an edit").unwrap();

    ended(true);
    workspace.update_archive_drag();

    assert!(
        workspace
            .error
            .as_deref()
            .is_some_and(|error| { error.contains("The temporary copy could not be recorded") })
    );
    assert_eq!(fs::read(&payload).unwrap(), b"The app saved an edit");
    fs::remove_dir(&record).unwrap();
    fs::rename(&backup, &record).unwrap();
}

#[cfg(any(target_os = "macos", windows))]
fn block_drag_handoff_record(
    payload: &std::path::Path,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let record = payload
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("copy.json");
    let backup = record.with_extension("backup");
    fs::rename(&record, &backup).unwrap();
    fs::create_dir(&record).unwrap();
    (record, backup)
}

#[cfg(windows)]
#[test]
fn explorer_published_copy_survives_failure_to_record_the_handoff() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    drag_first_row(&mut workspace, &context);
    let (request, _work) = workspace.prepare_windows_archive_drag(&context).unwrap();
    assert!(request.explorer_copies);
    let copies = (request.open)(true).unwrap();
    let payload = copies.paths()[0].clone();
    let (record, backup) = block_drag_handoff_record(&payload);
    fs::write(&payload, b"The app saved an edit").unwrap();
    let outcome = copies.hand_off_published();
    assert!(outcome.is_err());
    assert_eq!(fs::read(&payload).unwrap(), b"The app saved an edit");
    fs::remove_dir(&record).unwrap();
    fs::rename(&backup, &record).unwrap();
}

#[cfg(windows)]
#[test]
fn stopping_a_published_transfer_does_not_claim_to_have_canceled_the_receiver() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    drag_first_row(&mut workspace, &context);
    let (request, work) = workspace.prepare_windows_archive_drag(&context).unwrap();
    workspace.native_archive_drag_started(work, &context);
    (request.writing)();
    assert!(workspace.stop_archive_drag());
    (request.complete)(Ok(crate::DropOutcome::Published));
    workspace.update_archive_drag();
    assert_eq!(
        workspace.status,
        "The receiving app may still be copying. Check the destination."
    );
    assert!(workspace.error.is_none());
    assert!(!workspace.can_stop_archive_drag());
}

#[cfg(windows)]
#[test]
fn an_app_on_windows_gets_recorded_copies_that_stay_watched_after_closing() {
    let fixture = Fixture::new(b"notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    let asked = script_alerts(&mut workspace, &[]);
    drag_first_row(&mut workspace, &context);
    let (request, work) = workspace.prepare_windows_archive_drag(&context).unwrap();
    workspace.native_archive_drag_started(work, &context);
    let copies = (request.open)(false).unwrap();
    let path = copies.paths()[0].clone();
    assert_eq!(path.file_name().unwrap(), "notes.txt");
    copies.hand_off().unwrap();
    (request.complete)(Ok(crate::DropOutcome::Copied));
    workspace.update_archive_drag();
    assert_eq!(workspace.status, "Gave the dropped items to the app");
    assert_eq!(workspace.temporary.copies().len(), 1);

    workspace.close(&context);
    assert!(path.exists());
    edit_in_app(&mut workspace, &context, &path);
    assert_eq!(
        asked.lock().unwrap()[0].question,
        "Do you want to update “notes.txt” in “fixture.zip”?"
    );
}

#[cfg(windows)]
#[test]
fn archive_drag_rechecks_the_zip_at_release_before_explorer_can_start() {
    let fixture = Fixture::new(b"Notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    drag_first_row(&mut workspace, &context);
    let failure = {
        let (request, work) = workspace.prepare_windows_archive_drag(&context).unwrap();
        workspace.native_archive_drag_started(work, &context);
        fs::write(
            &fixture.path,
            stored_zip_entries(&[(b"Notes.txt", b"new archive contents")]),
        )
        .unwrap();
        let failure = (request.verify)().unwrap_err();
        (request.complete)(Err(failure.clone()));
        failure
    };
    workspace.update_archive_drag();
    assert_eq!(workspace.error.as_deref(), Some(failure.as_str()));
    assert!(workspace.archive_drags.is_empty());
}

#[cfg(windows)]
#[test]
fn archive_drag_releases_unclaimed_explorer_copies_after_the_last_reader() {
    use std::os::windows::fs::OpenOptionsExt;

    let fixture = Fixture::new(b"Notes.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_for(&fixture, &context);
    drag_first_row(&mut workspace, &context);
    let (request, work) = workspace.prepare_windows_archive_drag(&context).unwrap();
    assert!(request.explorer_copies);
    workspace.native_archive_drag_started(work, &context);
    let mut copies = (request.open)(true).unwrap();
    copies.prepare_explorer_handoff().unwrap();
    let payload = copies.paths()[0].clone();
    let private = payload.parent().unwrap().parent().unwrap();
    assert!(private.join("copy.json").is_file());
    let reader = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&payload)
        .unwrap();

    // Explorer reported a performed COPY. The app handoff closure is
    // dropped on a worker while the session and a final reader are live.
    let cleanup = std::thread::spawn(move || drop(copies));
    (request.complete)(Ok(crate::DropOutcome::Copied));
    workspace.update_archive_drag();
    std::thread::sleep(Duration::from_millis(150));
    drop(reader);
    cleanup.join().unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while private.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(
        !private.exists(),
        "an unclaimed copy survives the completed transfer"
    );
    assert!(workspace.temporary.copies().is_empty());
}

#[cfg(windows)]
#[test]
fn archive_drag_keeps_edits_and_the_only_copy_after_explorer_reports_copy() {
    use std::io::Write;
    for edited in [true, false] {
        let fixture = Fixture::new(b"Notes.txt");
        let context = egui::Context::default();
        let mut workspace = workspace_for(&fixture, &context);
        drag_first_row(&mut workspace, &context);
        let (request, _work) = workspace.prepare_windows_archive_drag(&context).unwrap();
        let mut copies = (request.open)(true).unwrap();
        copies.prepare_explorer_handoff().unwrap();
        let path = copies.paths()[0].clone();
        let mut expected = fs::read(&path).unwrap();
        if edited {
            let modified = fs::metadata(&path).unwrap().modified().unwrap();
            expected[0] ^= 1;
            let mut file = fs::OpenOptions::new().write(true).open(&path).unwrap();
            file.write_all(&expected).unwrap();
            file.set_modified(modified).unwrap();
        } else {
            fs::rename(&fixture.path, fixture.directory.join("moved.zip")).unwrap();
        }
        drop(copies);
        assert_eq!(fs::read(path).unwrap(), expected);
    }
}
