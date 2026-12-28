//! Collect Mode: a window without an archive gathers the files copied in
//! other applications for one new archive (#103).

use std::sync::Mutex;

use super::*;
use crate::WorkspaceCommand as C;
use crate::file_transfer::{FileClipboard, FileClipboardSupport};
use crate::new_archive::tests::UsesPages;

/// A clipboard that holds files, and fails the test if the window reads
/// its text: Collect Mode must never see a copied password.
#[derive(Clone, Default)]
struct Clipboard(Arc<Mutex<Option<Vec<PathBuf>>>>);

impl Clipboard {
    fn copy(&self, files: &[&std::path::Path]) {
        *self.0.lock().unwrap() = Some(files.iter().map(|path| path.to_path_buf()).collect());
    }
}

impl FileClipboard for Clipboard {
    fn read_files(&mut self) -> Result<Option<Vec<PathBuf>>, ClipboardError> {
        Ok(self.0.lock().unwrap().clone())
    }

    fn write_files(&mut self, _: &[PathBuf], _: bool) -> Result<(), ClipboardError> {
        panic!("Collect Mode writes nothing to the clipboard")
    }

    fn read_text(&mut self) -> Result<Option<String>, ClipboardError> {
        panic!("Collect Mode reads no text")
    }

    fn clear(&mut self) -> Result<(), ClipboardError> {
        panic!("Collect Mode leaves the clipboard as it is")
    }
}

struct Stage {
    workspace: ArchiveWorkspace,
    context: egui::Context,
    clipboard: Clipboard,
    folder: tempfile::TempDir,
}

impl Stage {
    fn new() -> Self {
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace {
            repaint: Some(context.clone()),
            ..Default::default()
        };
        let clipboard = Clipboard::default();
        workspace.set_file_clipboard(FileClipboardSupport::Available(Box::new(clipboard.clone())));
        Self {
            workspace,
            context,
            clipboard,
            folder: tempfile::tempdir().unwrap(),
        }
    }

    fn file(&self, folder: &str, name: &str) -> PathBuf {
        let folder = self.folder.path().join(folder);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        fs::write(&path, format!("{name}\n")).unwrap();
        path
    }

    /// The window looks at the clipboard now, as it does once a second.
    fn look(&mut self) {
        self.workspace.collect_look_now();
        self.workspace.service_collect(&self.context);
    }

    fn collected(&self) -> Vec<PathBuf> {
        self.workspace
            .collection
            .as_ref()
            .expect("Collect Mode is on")
            .items()
            .to_vec()
    }
}

impl UsesPages for Stage {
    fn workspace(&self) -> &ArchiveWorkspace {
        &self.workspace
    }

    fn workspace_mut(&mut self) -> &mut ArchiveWorkspace {
        &mut self.workspace
    }

    fn context(&self) -> egui::Context {
        self.context.clone()
    }
}

#[test]
fn collect_mode_gathers_what_is_copied_after_it_starts_once_each() {
    let mut stage = Stage::new();
    let before = stage.file("Earlier", "before.txt");
    stage.clipboard.copy(&[&before]);
    assert!(stage.workspace.can_toggle_collect());
    stage
        .workspace
        .dispatch_command(C::ToggleCollectMode, &stage.context);
    assert!(stage.workspace.toolbar_state().collecting);
    stage.look();
    assert!(
        stage.collected().is_empty(),
        "copied before the mode started"
    );

    let report = stage.file("Reports", "report.pdf");
    let photo = stage.file("Photos", "photo.jpg");
    stage.clipboard.copy(&[&report, &photo]);
    stage.look();
    stage.look();
    let notes = stage.file("Notes", "notes.txt");
    stage.clipboard.copy(&[&photo, &notes]);
    stage.look();
    assert_eq!(
        stage.collected(),
        [report.clone(), photo.clone(), notes.clone()]
    );
    assert_eq!(
        stage.workspace.toolbar_state().subtitle,
        "Collecting copied files: 3 items"
    );

    // Copying the same files again adds nothing; copying them after they
    // were removed adds them back.
    stage
        .workspace
        .collection
        .as_mut()
        .unwrap()
        .select(0, false);
    assert!(stage.workspace.toolbar_state().can_delete);
    stage
        .workspace
        .dispatch_command(C::DeleteSelected, &stage.context);
    assert_eq!(stage.collected(), [photo.clone(), notes.clone()]);
    assert!(report.exists(), "the file stays where it is");
    stage.clipboard.copy(&[&report]);
    stage.look();
    assert_eq!(stage.collected(), [photo, notes, report]);

    stage
        .workspace
        .dispatch_command(C::ClearCollection, &stage.context);
    assert!(stage.collected().is_empty());
    assert!(stage.workspace.collecting(), "Clear keeps the mode on");

    stage
        .workspace
        .dispatch_command(C::ToggleCollectMode, &stage.context);
    assert!(!stage.workspace.collecting());
    assert!(!stage.workspace.toolbar_state().collecting);
}

#[test]
fn files_dropped_on_a_collecting_window_join_the_collection() {
    let mut stage = Stage::new();
    stage
        .workspace
        .dispatch_command(C::ToggleCollectMode, &stage.context);
    let fixture = Fixture::new(b"guide.txt");
    super::disk_drop::drop_from_disk(&mut stage.workspace, &stage.context, [fixture.path.clone()]);
    assert!(
        stage.workspace.document.is_none(),
        "the archive did not open"
    );
    assert_eq!(stage.collected(), std::slice::from_ref(&fixture.path));
}

