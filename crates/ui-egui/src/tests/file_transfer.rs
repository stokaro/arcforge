//! Files to and from other windows and applications through the clipboard
//! (#55).

use std::sync::Mutex;

use super::*;
use crate::file_transfer::{FileClipboard, FileClipboardSupport};

/// Tests that cut or copy run one at a time: the process has one session,
/// and two tests that copy the same rows would name them by the same text.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What a test's clipboard holds, shared by every window of the test as
/// the system clipboard is.
#[derive(Default)]
struct Held {
    files: Option<Vec<PathBuf>>,
    text: Option<String>,
    /// The last write asked clipboard histories to leave it out.
    private: bool,
    file_writes: usize,
}

#[derive(Clone, Default)]
struct TestClipboard(Arc<Mutex<Held>>);

impl TestClipboard {
    fn install(&self, workspace: &mut ArchiveWorkspace) {
        workspace.set_file_clipboard(FileClipboardSupport::Available(Box::new(self.clone())));
    }

    fn set_text(&self, text: &str) {
        let mut held = self.0.lock().unwrap();
        held.text = Some(text.to_owned());
        held.files = None;
    }

    fn set_files(&self, files: Vec<PathBuf>) {
        let mut held = self.0.lock().unwrap();
        held.files = Some(files);
        held.text = None;
    }

    fn files(&self) -> Option<Vec<PathBuf>> {
        self.0.lock().unwrap().files.clone()
    }
}

impl FileClipboard for TestClipboard {
    fn read_files(&mut self) -> Result<Option<Vec<PathBuf>>, ClipboardError> {
        Ok(self.0.lock().unwrap().files.clone())
    }

    fn write_files(&mut self, files: &[PathBuf], private: bool) -> Result<(), ClipboardError> {
        let mut held = self.0.lock().unwrap();
        held.files = Some(files.to_vec());
        held.text = None;
        held.private = private;
        held.file_writes += 1;
        Ok(())
    }

    fn read_text(&mut self) -> Result<Option<String>, ClipboardError> {
        Ok(self.0.lock().unwrap().text.clone())
    }

    fn clear(&mut self) -> Result<(), ClipboardError> {
        let mut held = self.0.lock().unwrap();
        held.files = None;
        held.text = None;
        Ok(())
    }
}

/// One frame of `workspace`, with or without focus.
fn frame(workspace: &mut ArchiveWorkspace, context: &egui::Context, focused: bool) {
    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1050.0, 680.0),
            )),
            focused,
            ..Default::default()
        },
        |ui| workspace.show(ui),
    );
    output.textures_delta.clear();
}

/// The text the window put on the clipboard with Cut or Copy, as the
/// window layer would have.
fn copied_text(workspace: &ArchiveWorkspace) -> String {
    workspace
        .clipboard
        .as_ref()
        .expect("rows were cut or copied")
        .text()
        .to_owned()
}

/// Frames until `done` holds.
fn frames_until(
    workspace: &mut ArchiveWorkspace,
    context: &egui::Context,
    focused: bool,
    mut done: impl FnMut(&ArchiveWorkspace) -> bool,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !done(workspace) {
        frame(workspace, context, focused);
        workspace.poll();
        assert!(std::time::Instant::now() < deadline, "{}", workspace.status);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn select_entry(workspace: &mut ArchiveWorkspace, path: &str) {
    let document = workspace.document.as_ref().unwrap();
    let id = document
        .snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == path)
        .map(|entry| entry.id)
        .expect("the entry exists");
    workspace.selected_entries = BTreeSet::from([id]);
    workspace.selected_folders.clear();
    workspace.selected = Some(id);
}

fn select_folder(workspace: &mut ArchiveWorkspace, path: &str) {
    workspace.selected_entries.clear();
    workspace.selected = None;
    workspace.selected_folders = BTreeSet::from([path.to_owned()]);
}

fn entry_paths(workspace: &ArchiveWorkspace) -> Vec<String> {
    let document = workspace.document.as_ref().unwrap();
    let mut paths: Vec<String> = document
        .snapshot
        .entries
        .iter()
        .filter(|entry| !document.edits.removed.contains(&entry.id))
        .map(|entry| entry.name.display.clone())
        .chain(
            document
                .edits
                .files()
                .added
                .keys()
                .map(|path| path.to_string()),
        )
        .collect();
    paths.sort();
    paths
}

fn second_archive(fixture: &Fixture, name: &str) -> PathBuf {
    let path = fixture.directory.join(name);
    fs::write(&path, stored_zip_entries(&[(b"target.txt", b"target")])).unwrap();
    path
}

#[test]
fn pasting_files_from_a_file_manager_stages_the_plan_of_add() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let clipboard = TestClipboard::default();
    clipboard.install(&mut workspace);
    let file = fixture.directory.join("pasted.txt");
    fs::write(&file, b"pasted").unwrap();
    clipboard.set_files(vec![file.clone()]);
    select_folder(&mut workspace, "Docs/");

    assert!(workspace.can_paste());
    workspace.dispatch_command(WorkspaceCommand::Paste, &context);
    finish_job(&mut workspace);

    let review = workspace
        .add_review
        .as_ref()
        .expect("Paste shows the Add review");
    assert_eq!(review.plan().destination, "Docs");
    assert!(
        review
            .plan()
            .items
            .iter()
            .any(|item| item.path == "Docs/pasted.txt" && item.source.as_deref() == Some(&file))
    );
    let saved = workspace
        .document
        .as_ref()
        .unwrap()
        .properties
        .archive
        .records;
    workspace.answer_add_alert(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    assert!(entry_paths(&workspace).contains(&"Docs/pasted.txt".to_owned()));
    // Archive info counts the staged entry, as its Size does.
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(crate::archive_entries(document), saved + 1);
    assert_eq!(crate::archive_entries(document), document.totals.entries);
}

#[test]
fn pasting_an_archive_in_an_empty_window_opens_it() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let clipboard = TestClipboard::default();
    clipboard.install(&mut workspace);
    clipboard.set_files(vec![fixture.path.clone()]);

    assert!(workspace.can_paste());
    workspace.dispatch_command(WorkspaceCommand::Paste, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.document.as_ref().unwrap().snapshot.path(),
        fixture.path
    );
}

