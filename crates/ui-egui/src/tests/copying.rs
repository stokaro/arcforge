//! Copy and Paste, and drags with the copy modifier, stage copies inside the
//! archive (#160).

use super::drag_targets::Frames;
use super::*;
use arcforge_core::archive::copy_name;

/// Option on macOS, Ctrl on Windows and Linux.
fn copy_modifier() -> egui::Modifiers {
    if cfg!(target_os = "macos") {
        egui::Modifiers::ALT
    } else {
        egui::Modifiers::CTRL
    }
}

fn staged_copies(workspace: &ArchiveWorkspace) -> Vec<String> {
    workspace
        .document
        .as_ref()
        .unwrap()
        .edits
        .files()
        .copied
        .keys()
        .map(|path| path.to_string())
        .collect()
}

fn select_folder(workspace: &mut ArchiveWorkspace, path: &str) {
    workspace.selected_entries.clear();
    workspace.selected_staged.clear();
    workspace.selected = None;
    workspace.selected_folders = BTreeSet::from([path.to_owned()]);
}

#[test]
fn each_paste_of_copied_items_is_one_undo_step() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    assert!(workspace.toolbar_state().can_copy);
    workspace.selected_entries = BTreeSet::from([0]);
    workspace.selected = Some(0);
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    assert!(
        workspace.status.starts_with("Copied 1 item."),
        "{}",
        workspace.status
    );
    assert!(!workspace.has_staged_edits(), "Copy alone stages nothing");

    // In another folder the copy keeps its name, and becomes the selection.
    select_folder(&mut workspace, "Archive/");
    workspace.dispatch_command(WorkspaceCommand::Paste, &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(staged_copies(&workspace), ["Archive/notes.txt"]);
    assert_eq!(entry_name(&workspace, 0), "notes.txt", "the original stays");
    assert_eq!(
        workspace.selected_staged,
        BTreeSet::from(["Archive/notes.txt".to_owned()])
    );
    assert!(
        workspace.has_clipboard_items(),
        "copied items stay for another Paste"
    );

    // With the copy selected, Paste goes to the open folder, which holds the
    // original, so the copies take the file manager's copy names.
    let first = copy_name("notes.txt", 1, false);
    let second = copy_name("notes.txt", 2, false);
    workspace.dispatch_command(WorkspaceCommand::Paste, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::Paste, &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let mut expected = vec!["Archive/notes.txt".to_owned(), first.clone(), second];
    expected.sort();
    assert_eq!(staged_copies(&workspace), expected);

    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    let mut expected = vec!["Archive/notes.txt".to_owned(), first];
    expected.sort();
    assert_eq!(staged_copies(&workspace), expected);
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert!(staged_copies(&workspace).is_empty());
    assert!(!workspace.has_staged_edits());
    workspace.dispatch_command(WorkspaceCommand::Redo, &context);
    finish_job(&mut workspace);
    assert_eq!(staged_copies(&workspace), ["Archive/notes.txt"]);
}

#[test]
fn a_copied_folder_brings_its_files_which_rename_and_delete_like_others() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    select_folder(&mut workspace, "Docs/");
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    // The copied folder is still selected and is not its own destination:
    // the copy goes next to it.
    workspace.dispatch_command(WorkspaceCommand::Paste, &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let folder = copy_name("Docs", 1, true);
    let guide = format!("{folder}/guide.txt");
    let logo = format!("{folder}/Images/logo.png");
    let mut expected = vec![guide.clone(), logo.clone()];
    expected.sort();
    assert_eq!(staged_copies(&workspace), expected);
    assert_eq!(
        workspace.selected_folders,
        BTreeSet::from([format!("{folder}/")])
    );

    // A staged copy renames and deletes as one step each, and Undo brings
    // it back.
    workspace.edit(
        super::edits::EditAction::Rename {
            key: RowKey::Staged(guide.clone()),
            name: "manual.txt".into(),
        },
        &context,
    );
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let manual = format!("{folder}/manual.txt");
    let mut expected = vec![manual.clone(), logo.clone()];
    expected.sort();
    assert_eq!(staged_copies(&workspace), expected);
    workspace.edit(
        super::edits::EditAction::Delete {
            ids: BTreeSet::new(),
            folders: BTreeSet::new(),
            staged: BTreeSet::from([manual.clone()]),
        },
        &context,
    );
    finish_job(&mut workspace);
    assert_eq!(staged_copies(&workspace), std::slice::from_ref(&logo));
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert_eq!(staged_copies(&workspace), expected);
    assert_eq!(entry_name(&workspace, 1), "Docs/guide.txt");
}

#[test]
fn a_drag_with_the_copy_modifier_copies_into_the_folder() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    let source = frames.row(&mut workspace, "notes.txt");
    let archive = frames.row(&mut workspace, "Archive");
    frames.drag(&mut workspace, source, archive);
    let output = frames.send(&mut workspace, vec![egui::Event::PointerMoved(archive)]);
    assert!(painted_text_rect(&output, "Move 1 item").is_some());
    // Holding the modifier during the drag turns it into a copy, as in the
    // platform file manager.
    frames.modifiers = copy_modifier();
    let output = frames.send(&mut workspace, vec![egui::Event::PointerMoved(archive)]);
    assert!(painted_text_rect(&output, "Copy 1 item").is_some());
    frames.release(&mut workspace, archive);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(staged_copies(&workspace), ["Archive/notes.txt"]);
    assert_eq!(entry_name(&workspace, 0), "notes.txt");
}

