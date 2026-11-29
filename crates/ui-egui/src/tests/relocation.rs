//! Moving, renaming and trashing the opened archive file (#141).

use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::*;
use crate::{Desktop, MoveTarget, TrashFile};

/// A Trash that records what it was given, or refuses it.
#[derive(Default)]
struct FakeTrash {
    trashed: Arc<Mutex<Vec<PathBuf>>>,
    refuse: bool,
}

impl Desktop for FakeTrash {
    fn reveal(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }

    fn system(&self) -> String {
        "TestOS".into()
    }

    fn trash(&self, _: Option<raw_window_handle::RawWindowHandle>) -> TrashFile {
        let trashed = Arc::clone(&self.trashed);
        let refuse = self.refuse;
        Box::new(move |path: &Path| {
            if refuse {
                return Err("the volume has no Trash".into());
            }
            trashed.lock().unwrap().push(path.to_owned());
            fs::remove_file(path).map_err(|error| error.to_string())
        })
    }
}

fn finish_relocation(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while workspace.relocating.is_some() {
        workspace.poll_relocation(context);
        assert!(Instant::now() < deadline, "the move did not finish");
        std::thread::sleep(Duration::from_millis(2));
    }
    finish_job(workspace);
}

fn document_path(workspace: &ArchiveWorkspace) -> Option<PathBuf> {
    Some(workspace.document.as_ref()?.snapshot.path().to_owned())
}

#[test]
fn a_move_to_another_folder_reopens_the_archive_there_and_keeps_it_recent() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let folder = fixture.directory.join("Archive Folder");
    fs::create_dir(&folder).unwrap();
    assert!(workspace.toolbar_state().can_move_archive);

    // A clean archive goes straight to the folder panel.
    workspace.dispatch_command(
        WorkspaceCommand::MoveArchive(MoveTarget::ChooseFolder),
        &context,
    );
    assert!(workspace.transition.is_none());
    assert_eq!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::MoveFolder)
    );
    workspace.native_picker_request = None;
    workspace.move_into(folder.clone(), &context);
    assert!(
        !workspace.toolbar_state().can_move_archive,
        "one move at a time"
    );
    finish_relocation(&mut workspace, &context);

    let moved = folder.join("fixture.zip");
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(document_path(&workspace), Some(moved.clone()));
    assert!(!fixture.path.exists());
    assert_eq!(workspace.recent_archives.first(), Some(&moved));
    assert!(!workspace.recent_archives.contains(&fixture.path));
    assert_eq!(workspace.status, "Moved fixture.zip to Archive Folder.");
}

#[test]
fn staged_edits_are_asked_about_and_dont_save_renames_the_original() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();

    workspace.dispatch_command(WorkspaceCommand::MoveArchive(MoveTarget::Rename), &context);
    assert_eq!(
        asked(&workspace),
        Some((Transition::Move(MoveTarget::Rename), Prompt::SaveChanges))
    );
    workspace.answer_transition(Decision::Cancel, &context);
    assert!(workspace.native_picker_request.is_none());
    assert!(workspace.toolbar_state().dirty);

    workspace.dispatch_command(WorkspaceCommand::MoveArchive(MoveTarget::Rename), &context);
    workspace.answer_transition(Decision::Proceed, &context);
    // Rename opens the save panel in the archive's own folder.
    assert_eq!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::MoveAs)
    );
    assert_eq!(
        workspace.move_panel_folder.as_deref(),
        Some(&*fixture.directory)
    );
    workspace.native_picker_request = None;
    let renamed = fixture.directory.join("renamed.zip");
    workspace.move_as(renamed.clone(), &context);
    finish_relocation(&mut workspace, &context);

    assert_eq!(document_path(&workspace), Some(renamed.clone()));
    assert_eq!(
        fs::read(&renamed).unwrap(),
        original,
        "the edits were not saved"
    );
    assert!(!workspace.toolbar_state().dirty);
    assert_eq!(workspace.status, "Renamed fixture.zip to renamed.zip.");
}