#[test]
fn a_clipboard_request_wakes_the_window_that_cut_the_items() {
    use arcforge_core::archive::temporary::{Ticket, clipboard_key, process_session};

    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut source = moving_workspace(&fixture, &context);
    TestClipboard::default().install(&mut source);
    select_entry(&mut source, "notes.txt");

    let source_viewport = egui::ViewportId::from_hash_of("clipboard source");
    let mut input = egui::RawInput {
        viewport_id: source_viewport,
        ..Default::default()
    };
    input.viewports.insert(source_viewport, Default::default());
    let mut output = context.run_ui(input, |ui| {
        source.dispatch_command(WorkspaceCommand::Cut, ui.ctx());
    });
    output.textures_delta.clear();
    frames_until(&mut source, &context, true, |workspace| {
        workspace.current_transfer_folder().is_some()
    });
    let session = process_session().unwrap();
    let ticket = Ticket::find_by_key(&session, &clipboard_key(&copied_text(&source))).unwrap();

    let (wake, requests) = std::sync::mpsc::channel();
    context.set_repaint_observer(move |info| {
        if std::thread::current().name() == Some("arcforge-transfer") {
            let _ = wake.send(info.viewport_id);
        }
    });
    // The target asks between frames. The source must get the callback
    // even if the root and the active target have nothing left to paint.
    ticket.request().unwrap();
    assert_eq!(
        requests
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap(),
        source_viewport
    );
}

#[test]
fn copy_extracts_nothing_until_the_window_loses_focus() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let clipboard = TestClipboard::default();
    clipboard.install(&mut workspace);
    select_entry(&mut workspace, "Docs/guide.txt");

    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    clipboard.set_text(&copied_text(&workspace));
    frames_until(&mut workspace, &context, true, |workspace| {
        workspace.current_transfer_folder().is_some()
    });
    let folder = workspace.current_transfer_folder().unwrap();
    for _ in 0..5 {
        frame(&mut workspace, &context, true);
    }
    assert!(!folder.join("items").exists(), "nothing is extracted yet");
    assert_eq!(clipboard.files(), None);

    frame(&mut workspace, &context, false);
    finish_job(&mut workspace);
    let files = clipboard.files().expect("the files went on the clipboard");
    // Spelled as file managers spell it, without the verbatim prefix that
    // the session folder has on Windows.
    let expected = folder.join("items").join("Docs").join("guide.txt");
    let expected = arcforge_core::archive::temporary::plain_path(&expected).unwrap_or(expected);
    assert_eq!(files, vec![expected]);
    assert_eq!(fs::read(&files[0]).unwrap(), b"guide");
    assert!(!clipboard.0.lock().unwrap().private);
}