#[test]
fn collect_mode_needs_a_window_without_an_archive_and_an_edition_with_presets() {
    let mut stage = Stage::new();
    stage.workspace.edition = arcforge_core::BuildVariant::Free.into();
    assert!(!stage.workspace.can_toggle_collect());
    stage
        .workspace
        .dispatch_command(C::ToggleCollectMode, &stage.context);
    assert!(!stage.workspace.collecting());

    let mut stage = Stage::new();
    let fixture = Fixture::new(b"guide.txt");
    stage.workspace.document = Some(fixture.document());
    assert!(!stage.workspace.can_toggle_collect());
    assert!(stage.workspace.collect_unavailable().is_some());

    let mut without = ArchiveWorkspace::default();
    without.set_file_clipboard(FileClipboardSupport::Missing("no clipboard here"));
    assert!(!without.can_toggle_collect());
    assert_eq!(
        without.collect_unavailable().as_deref(),
        Some("Collect Mode cannot read the clipboard: no clipboard here.")
    );
}

#[test]
fn the_collection_becomes_one_new_archive_and_the_mode_ends() {
    let mut stage = Stage::new();
    stage
        .workspace
        .dispatch_command(C::ToggleCollectMode, &stage.context);
    let report = stage.file("Reports", "report.txt");
    let notes = stage.file("Notes", "notes.txt");
    let gone = stage.file("Notes", "gone.txt");
    stage.clipboard.copy(&[&report, &notes, &gone]);
    stage.look();
    fs::remove_file(&gone).unwrap();

    stage
        .workspace
        .dispatch_command(C::NewArchiveFromCollection, &stage.context);
    assert!(
        stage.workspace.status.contains("1 item left out"),
        "{}",
        stage.workspace.status
    );
    stage.settle();
    assert!(stage.workspace.collecting(), "nothing is written yet");
    stage
        .workspace
        .creation_folder_picked(Some(stage.folder.path().to_path_buf()));
    stage.create();
    assert!(
        stage.workspace.error.is_none(),
        "{:?}",
        stage.workspace.error
    );
    let names: Vec<_> = stage
        .workspace
        .document
        .as_ref()
        .expect("the new archive opened")
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.clone())
        .collect();
    assert_eq!(names, ["notes.txt", "report.txt"]);
    assert!(!stage.workspace.collecting(), "the archive ends the mode");
    assert!(report.exists() && notes.exists());
}

#[cfg(feature = "native-capture")]
#[test]
fn the_capture_shows_the_window_of_the_collection() {
    use crate::native_capture::{ReadyScene, Scene};

    let mut stage = Stage::new();
    stage
        .workspace
        .dispatch_command(C::ToggleCollectMode, &stage.context);
    let report = stage.file("Reports", "report.txt");
    stage.clipboard.copy(&[&report]);
    stage.look();
    let copy = stage.folder.path().join("copy.zip");
    // A capture waits for the places of Files.
    rar_capture::files_sidebar(&mut stage.workspace, &stage.context);
    // The session's order: a frame, then what the scene needs.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let mut frame = 0;
    let ready = loop {
        native_workspace_frame(
            &stage.context,
            &mut stage.workspace,
            egui::vec2(1280.0, 800.0),
            frame,
            Vec::new(),
        );
        frame += 1;
        stage
            .workspace
            .service_native_picker(&NoNativeParent, &stage.context);
        let prepared = stage.workspace.prepare_native_capture(
            Scene::ArchiveFromCollection,
            &stage.context,
            &copy,
        );
        if let Some(ReadyScene::Collect(ready)) = prepared.unwrap() {
            break ready;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "{}",
            stage.workspace.capture_wait_state()
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    let page = ready.assistant.expect("the page on screen");
    assert_eq!((page.step.as_str(), page.can_finish), ("Files", true));
}

#[test]
fn a_canceled_new_archive_keeps_the_collection() {
    let mut stage = Stage::new();
    stage
        .workspace
        .dispatch_command(C::ToggleCollectMode, &stage.context);
    let report = stage.file("Reports", "report.txt");
    stage.clipboard.copy(&[&report]);
    stage.look();
    stage
        .workspace
        .dispatch_command(C::NewArchiveFromCollection, &stage.context);
    assert!(stage.workspace.new_archive.is_some());
    stage.workspace.cancel_new_archive();
    assert_eq!(stage.collected(), [report]);
}

#[test]
fn delete_in_the_collecting_window_takes_the_selected_items_out() {
    let mut stage = Stage::new();
    stage
        .workspace
        .dispatch_command(C::ToggleCollectMode, &stage.context);
    let report = stage.file("Reports", "report.txt");
    let notes = stage.file("Notes", "notes.txt");
    stage.clipboard.copy(&[&report, &notes]);
    stage.look();
    let frame = |stage: &mut Stage, events: Vec<egui::Event>| {
        let mut output = stage.context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1050.0, 680.0),
                )),
                events,
                ..Default::default()
            },
            |ui| stage.workspace.show(ui),
        );
        output.textures_delta.clear();
    };
    frame(&mut stage, Vec::new());
    stage
        .workspace
        .collection
        .as_mut()
        .unwrap()
        .select(1, false);
    frame(
        &mut stage,
        vec![egui::Event::Key {
            key: egui::Key::Delete,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert_eq!(stage.collected(), [report]);
    assert!(notes.exists());
}
