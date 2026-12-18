//! Collect Mode: a window without an archive gathers the files copied in
//! other applications for one new archive (#103).

use std::collections::VecDeque;
use std::sync::Mutex;

use super::*;
use crate::file_transfer::{FileClipboard, FileClipboardSupport};
use crate::new_archive::platform_case;
use crate::{NativePickerPurpose, WorkspaceCommand as C};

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
    answers: Arc<Mutex<VecDeque<String>>>,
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
        let answers = Arc::new(Mutex::new(VecDeque::<String>::new()));
        workspace.set_native_alerts(Box::new({
            let answers = answers.clone();
            move |alert, _| {
                let labels: Vec<String> = alert
                    .actions
                    .iter()
                    .map(|action| action.label.to_string())
                    .collect();
                let answers = answers.clone();
                Box::pin(std::future::poll_fn(move |_| {
                    let Some(answer) = answers.lock().unwrap().pop_front() else {
                        return Poll::Pending;
                    };
                    let index = labels.iter().position(|label| *label == answer);
                    Poll::Ready(NativeAlertAnswer::Action(
                        index.unwrap_or_else(|| panic!("no {answer:?} in {labels:?}")),
                    ))
                }))
            }
        }));
        Self {
            workspace,
            context,
            clipboard,
            folder: tempfile::tempdir().unwrap(),
            answers,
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

    fn answer(&mut self, label: &str) {
        self.answers.lock().unwrap().push_back(platform_case(label));
        for _ in 0..4 {
            self.workspace
                .service_creation_alert(&NoNativeParent, &self.context);
            if self.workspace.current.is_some() || self.workspace.operations.busy() {
                finish_job(&mut self.workspace);
            }
        }
        assert!(self.answers.lock().unwrap().is_empty(), "nothing asked");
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
    stage.workspace.edition = arcforge_core::BuildVariant::Free;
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
    stage.answer("Review Contents…");
    stage.answer("Choose Destination…");
    assert_eq!(
        stage.workspace.native_picker_request.take(),
        Some(NativePickerPurpose::CreateDestination { separate: false })
    );
    // Canceling the save panel keeps the collection.
    assert!(stage.workspace.collecting());
    let destination = stage.folder.path().join("Collected.zip");
    let selected = stage
        .workspace
        .new_archive
        .as_ref()
        .unwrap()
        .destination_request()
        .3
        .selected;
    stage.workspace.creation_destination_picked(
        Some(destination.clone()),
        Some(selected),
        &stage.context,
    );
    finish_job(&mut stage.workspace);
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