#[test]
fn a_copy_drop_into_the_items_own_folder_makes_a_named_copy() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.toggle_folder("Docs/".into(), &context);
    finish_job(&mut workspace);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    let source = frames.row(&mut workspace, "guide.txt");
    let docs = frames.row(&mut workspace, "Docs");
    frames.modifiers = copy_modifier();
    frames.drag(&mut workspace, source, docs);
    frames.release(&mut workspace, docs);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(
        staged_copies(&workspace),
        [format!("Docs/{}", copy_name("guide.txt", 1, false))]
    );
}

#[test]
fn saving_writes_the_copies_and_leaves_the_source_unchanged() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let original = fs::read(&fixture.path).unwrap();
    workspace.copy_items(
        vec![RowKey::Entry(0), RowKey::Folder("Docs/".into())],
        "Archive".into(),
        &context,
    );
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let output = fixture.directory.join("copies.zip");
    workspace.start_save_as(output.clone(), &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert!(
        workspace.status.contains("· 3 copies"),
        "{}",
        workspace.status
    );
    let document = workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.path(), output);
    let names: BTreeSet<_> = document
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect();
    for name in [
        "notes.txt",
        "Docs/guide.txt",
        "Archive/notes.txt",
        "Archive/Docs/guide.txt",
        "Archive/Docs/Images/logo.png",
    ] {
        assert!(names.contains(name), "{name} in {names:?}");
    }
    assert!(!workspace.has_staged_edits());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn pasted_copies_are_shown_marked_and_described() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.copy_items(vec![RowKey::Entry(0)], "Archive".into(), &context);
    finish_job(&mut workspace);
    // The collapsed destination opens, so the selected copy is visible.
    assert!(workspace.expanded_folders.contains("Archive/"));
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    let output = frames.send(&mut workspace, vec![]);
    let names: Vec<_> = workspace
        .rows
        .iter()
        .map(|row| row_full_path(workspace.document.as_ref().unwrap(), *row))
        .collect();
    assert!(
        names.iter().any(|name| name == "Archive/notes.txt"),
        "{names:?}"
    );
    assert_eq!(added_marks(&output), 1, "only the copy is marked");
    let text = frame(&mut workspace);
    assert!(
        text.contains("A copy of notes.txt. Save writes the original's compressed data unchanged."),
        "{text}"
    );
}

/// The green circles of the added-item marker.
fn added_marks(output: &egui::FullOutput) -> usize {
    fn count(shape: &egui::epaint::Shape) -> usize {
        match shape {
            egui::epaint::Shape::Circle(circle)
                if circle.radius == 4.5 && circle.fill == egui::Color32::from_rgb(40, 167, 69) =>
            {
                1
            }
            egui::epaint::Shape::Vec(shapes) => shapes.iter().map(count).sum(),
            _ => 0,
        }
    }
    output
        .shapes
        .iter()
        .map(|clipped| count(&clipped.shape))
        .sum()
}
