//! Markers on rows with staged changes and the Show Staged Changes filter
//! (#161).

use super::*;

fn stage(
    workspace: &mut ArchiveWorkspace,
    action: super::edits::EditAction,
    context: &egui::Context,
) {
    workspace.edit(action, context);
    finish_job(workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
}

fn rename(key: RowKey, name: &str) -> super::edits::EditAction {
    super::edits::EditAction::Rename {
        key,
        name: name.into(),
    }
}

fn moved(keys: Vec<RowKey>, destination: &str) -> super::edits::EditAction {
    super::edits::EditAction::Move {
        keys,
        destination: destination.into(),
    }
}

/// The marker text of the visible row at `path`, as the outline shows it.
fn mark_at(workspace: &ArchiveWorkspace, path: &str) -> Option<String> {
    let document = workspace.document.as_ref().unwrap();
    let row = workspace
        .rows
        .iter()
        .copied()
        .find(|row| row_full_path(document, *row) == path)
        .unwrap_or_else(|| panic!("no row for {path}"));
    super::super::row_mark(document, row, workspace.row_collapsed(document, row))
        .map(|mark| mark.text)
}

fn visible_paths(workspace: &ArchiveWorkspace) -> Vec<String> {
    let document = workspace.document.as_ref().unwrap();
    workspace
        .rows
        .iter()
        .map(|row| row_full_path(document, *row))
        .collect()
}

#[test]
fn a_renamed_or_moved_item_names_its_previous_name_or_folder() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    stage(
        &mut workspace,
        rename(RowKey::Entry(0), "memo.txt"),
        &context,
    );
    assert_eq!(
        mark_at(&workspace, "memo.txt").as_deref(),
        Some("Renamed from notes.txt")
    );
    stage(
        &mut workspace,
        moved(vec![RowKey::Entry(0)], "Archive"),
        &context,
    );
    workspace.toggle_folder("Archive/".into(), &context);
    finish_job(&mut workspace);
    assert_eq!(
        mark_at(&workspace, "Archive/memo.txt").as_deref(),
        Some("Moved from notes.txt"),
        "renamed and moved: the previous path"
    );
    assert_eq!(
        mark_at(&workspace, "Archive/old.txt"),
        None,
        "an untouched item has no marker"
    );
    // Undo removes the marker in the same update as the list.
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert_eq!(
        mark_at(&workspace, "memo.txt").as_deref(),
        Some("Renamed from notes.txt")
    );
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert_eq!(mark_at(&workspace, "notes.txt"), None);
}

#[test]
fn a_moved_folder_is_marked_and_its_contents_are_not() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    stage(
        &mut workspace,
        moved(vec![RowKey::Folder("Docs/".into())], "Archive"),
        &context,
    );
    workspace.toggle_folder("Archive/".into(), &context);
    finish_job(&mut workspace);
    workspace.toggle_folder("Archive/Docs/".into(), &context);
    finish_job(&mut workspace);
    let document = workspace.document.as_ref().unwrap();
    assert!(
        document.changes.entries.is_empty(),
        "{:?}",
        document.changes.entries
    );
    assert_eq!(
        mark_at(&workspace, "Archive/Docs/").as_deref(),
        Some("Moved from the top level")
    );
    assert_eq!(mark_at(&workspace, "Archive/Docs/guide.txt"), None);

    // A rename of the moved folder names its previous path.
    stage(
        &mut workspace,
        rename(RowKey::Folder("Archive/Docs/".into()), "Manual"),
        &context,
    );
    assert_eq!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .changes
            .folders
            .keys()
            .collect::<Vec<_>>(),
        ["Archive/Manual/"]
    );
    assert_eq!(
        workspace.document.as_ref().unwrap().changes.folders["Archive/Manual/"].describe(),
        "Moved from Docs/"
    );
}

#[test]
fn a_renamed_folder_is_marked_as_renamed() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    stage(
        &mut workspace,
        rename(RowKey::Folder("Docs/".into()), "Manual"),
        &context,
    );
    assert_eq!(
        mark_at(&workspace, "Manual/").as_deref(),
        Some("Renamed from Docs/")
    );
}