/// The files are made when another app may ask for them, which is no time
/// for a question about macOS metadata (#1108).
#[test]
fn copied_rows_take_the_default_for_macos_metadata_and_say_so() {
    let _serial = serial();
    let member = crate::tests::extraction_sheet::mac_metadata::finder_member();
    for policy in [AppleDoublePolicy::Ask, AppleDoublePolicy::default()] {
        let fixture = Fixture::new(b"unused.txt");
        fs::write(
            &fixture.path,
            stored_zip_entries(&[(b"Docs/a.txt", b"alpha"), (b"Docs/._a.txt", &member)]),
        )
        .unwrap();
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        workspace.apple_double_policy = policy;
        let clipboard = TestClipboard::default();
        clipboard.install(&mut workspace);
        select_folder(&mut workspace, "Docs/");
        workspace.dispatch_command(WorkspaceCommand::Copy, &context);
        clipboard.set_text(&copied_text(&workspace));
        frames_until(&mut workspace, &context, true, |workspace| {
            workspace.current_transfer_folder().is_some()
        });
        frame(&mut workspace, &context, false);
        finish_job(&mut workspace);
        let files = clipboard.files().expect("the files went on the clipboard");
        assert!(files[0].join("a.txt").is_file());
        assert!(!files[0].join("._a.txt").exists());
        assert_eq!(
            workspace.status == crate::tests::extraction_sheet::mac_metadata::could_not_ask(),
            policy == AppleDoublePolicy::Ask,
            "{}",
            workspace.status
        );
    }
}

/// Without the damaged file the others would look like the whole selection.
#[test]
fn copied_rows_with_a_damaged_file_stay_off_the_clipboard_and_it_is_named() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut bytes = stored_zip_entries(&[
        (b"Docs/good.txt", b"good"),
        (b"Docs/guide.txt", b"guide"),
        (b"Docs/last.txt", b"last"),
    ]);
    let stored = b"Docs/guide.txtguide";
    let at = bytes
        .windows(stored.len())
        .position(|window| window == stored)
        .unwrap();
    bytes[at + stored.len() - 1] ^= 1;
    fs::write(&fixture.path, bytes).unwrap();
    let mut workspace = opened_workspace(&fixture, &context);
    let clipboard = TestClipboard::default();
    clipboard.install(&mut workspace);
    frame(&mut workspace, &context, true);
    select_folder(&mut workspace, "Docs");
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    clipboard.set_text(&copied_text(&workspace));
    frames_until(&mut workspace, &context, false, |workspace| {
        workspace.status.contains("cannot paste")
    });
    assert_eq!(clipboard.files(), None);
    let status = &workspace.status;
    assert!(status.contains("“Docs/guide.txt” is damaged: "), "{status}");
}

fn tar_header(name: &[u8], typeflag: u8, size: usize) -> [u8; 512] {
    let mut header = [0_u8; 512];
    for (at, field) in [
        (0, name),
        (100, b"0000644\0"),
        (124, format!("{size:011o}\0").as_bytes()),
        (136, b"00000000000\0"),
        (148, b"        "),
        (156, &[typeflag]),
        (257, b"ustar\x0000"),
    ] {
        header[at..at + field.len()].copy_from_slice(field);
    }
    let sum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    header
}

/// Nothing beside the pasted files would say that one is missing, and a cut
/// would take it out of the archive.
#[test]
fn copied_rows_that_would_lack_an_item_stay_off_the_clipboard_and_it_is_named() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let path = fixture.directory.join("pipe.tar");
    let mut data = [0_u8; 512];
    data[..4].copy_from_slice(b"good");
    let members = [
        &tar_header(b"Docs/good.txt", b'0', 4)[..],
        &data,
        &tar_header(b"Docs/pipe", b'6', 0),
        &[0; 1024],
    ];
    fs::write(&path, members.concat()).unwrap();
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(path, &context);
    finish_job(&mut workspace);
    let clipboard = TestClipboard::default();
    clipboard.install(&mut workspace);
    for command in [WorkspaceCommand::Copy, WorkspaceCommand::Cut] {
        frame(&mut workspace, &context, true);
        select_folder(&mut workspace, "Docs");
        workspace.status.clear();
        workspace.dispatch_command(command, &context);
        clipboard.set_text(&copied_text(&workspace));
        frames_until(&mut workspace, &context, false, |workspace| {
            workspace.status.contains("cannot paste")
        });
        assert_eq!(clipboard.files(), None);
        let status = &workspace.status;
        assert!(
            status.contains("“Docs/pipe” would be missing: devices and FIFOs are not created"),
            "{status}"
        );
    }
}

/// A folder of an archive that is cut off can have had more files. A file
/// that the user chose by itself is whole.
#[test]
fn a_folder_of_a_cut_archive_stays_off_the_clipboard_and_a_whole_file_does_not() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let path = fixture.directory.join("cut.tar");
    let header = tar_header(b"Docs/good.txt", b'0', 4);
    let mut data = [0_u8; 512];
    data[..4].copy_from_slice(b"good");
    fs::write(&path, [&header[..], &data, &header[..200]].concat()).unwrap();

    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    workspace.open(path, &context);
    finish_job(&mut workspace);
    let clipboard = TestClipboard::default();
    clipboard.install(&mut workspace);
    frame(&mut workspace, &context, true);
    select_folder(&mut workspace, "Docs");
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    clipboard.set_text(&copied_text(&workspace));
    frames_until(&mut workspace, &context, false, |workspace| {
        workspace.status.contains("cannot paste")
    });
    assert_eq!(clipboard.files(), None);
    let status = &workspace.status;
    assert!(
        status.contains("files may be missing. Use Extract"),
        "{status}"
    );

    // The files are extracted when the window loses the focus.
    frame(&mut workspace, &context, true);
    select_entry(&mut workspace, "Docs/good.txt");
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    clipboard.set_text(&copied_text(&workspace));
    frames_until(&mut workspace, &context, false, |_| {
        clipboard.files().is_some()
    });
    assert_eq!(fs::read(&clipboard.files().unwrap()[0]).unwrap(), b"good");
}