#[test]
fn save_from_the_move_alert_saves_then_moves_the_saved_archive() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let folder = fixture.directory.join("Saved");
    fs::create_dir(&folder).unwrap();

    workspace.dispatch_command(
        WorkspaceCommand::MoveArchive(MoveTarget::ChooseFolder),
        &context,
    );
    workspace.answer_transition(Decision::Save, &context);
    finish_job(&mut workspace);
    workspace.resume_transition(&context);
    assert_eq!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::MoveFolder)
    );
    workspace.native_picker_request = None;
    workspace.move_into(folder.clone(), &context);
    finish_relocation(&mut workspace, &context);

    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.path(), folder.join("fixture.zip"));
    assert_eq!(document.snapshot.entries.len(), 1, "the deletion was saved");
}

#[test]
fn a_failed_move_keeps_the_file_the_document_and_its_edits() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = workspace_with_staged_deletion(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();

    workspace.dispatch_command(
        WorkspaceCommand::MoveArchive(MoveTarget::ChooseFolder),
        &context,
    );
    workspace.answer_transition(Decision::Proceed, &context);
    workspace.native_picker_request = None;
    // The folder went away after the panel closed.
    workspace.move_into(fixture.directory.join("gone"), &context);
    finish_relocation(&mut workspace, &context);

    assert_eq!(document_path(&workspace), Some(fixture.path.clone()));
    assert!(
        workspace.toolbar_state().dirty,
        "the edits are still staged"
    );
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
    assert_eq!(workspace.status, "fixture.zip was not moved.");
    let error = workspace.error.as_deref().unwrap_or_default();
    assert!(error.contains("It is where it was"), "{error}");
}

#[test]
fn a_file_of_the_same_name_is_replaced_only_through_the_save_panel() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();
    let folder = fixture.directory.join("Desktop");
    fs::create_dir(&folder).unwrap();
    let existing = folder.join("fixture.zip");
    fs::write(&existing, b"older file").unwrap();

    workspace.move_into(folder.clone(), &context);
    assert!(
        workspace.relocating.is_none(),
        "nothing moves before the panel"
    );
    assert_eq!(
        workspace.native_picker_request,
        Some(NativePickerPurpose::MoveAs)
    );
    assert_eq!(workspace.move_panel_folder.as_deref(), Some(&*folder));
    assert_eq!(fs::read(&existing).unwrap(), b"older file");

    // The panel asked before replacing it.
    workspace.native_picker_request = None;
    workspace.move_as(existing.clone(), &context);
    finish_relocation(&mut workspace, &context);
    assert_eq!(document_path(&workspace), Some(existing.clone()));
    assert_eq!(fs::read(&existing).unwrap(), original);
}

#[test]
fn move_to_trash_closes_the_archive_and_forgets_it() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    assert!(
        !workspace.toolbar_state().can_trash_archive,
        "no Trash without the desktop"
    );
    workspace.dispatch_command(WorkspaceCommand::MoveArchive(MoveTarget::Trash), &context);
    assert!(workspace.trash_request.is_none());

    let desktop = Arc::new(FakeTrash::default());
    workspace.set_desktop(desktop.clone());
    assert!(workspace.toolbar_state().can_trash_archive);
    workspace.dispatch_command(WorkspaceCommand::MoveArchive(MoveTarget::Trash), &context);
    assert_eq!(workspace.trash_request.as_deref(), Some(&*fixture.path));
    workspace.service_trash(None, &context);
    finish_relocation(&mut workspace, &context);

    assert_eq!(
        *desktop.trashed.lock().unwrap(),
        std::slice::from_ref(&fixture.path)
    );
    assert!(workspace.document.is_none());
    assert!(!workspace.recent_archives.contains(&fixture.path));
    assert_eq!(
        workspace.status,
        format!("Moved fixture.zip to {}.", crate::relocation::TRASH_NAME)
    );
}

#[test]
fn a_refused_trash_keeps_the_archive_open() {
    let fixture = Fixture::new(b"entry.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_desktop(Arc::new(FakeTrash {
        refuse: true,
        ..FakeTrash::default()
    }));
    workspace.dispatch_command(WorkspaceCommand::MoveArchive(MoveTarget::Trash), &context);
    workspace.service_trash(None, &context);
    finish_relocation(&mut workspace, &context);

    assert_eq!(document_path(&workspace), Some(fixture.path.clone()));
    assert!(fixture.path.exists());
    let error = workspace.error.as_deref().unwrap_or_default();
    assert!(error.contains("the volume has no Trash"), "{error}");
}