#[test]
fn a_collapsed_folder_shows_that_it_holds_a_change() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    stage(
        &mut workspace,
        rename(RowKey::Entry(1), "howto.txt"),
        &context,
    );
    assert!(!workspace.expanded_folders.contains("Docs/"));
    assert_eq!(
        mark_at(&workspace, "Docs/").as_deref(),
        Some("Contains staged changes")
    );
    workspace.toggle_folder("Docs/".into(), &context);
    finish_job(&mut workspace);
    assert_eq!(
        mark_at(&workspace, "Docs/"),
        None,
        "open, the change shows itself"
    );
    assert_eq!(
        mark_at(&workspace, "Docs/howto.txt").as_deref(),
        Some("Renamed from guide.txt")
    );
}

#[test]
fn only_staged_changes_shows_changed_rows_and_their_folders() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    assert!(!workspace.toolbar_state().can_show_changes);
    stage(
        &mut workspace,
        rename(RowKey::Entry(2), "icon.png"),
        &context,
    );
    stage(
        &mut workspace,
        super::edits::EditAction::NewFolder {
            parent: "Archive".into(),
            name: "Drafts".into(),
        },
        &context,
    );
    assert!(workspace.toolbar_state().can_show_changes);
    workspace.dispatch_command(WorkspaceCommand::ToggleStagedChanges, &context);
    finish_job(&mut workspace);
    assert!(workspace.toolbar_state().showing_changes);
    assert_eq!(
        visible_paths(&workspace),
        [
            "Archive/",
            "Archive/Drafts/",
            "Docs/",
            "Docs/Images/",
            "Docs/Images/icon.png",
        ],
        "folders above changes open without being expanded"
    );
    // Undoing every change turns the filter off and shows every row.
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert!(workspace.toolbar_state().showing_changes);
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert!(!workspace.toolbar_state().showing_changes);
    assert!(visible_paths(&workspace).contains(&"notes.txt".to_owned()));

    // Toggling it back on and off returns to the full list.
    workspace.dispatch_command(WorkspaceCommand::Redo, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::ToggleStagedChanges, &context);
    finish_job(&mut workspace);
    assert_eq!(visible_paths(&workspace).len(), 3);
    workspace.dispatch_command(WorkspaceCommand::ToggleStagedChanges, &context);
    finish_job(&mut workspace);
    assert!(visible_paths(&workspace).contains(&"notes.txt".to_owned()));
}

#[test]
fn the_status_bar_count_opens_the_changed_rows() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    stage(
        &mut workspace,
        rename(RowKey::Entry(0), "memo.txt"),
        &context,
    );
    let output = native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1300.0, 780.0),
        0,
        vec![],
    );
    let (count, _) =
        painted_text_rect(&output, "1 pending rename or move").expect("the count is drawn");
    let click = |pressed| egui::Event::PointerButton {
        pos: count.center(),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1300.0, 780.0),
        1,
        vec![egui::Event::PointerMoved(count.center()), click(true)],
    );
    native_workspace_frame(
        &context,
        &mut workspace,
        egui::vec2(1300.0, 780.0),
        2,
        vec![click(false)],
    );
    finish_job(&mut workspace);
    assert!(workspace.toolbar_state().showing_changes);
    assert_eq!(visible_paths(&workspace), ["memo.txt"]);
}

#[test]
fn markers_show_in_flat_view_and_search_results() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    stage(
        &mut workspace,
        rename(RowKey::Entry(1), "howto.txt"),
        &context,
    );
    workspace.dispatch_command(WorkspaceCommand::ViewFlat, &context);
    finish_job(&mut workspace);
    assert_eq!(
        mark_at(&workspace, "Docs/howto.txt").as_deref(),
        Some("Renamed from guide.txt")
    );
    assert_eq!(mark_at(&workspace, "notes.txt"), None);
    workspace.dispatch_command(WorkspaceCommand::ViewOutline, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::SearchQuery("howto".into()), &context);
    finish_job(&mut workspace);
    assert!(visible_paths(&workspace).contains(&"Docs/howto.txt".to_owned()));
    assert_eq!(
        mark_at(&workspace, "Docs/howto.txt").as_deref(),
        Some("Renamed from guide.txt")
    );
    assert_eq!(
        mark_at(&workspace, "Docs/"),
        None,
        "search results show the change itself, so its folder has no dot"
    );
}