#[test]
fn paste_within_the_same_archive_extracts_nothing() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let clipboard = TestClipboard::default();
    clipboard.install(&mut workspace);
    select_entry(&mut workspace, "notes.txt");
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    clipboard.set_text(&copied_text(&workspace));
    frames_until(&mut workspace, &context, true, |workspace| {
        workspace.current_transfer_folder().is_some()
    });
    let folder = workspace.current_transfer_folder().unwrap();

    select_folder(&mut workspace, "Archive/");
    workspace.dispatch_command(WorkspaceCommand::Paste, &context);
    finish_job(&mut workspace);
    let copied: Vec<String> = workspace
        .document
        .as_ref()
        .unwrap()
        .edits
        .files()
        .copied
        .keys()
        .map(|path| path.to_string())
        .collect();
    assert_eq!(copied, ["Archive/notes.txt"]);
    assert!(!folder.join("items").exists());
}

#[test]
fn a_file_clipboard_paste_of_the_windows_own_files_copies_within_the_archive() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let clipboard = TestClipboard::default();
    clipboard.install(&mut workspace);
    select_entry(&mut workspace, "notes.txt");
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    clipboard.set_text(&copied_text(&workspace));
    frames_until(&mut workspace, &context, true, |workspace| {
        workspace.current_transfer_folder().is_some()
    });
    frame(&mut workspace, &context, false);
    finish_job(&mut workspace);
    assert!(clipboard.files().is_some());

    select_folder(&mut workspace, "Archive/");
    workspace.dispatch_command(WorkspaceCommand::Paste, &context);
    finish_job(&mut workspace);
    assert!(
        workspace.add_review.is_none(),
        "no Add of its own extracted files"
    );
    assert!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .edits
            .files()
            .copied
            .contains_key("Archive/notes.txt")
    );
}

/// Run frames of `source` until `target`'s window job ends: the target
/// waits for the source to prepare the rows.
fn paste_from(
    source: &mut ArchiveWorkspace,
    target: &mut ArchiveWorkspace,
    context: &egui::Context,
    other: &egui::Context,
) {
    target.dispatch_command(WorkspaceCommand::Paste, other);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while target.current.is_some() {
        frame(source, context, false);
        source.poll();
        target.poll();
        assert!(std::time::Instant::now() < deadline, "{}", target.status);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn another_window_pastes_copied_rows_after_asking_for_them() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut source = moving_workspace(&fixture, &context);
    let clipboard = TestClipboard::default();
    clipboard.install(&mut source);
    select_folder(&mut source, "Docs/");
    source.dispatch_command(WorkspaceCommand::Copy, &context);
    clipboard.set_text(&copied_text(&source));
    frames_until(&mut source, &context, true, |workspace| {
        workspace.current_transfer_folder().is_some()
    });

    let other = egui::Context::default();
    let mut target = ArchiveWorkspace::default();
    target.open(second_archive(&fixture, "target.zip"), &other);
    finish_job(&mut target);
    clipboard.install(&mut target);
    // The other window cannot read the source's files yet: the clipboard
    // holds only the text that names the rows.
    paste_from(&mut source, &mut target, &context, &other);

    let review = target.add_review.as_ref().expect("the rows are planned");
    let session = arcforge_core::archive::temporary::process_session().unwrap();
    let sources: Vec<&PathBuf> = review
        .plan()
        .items
        .iter()
        .filter_map(|item| item.source.as_ref())
        .collect();
    assert!(!sources.is_empty());
    for path in sources {
        assert!(path.starts_with(session.path()), "{path:?}");
    }
    assert!(
        review
            .plan()
            .items
            .iter()
            .any(|item| item.path == "Docs/Images/logo.png")
    );
    target.answer_add_alert(NativeAlertAnswer::Action(0), &other);
    finish_job(&mut target);
    // The source going away leaves the staged items readable.
    drop(source);
    target.dispatch_command(WorkspaceCommand::Save, &other);
    finish_job(&mut target);
    assert!(target.error.is_none(), "{:?}", target.error);
    assert!(entry_paths(&target).contains(&"Docs/guide.txt".to_owned()));
}

#[test]
fn a_cut_moves_rows_only_after_the_other_window_saved_them() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut source = moving_workspace(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();
    let clipboard = TestClipboard::default();
    clipboard.install(&mut source);
    select_folder(&mut source, "Docs/");
    source.dispatch_command(WorkspaceCommand::Cut, &context);
    assert!(
        source.status.contains("Other apps receive copies."),
        "{}",
        source.status
    );
    clipboard.set_text(&copied_text(&source));
    frames_until(&mut source, &context, true, |workspace| {
        workspace.current_transfer_folder().is_some()
    });

    let other = egui::Context::default();
    let mut target = ArchiveWorkspace::default();
    let target_path = second_archive(&fixture, "target.zip");
    target.open(target_path.clone(), &other);
    finish_job(&mut target);
    clipboard.install(&mut target);
    paste_from(&mut source, &mut target, &context, &other);
    target.answer_add_alert(NativeAlertAnswer::Action(0), &other);
    finish_job(&mut target);

    // Staged in the target is not saved: the source keeps its rows.
    for _ in 0..20 {
        frame(&mut source, &context, true);
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert!(
        !source.has_staged_edits(),
        "{} / {:?}",
        source.status,
        entry_paths(&source)
    );

    target.dispatch_command(WorkspaceCommand::Save, &other);
    finish_job(&mut target);
    assert!(target.error.is_none(), "{:?}", target.error);
    #[cfg(target_os = "macos")]
    assert!(
        target
            .status
            .contains("before saving it to remove the originals"),
        "{}",
        target.status
    );
    #[cfg(not(target_os = "macos"))]
    assert!(
        target.status.contains("removes the moved items"),
        "{}",
        target.status
    );

    frames_until(
        &mut source,
        &context,
        true,
        ArchiveWorkspace::has_staged_edits,
    );
    finish_job(&mut source);
    assert_eq!(
        entry_paths(&source),
        ["Archive/old.txt", "notes.txt"],
        "{}",
        source.status
    );
    assert!(
        source.status.starts_with("Moved 2 items to “target.zip”."),
        "{}",
        source.status
    );
    // Removal is a staged edit: the file changes only when it is saved.
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert!(source.clipboard.is_none());
}

#[test]
fn a_cut_whose_target_kept_some_rows_removes_only_the_saved_ones() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut source = moving_workspace(&fixture, &context);
    let document = source.document.clone().unwrap();
    let keys = vec![RowKey::Folder("Docs/".into())];
    let saved = BTreeSet::from(["Docs/guide.txt".to_owned()]);
    let moved = crate::file_transfer::moved_entries_for_test(&document, &keys, &saved);
    let names: Vec<String> = moved
        .iter()
        .map(|id| document.entry(*id).unwrap().name.display.clone())
        .collect();
    assert_eq!(names, ["Docs/guide.txt"]);
    source.selected_entries.clear();
}

#[cfg(target_os = "macos")]
#[test]
fn a_cut_reports_the_saved_copy_and_removes_the_group_in_one_undo_step() {
    save_pasted_folder(false);
}

#[cfg(target_os = "macos")]
#[test]
fn an_edited_recipient_copy_cannot_replace_the_original_after_a_cut() {
    save_pasted_folder(true);
}

#[cfg(target_os = "macos")]
fn save_pasted_folder(alter_copy: bool) {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut source = moving_workspace(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();
    let before = entry_paths(&source);
    let clipboard = TestClipboard::default();
    clipboard.install(&mut source);
    select_folder(&mut source, "Docs/");
    source.dispatch_command(WorkspaceCommand::Cut, &context);
    clipboard.set_text(&copied_text(&source));
    frames_until(&mut source, &context, true, |workspace| {
        workspace.current_transfer_folder().is_some()
    });

    let other = egui::Context::default();
    let mut target = ArchiveWorkspace::default();
    let target_path = second_archive(&fixture, "target.zip");
    let original_target = fs::read(&target_path).unwrap();
    target.open(target_path.clone(), &other);
    finish_job(&mut target);
    clipboard.install(&mut target);
    paste_from(&mut source, &mut target, &context, &other);
    target.answer_add_alert(NativeAlertAnswer::Action(0), &other);
    finish_job(&mut target);
    assert!(target.has_staged_edits());
    assert_eq!(entry_paths(&source), before);
    assert!(!source.has_staged_edits());

    let saved = fixture.directory.join("Revised.zip");
    if alter_copy {
        let document = target.document.as_ref().unwrap();
        let files = document.edits.files();
        let input = files
            .added
            .values()
            .find(|input| input.source.ends_with("guide.txt"))
            .unwrap();
        let modified = fs::metadata(&input.source).unwrap().modified().unwrap();
        fs::write(&input.source, b"other").unwrap();
        fs::File::options()
            .write(true)
            .open(&input.source)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        target.start_save_as(saved.clone(), &other);
        finish_job(&mut target);
        assert!(!saved.exists(), "Save published a changed private copy");
        assert!(target.has_staged_edits());
        assert_eq!(fs::read(&fixture.path).unwrap(), original);
        assert_eq!(fs::read(&target_path).unwrap(), original_target);
        assert_eq!(entry_paths(&source), before);
        return;
    }
    target.start_save_as(saved.clone(), &other);
    finish_job(&mut target);
    assert!(target.error.is_none(), "{:?}", target.error);
    assert_eq!(target.document.as_ref().unwrap().snapshot.path(), saved);
    assert_eq!(fs::read(&target_path).unwrap(), original_target);
    frames_until(
        &mut source,
        &context,
        true,
        ArchiveWorkspace::has_staged_edits,
    );
    finish_job(&mut source);
    assert_eq!(entry_paths(&source), ["Archive/old.txt", "notes.txt"]);
    assert!(
        source.status.starts_with("Moved 2 items to “Revised.zip”."),
        "{}",
        source.status
    );
    source.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut source);
    assert_eq!(entry_paths(&source), before);
    assert!(!source.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn the_clipboard_names_selected_folders_and_not_what_they_hold() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let workspace = moving_workspace(&fixture, &context);
    let document = workspace.document.clone().unwrap();
    let guide = document
        .snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == "Docs/guide.txt")
        .unwrap()
        .id;
    let keys = vec![RowKey::Folder("Docs/".into()), RowKey::Entry(guide)];
    assert_eq!(
        crate::file_transfer::top_items_for_test(&document, &keys),
        ["Docs"]
    );
}

/// Quitting empties the clipboard of the prepared files and ends the
/// session only once their folder is gone: a session folder left behind is
/// offered for deletion at the next start, as if ArcForge had crashed.
#[test]
fn quitting_takes_the_prepared_files_off_the_clipboard_and_removes_them_first() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let clipboard = TestClipboard::default();
    clipboard.install(&mut workspace);
    select_entry(&mut workspace, "notes.txt");
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    clipboard.set_text(&copied_text(&workspace));
    frames_until(&mut workspace, &context, true, |workspace| {
        workspace.current_transfer_folder().is_some()
    });
    let folder = workspace.current_transfer_folder().unwrap();
    frame(&mut workspace, &context, false);
    finish_job(&mut workspace);
    assert!(clipboard.files().is_some());

    assert!(workspace.hold_window_close());
    assert_eq!(clipboard.files(), None);
    // A Copy while it waits would make a folder that outlives the session.
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    assert!(!workspace.has_transfer());
    // So would a Paste of another window's rows, which takes them into a
    // folder of the session; files from a file manager are refused alike.
    let file = fixture.directory.join("pasted.txt");
    fs::write(&file, b"pasted").unwrap();
    clipboard.set_files(vec![file]);
    assert!(!workspace.can_paste());
    workspace.dispatch_command(WorkspaceCommand::Paste, &context);
    assert!(workspace.current.is_none());
    assert!(workspace.add_review.is_none());
    // Far below the limit for a folder something else still holds.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while workspace.hold_window_close() {
        assert!(std::time::Instant::now() < deadline, "quitting did not end");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(workspace.temporary.exit_done());
    assert!(!folder.exists(), "the session ended before the folder went");
}

#[test]
fn a_window_without_a_file_clipboard_still_hands_rows_to_other_windows() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.set_file_clipboard(FileClipboardSupport::Missing(
        "this Wayland session has no X server",
    ));
    select_entry(&mut workspace, "notes.txt");
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    assert!(
        workspace
            .status
            .ends_with("Other apps cannot get them: this Wayland session has no X server."),
        "{}",
        workspace.status
    );
}

#[test]
fn copy_is_available_in_an_archive_that_cannot_be_changed() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let clipboard = TestClipboard::default();
    clipboard.install(&mut workspace);
    select_entry(&mut workspace, "notes.txt");
    // Staged edits keep rows within the archive: they are not on disk.
    workspace.edit(EditAction::Comment("changed".into()), &context);
    finish_job(&mut workspace);
    select_entry(&mut workspace, "notes.txt");
    assert!(!workspace.can_hand_out());
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    assert!(
        workspace
            .status
            .ends_with("Save the archive to paste them in other apps."),
        "{}",
        workspace.status
    );
    assert!(workspace.current_transfer_folder().is_none());
}

/// ArcForge Unpacker does not change archives, and Copy and Paste of
/// rows are not in it (docs/unpacker.md): Copy hands nothing to other
/// windows or apps, and Paste of files plans no Add and says nothing.
#[test]
fn an_edition_without_editing_hands_out_and_takes_in_nothing() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    drop(moving_workspace(&fixture, &context));
    let mut workspace = ArchiveWorkspace {
        edition: arcforge_core::BuildVariant::UnpackerFree.into(),
        ..ArchiveWorkspace::default()
    };
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    let clipboard = TestClipboard::default();
    clipboard.install(&mut workspace);
    select_entry(&mut workspace, "notes.txt");

    assert!(!workspace.can_hand_out());
    assert!(!workspace.can_copy_selection());
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    assert!(workspace.clipboard.is_none());
    assert!(workspace.current_transfer_folder().is_none());

    let file = fixture.directory.join("pasted.txt");
    fs::write(&file, b"pasted").unwrap();
    clipboard.set_files(vec![file]);
    let status = workspace.status.clone();
    assert!(!workspace.can_paste());
    workspace.dispatch_command(WorkspaceCommand::Paste, &context);
    finish_job(&mut workspace);
    assert!(workspace.add_review.is_none());
    assert_eq!(workspace.status, status);
}

/// A window that eframe does not draw, because it is minimized or covered,
/// still hands its rows to the window that pastes them.
#[test]
fn a_hidden_window_still_hands_its_rows_to_another_window() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut source = moving_workspace(&fixture, &context);
    let clipboard = TestClipboard::default();
    clipboard.install(&mut source);
    select_entry(&mut source, "Docs/guide.txt");
    source.dispatch_command(WorkspaceCommand::Copy, &context);
    clipboard.set_text(&copied_text(&source));
    frames_until(&mut source, &context, true, |workspace| {
        workspace.current_transfer_folder().is_some()
    });

    let other = egui::Context::default();
    let mut target = ArchiveWorkspace::default();
    target.open(second_archive(&fixture, "target.zip"), &other);
    finish_job(&mut target);
    clipboard.install(&mut target);
    target.dispatch_command(WorkspaceCommand::Paste, &other);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while target.current.is_some() {
        // Only the pass that eframe runs for a hidden window.
        source.poll_background(&context);
        target.poll();
        assert!(std::time::Instant::now() < deadline, "{}", target.status);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let review = target.add_review.as_ref().expect("the rows are planned");
    assert!(
        review
            .plan()
            .items
            .iter()
            .any(|item| item.path == "guide.txt"),
        "{}",
        target.status
    );
}

/// Losing focus right after Copy, before the transfer's folder exists,
/// still prepares the files.
#[test]
fn losing_focus_right_after_copy_still_prepares_the_files() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let clipboard = TestClipboard::default();
    clipboard.install(&mut workspace);
    frame(&mut workspace, &context, true);
    select_entry(&mut workspace, "Docs/guide.txt");
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    clipboard.set_text(&copied_text(&workspace));
    frame(&mut workspace, &context, false);
    frames_until(&mut workspace, &context, false, |_| {
        clipboard.files().is_some()
    });
    let files = clipboard.files().unwrap();
    assert_eq!(fs::read(&files[0]).unwrap(), b"guide");
}

/// Rows of an archive whose names are encrypted go to other ArcForge
/// windows only: losing focus extracts nothing, and no path, which would
/// carry the names, reaches the clipboard.
#[test]
fn rows_of_an_archive_with_encrypted_names_stay_off_the_clipboard() {
    let _serial = serial();
    let fixture = super::passwords::rar_copy("rar50/header_encrypted.rar", "locked.rar");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let _asked = super::passwords::prompt_answers(&mut workspace, &[Some("password")]);
    workspace.open(fixture.path.clone(), &context);
    finish_job(&mut workspace);
    super::passwords::settle(&mut workspace, &context);
    let clipboard = TestClipboard::default();
    clipboard.install(&mut workspace);
    let document = workspace.document.as_ref().expect("the archive opened");
    assert!(document.snapshot.names_encrypted());
    let entry = document
        .snapshot
        .entries
        .iter()
        .find(|entry| !entry.is_directory)
        .expect("a file")
        .name
        .display
        .clone();
    frame(&mut workspace, &context, true);
    select_entry(&mut workspace, &entry);
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    let text = copied_text(&workspace);
    assert_eq!(text, "1 item from “locked.rar”");
    assert!(
        workspace.status.ends_with(
            "Only other ArcForge windows can paste them, because their names are encrypted."
        ),
        "{}",
        workspace.status
    );
    clipboard.set_text(&text);
    frames_until(&mut workspace, &context, true, |workspace| {
        workspace.current_transfer_folder().is_some()
    });
    let folder = workspace.current_transfer_folder().unwrap();
    for _ in 0..10 {
        frame(&mut workspace, &context, false);
        workspace.poll();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(workspace.current.is_none() && !workspace.operations.busy());
    assert!(!folder.join("items").exists(), "nothing was extracted");
    assert_eq!(clipboard.files(), None);
}

/// Edits staged in the source after a cut could be inside a moved folder:
/// the moved rows stay, and the status line says why.
#[test]
fn a_cut_keeps_its_rows_when_the_source_has_unsaved_edits() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut source = moving_workspace(&fixture, &context);
    let clipboard = TestClipboard::default();
    clipboard.install(&mut source);
    select_folder(&mut source, "Docs/");
    source.dispatch_command(WorkspaceCommand::Cut, &context);
    clipboard.set_text(&copied_text(&source));
    frames_until(&mut source, &context, true, |workspace| {
        workspace.current_transfer_folder().is_some()
    });

    let other = egui::Context::default();
    let mut target = ArchiveWorkspace::default();
    target.open(second_archive(&fixture, "target.zip"), &other);
    finish_job(&mut target);
    clipboard.install(&mut target);
    paste_from(&mut source, &mut target, &context, &other);
    target.answer_add_alert(NativeAlertAnswer::Action(0), &other);
    finish_job(&mut target);

    source.edit(EditAction::Comment("changed".into()), &context);
    finish_job(&mut source);
    let staged = entry_paths(&source);
    target.dispatch_command(WorkspaceCommand::Save, &other);
    finish_job(&mut target);
    assert!(target.error.is_none(), "{:?}", target.error);

    frames_until(&mut source, &context, true, |workspace| {
        workspace.status.contains("They stay here too")
    });
    assert!(
        source.status.starts_with("Moved 2 items to “target.zip”."),
        "{}",
        source.status
    );
    assert_eq!(entry_paths(&source), staged);
    assert!(source.clipboard.is_none());
}

#[test]
fn pasting_several_files_in_an_empty_window_says_why_nothing_opens() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    let mut workspace = ArchiveWorkspace::default();
    let clipboard = TestClipboard::default();
    clipboard.install(&mut workspace);
    let other = fixture.directory.join("other.zip");
    fs::copy(&fixture.path, &other).unwrap();
    clipboard.set_files(vec![fixture.path.clone(), other]);

    workspace.dispatch_command(WorkspaceCommand::Paste, &context);
    assert!(workspace.document.is_none());
    assert_eq!(
        workspace.status,
        "Paste opens one archive; the clipboard holds 2 files. Open them one at a time."
    );
    clipboard.set_text("just text");
    workspace.dispatch_command(WorkspaceCommand::Paste, &context);
    assert_eq!(workspace.status, "The clipboard holds no archive to open.");
}

#[test]
fn pasting_another_windows_cut_into_a_child_offers_to_copy_the_items() {
    let _serial = serial();
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut source = moving_workspace(&fixture, &context);
    let clipboard = TestClipboard::default();
    clipboard.install(&mut source);
    select_entry(&mut source, "Docs/guide.txt");
    source.dispatch_command(WorkspaceCommand::Cut, &context);
    clipboard.set_text(&copied_text(&source));
    frames_until(&mut source, &context, true, |workspace| {
        workspace.current_transfer_folder().is_some()
    });

    let other = egui::Context::default();
    let mut target = ArchiveWorkspace::default();
    let target_path = fixture.directory.join("target.zip");
    let saved_child = fixture.directory.join("inner edited.zip");
    let inner = stored_zip_entries(&[(b"target.txt", b"target")]);
    fs::write(&target_path, stored_zip_entries(&[(b"inner.zip", &inner)])).unwrap();
    target.open(target_path, &other);
    finish_job(&mut target);
    select_entry(&mut target, "inner.zip");
    target.dispatch_command(WorkspaceCommand::OpenSelectedFolder, &other);
    finish_job(&mut target);
    assert_eq!(target.levels.depth(), 1);
    clipboard.install(&mut target);
    paste_from(&mut source, &mut target, &context, &other);
    let alert = target
        .add_review
        .as_ref()
        .unwrap()
        .native_alert(target.appearance, false);
    assert!(
        alert
            .detail
            .contains("will be copied here and kept in the source archive")
    );
    target.answer_add_alert(NativeAlertAnswer::Action(0), &other);
    finish_job(&mut target);

    target.start_save_as(saved_child, &other);
    finish_job(&mut target);
    assert_eq!(target.levels.depth(), 0, "{:?}", target.error);
    target.dispatch_command(WorkspaceCommand::Save, &other);
    finish_job(&mut target);
    assert!(target.error.is_none(), "{:?}", target.error);
    select_entry(&mut target, "inner.zip");
    target.dispatch_command(WorkspaceCommand::OpenSelectedFolder, &other);
    finish_job(&mut target);
    assert!(entry_paths(&target).contains(&"guide.txt".to_owned()));
    frame(&mut source, &context, true);
    finish_job(&mut source);
    assert!(!source.has_staged_edits(), "{}", source.status);
    assert!(entry_paths(&source).contains(&"Docs/guide.txt".to_owned()));
}
