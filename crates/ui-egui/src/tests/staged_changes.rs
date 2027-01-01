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

#[cfg(target_os = "macos")]
#[test]
fn macos_delete_follows_visible_order_and_undo_restores_the_original_record() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    // The physical IDs run in the opposite direction from the display.
    let mut workspace = three_entry_workspace(
        &fixture,
        &context,
        &[
            (b"Charlie.txt", b"third"),
            (b"Bravo.txt", b"middle"),
            (b"Alpha.txt", b"first"),
        ],
    );
    let original = fs::read(&fixture.path).unwrap();
    workspace.select_row_key(&RowKey::Entry(1), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    for (command, id, bytes, remaining) in [
        (WorkspaceCommand::DeleteSelected, 0, "third", 2),
        (WorkspaceCommand::Undo, 1, "middle", 3),
        (WorkspaceCommand::Redo, 0, "third", 2),
        (WorkspaceCommand::DeleteSelected, 2, "first", 1),
        (WorkspaceCommand::Undo, 0, "third", 2),
        (WorkspaceCommand::Undo, 1, "middle", 3),
    ] {
        workspace.dispatch_command(command, &context);
        finish_job(&mut workspace);
        assert!(workspace.error.is_none(), "{:?}", workspace.error);
        let document = workspace.document.as_deref().unwrap();
        assert_eq!(document.totals.entries, remaining);
        assert_eq!(document.edits.removed.len(), 3 - remaining as usize);
        assert_eq!(workspace.selected, Some(id));
        assert_eq!(workspace.keyboard_row_key(), Some(RowKey::Entry(id)));
        assert_eq!(workspace.selection_anchor, Some(RowKey::Entry(id)));
        assert_eq!(workspace.selected_entries, BTreeSet::from([id]));
        assert_eq!(workspace.selection_count(), 1);
        let preview = &workspace.preview.as_ref().unwrap().preview;
        assert_eq!(preview.entry_id, id);
        assert_eq!(preview.bytes.as_slice(), bytes.as_bytes());
        assert_eq!(fs::read(&fixture.path).unwrap(), original);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_delete_never_selects_a_folder_containing_hidden_siblings() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = three_entry_workspace(
        &fixture,
        &context,
        &[
            (b"Docs/.keep", b"hidden"),
            (b"Docs/only.txt", b"visible"),
            (b"Docs/", b""),
        ],
    );
    workspace.toggle_folder("Docs/".into(), &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.rows.len(), 2);
    workspace.select_row_key(&RowKey::Entry(1), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.keyboard_row_key(),
        Some(RowKey::Folder("Docs/".into()))
    );
    assert_eq!(workspace.selection_count(), 0);
    assert!(!workspace.toolbar_state().can_delete);
    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace.document.as_ref().unwrap().edits.removed,
        BTreeSet::from([1])
    );
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.selected, Some(1));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_delete_last_row_clears_the_preview_until_undo() {
    let fixture = Fixture::new(b"last.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    workspace.dispatch_command(WorkspaceCommand::DeleteSelected, &context);
    finish_job(&mut workspace);
    assert!(workspace.rows.is_empty());
    assert!(workspace.selected.is_none() && workspace.preview.is_none());
    assert!(workspace.keyboard_row_key().is_none());
    workspace.dispatch_command(WorkspaceCommand::Undo, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.selected, Some(0));
    assert_eq!(workspace.preview.as_ref().unwrap().preview.entry_id, 0);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_staged_filter_follows_the_selected_record_through_undo_and_redo() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.toggle_folder("Docs/".into(), &context);
    finish_job(&mut workspace);
    workspace.select_row_key(&RowKey::Entry(1), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let bytes = workspace.preview.as_ref().unwrap().preview.bytes.clone();
    stage(
        &mut workspace,
        rename(RowKey::Entry(1), "manual.txt"),
        &context,
    );
    for (command, name, filtered) in [
        (WorkspaceCommand::ToggleStagedChanges, "manual.txt", true),
        (WorkspaceCommand::Undo, "guide.txt", false),
        (WorkspaceCommand::Redo, "manual.txt", false),
    ] {
        workspace.dispatch_command(command, &context);
        finish_job(&mut workspace);
        let document = workspace.document.as_deref().unwrap();
        assert_eq!(workspace.applied_show_changes, filtered);
        assert!(workspace.selected_entries.contains(&1));
        assert_eq!(workspace.selection_count(), 1);
        assert_eq!(
            workspace.selected_preview_entry(document).map(|e| e.id),
            Some(1)
        );
        assert_eq!(entry_name(&workspace, 1), format!("Docs/{name}"));
        let shown = workspace.preview.as_ref().unwrap();
        assert!(Arc::ptr_eq(&bytes, &shown.preview.bytes));
        assert_eq!(shown.preview.bytes.as_slice(), b"guide");
    }
    // A different physical record hidden by the filter must lose its
    // inspector, bytes and selection, even though its folder remains.
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.selected, Some(0));
    workspace.dispatch_command(WorkspaceCommand::ToggleStagedChanges, &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.selection_count(), 0);
    assert!(workspace.selected.is_none() && workspace.preview.is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn macos_staged_filter_restores_the_expanded_outline_at_the_same_offset() {
    let fixture = Fixture::new(b"unused.txt");
    let names: Vec<_> = (0..96).map(|i| format!("Docs/Report {i:02}.txt")).collect();
    let entries: Vec<_> = names
        .iter()
        .map(|name| (name.as_bytes(), b"text".as_slice()))
        .collect();
    let context = egui::Context::default();
    configure_style(&context);
    let mut workspace = three_entry_workspace(&fixture, &context, &entries);
    workspace.set_native_toolbar_attached(true);
    workspace.toggle_folder("Docs/".into(), &context);
    finish_job(&mut workspace);
    stage(
        &mut workspace,
        rename(RowKey::Entry(61), "Report 61a.txt"),
        &context,
    );
    let mut tick = 0;
    let mut draw = |workspace: &mut ArchiveWorkspace| {
        tick += 1;
        native_workspace_frame(&context, workspace, egui::vec2(1280.0, 480.0), tick, vec![])
    };
    workspace.reveal_keyboard_row = Some(62);
    for _ in 0..4 {
        draw(&mut workspace);
    }
    let old_range = workspace.visible_rows.clone();
    assert!(old_range.start > 0 && old_range.contains(&62));
    let before = painted_text_rect(&draw(&mut workspace), "Report 61a.txt")
        .unwrap()
        .0;
    for filtered in [true, false] {
        workspace.dispatch_command(WorkspaceCommand::ToggleStagedChanges, &context);
        finish_job(&mut workspace);
        for _ in 0..4 {
            draw(&mut workspace);
        }
        assert_eq!(workspace.applied_show_changes, filtered);
        if filtered {
            assert_eq!(workspace.visible_rows, 0..2);
        }
    }
    assert!(workspace.expanded_folders.contains("Docs/"));
    assert_eq!(workspace.visible_rows, old_range);
    let after = painted_text_rect(&draw(&mut workspace), "Report 61a.txt")
        .unwrap()
        .0;
    assert_eq!(before.center().y, after.center().y);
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

#[test]
fn the_path_bar_says_rows_are_hidden_and_show_all_ends_the_filter() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    stage(
        &mut workspace,
        rename(RowKey::Entry(0), "memo.txt"),
        &context,
    );
    let size = egui::vec2(1300.0, 780.0);
    let output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    assert!(painted_text_rect(&output, "Only staged changes").is_none());
    workspace.dispatch_command(WorkspaceCommand::ToggleStagedChanges, &context);
    finish_job(&mut workspace);
    let output = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    assert!(painted_text_rect(&output, "Only staged changes").is_some());
    let (link, _) = painted_text_rect(&output, "Show All").expect("Show All is drawn");
    let click = |pressed| egui::Event::PointerButton {
        pos: link.center(),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        2,
        vec![egui::Event::PointerMoved(link.center()), click(true)],
    );
    native_workspace_frame(&context, &mut workspace, size, 3, vec![click(false)]);
    finish_job(&mut workspace);
    assert!(!workspace.toolbar_state().showing_changes);
    assert!(visible_paths(&workspace).contains(&"Docs/".to_owned()));
}

fn changed_folders(workspace: &ArchiveWorkspace) -> Vec<(String, String)> {
    workspace
        .document
        .as_ref()
        .unwrap()
        .changes
        .folders
        .iter()
        .map(|(path, change)| (path.clone(), change.describe()))
        .collect()
}

fn open_all(workspace: &mut ArchiveWorkspace, context: &egui::Context) {
    let folders: Vec<String> = workspace
        .document
        .as_ref()
        .unwrap()
        .folders
        .iter()
        .map(str::to_owned)
        .collect();
    for folder in folders {
        if !workspace.expanded_folders.contains(&folder) {
            workspace.toggle_folder(folder, context);
            finish_job(workspace);
        }
    }
}

pub(super) fn three_entry_workspace(
    fixture: &Fixture,
    context: &egui::Context,
    entries: &[(&[u8], &[u8])],
) -> ArchiveWorkspace {
    fs::write(&fixture.path, stored_zip_entries(entries)).unwrap();
    opened_workspace(fixture, context)
}

#[test]
fn moving_a_folders_only_file_into_an_existing_folder_marks_the_file() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = three_entry_workspace(
        &fixture,
        &context,
        &[
            (b"Docs/guide.txt", b"guide"),
            (b"Archive/old.txt", b"old"),
            (b"notes.txt", b"notes"),
        ],
    );
    stage(
        &mut workspace,
        moved(vec![RowKey::Entry(0)], "Archive"),
        &context,
    );
    open_all(&mut workspace, &context);
    assert!(
        changed_folders(&workspace).is_empty(),
        "{:?}",
        changed_folders(&workspace)
    );
    assert_eq!(mark_at(&workspace, "Archive/"), None);
    assert_eq!(
        mark_at(&workspace, "Archive/guide.txt").as_deref(),
        Some("Moved from Docs/")
    );
    workspace.dispatch_command(WorkspaceCommand::ToggleStagedChanges, &context);
    finish_job(&mut workspace);
    assert_eq!(visible_paths(&workspace), ["Archive/", "Archive/guide.txt"]);
}

#[test]
fn moving_a_file_into_a_new_folder_marks_the_file_and_the_new_folder() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = three_entry_workspace(
        &fixture,
        &context,
        &[(b"Docs/guide.txt", b"guide"), (b"notes.txt", b"notes")],
    );
    stage(
        &mut workspace,
        super::edits::EditAction::NewFolder {
            parent: String::new(),
            name: "Drafts".into(),
        },
        &context,
    );
    stage(
        &mut workspace,
        moved(vec![RowKey::Entry(0)], "Drafts"),
        &context,
    );
    open_all(&mut workspace, &context);
    assert!(
        changed_folders(&workspace).is_empty(),
        "{:?}",
        changed_folders(&workspace)
    );
    assert_eq!(
        mark_at(&workspace, "Drafts/").as_deref(),
        Some("New folder, written when you save")
    );
    assert_eq!(
        mark_at(&workspace, "Drafts/guide.txt").as_deref(),
        Some("Moved from Docs/")
    );
}

#[test]
fn renaming_an_item_inside_a_moved_folder_keeps_the_folder_marked() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    stage(
        &mut workspace,
        moved(vec![RowKey::Folder("Docs/".into())], "Archive"),
        &context,
    );
    stage(
        &mut workspace,
        rename(RowKey::Entry(1), "howto.txt"),
        &context,
    );
    open_all(&mut workspace, &context);
    assert_eq!(
        changed_folders(&workspace),
        [(
            "Archive/Docs/".to_owned(),
            "Moved from the top level".to_owned()
        )]
    );
    assert_eq!(
        mark_at(&workspace, "Archive/Docs/howto.txt").as_deref(),
        Some("Renamed from guide.txt")
    );
    assert_eq!(mark_at(&workspace, "Archive/Docs/Images/"), None);
    assert_eq!(mark_at(&workspace, "Archive/Docs/Images/logo.png"), None);
}

#[test]
fn a_renamed_folder_with_its_own_record_is_listed_once() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = three_entry_workspace(
        &fixture,
        &context,
        &[
            (b"Docs/", b""),
            (b"Docs/guide.txt", b"guide"),
            (b"notes.txt", b"notes"),
        ],
    );
    stage(
        &mut workspace,
        rename(RowKey::Folder("Docs/".into()), "Manual"),
        &context,
    );
    assert!(
        workspace
            .document
            .as_ref()
            .unwrap()
            .changes
            .entries
            .is_empty()
    );
    workspace.dispatch_command(WorkspaceCommand::ToggleStagedChanges, &context);
    finish_job(&mut workspace);
    assert_eq!(visible_paths(&workspace), ["Manual/"]);
    workspace.dispatch_command(WorkspaceCommand::ViewFlat, &context);
    finish_job(&mut workspace);
    assert_eq!(visible_paths(&workspace), ["Manual/"]);
    assert_eq!(
        mark_at(&workspace, "Manual/").as_deref(),
        Some("Renamed from Docs/")
    );
}

#[test]
fn an_added_destination_of_a_whole_folder_move_is_listed_once() {
    let fixture = Fixture::new(b"Source/one.txt");
    let destination = fixture.directory.join("Dest");
    fs::create_dir(&destination).unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.add_dropped_inputs(vec![destination], &context);
    finish_job(&mut workspace);
    workspace.answer_add_alert(NativeAlertAnswer::Action(0), &context);
    finish_job(&mut workspace);
    stage(
        &mut workspace,
        moved(vec![RowKey::Entry(0)], "Dest"),
        &context,
    );
    workspace.dispatch_command(WorkspaceCommand::ToggleStagedChanges, &context);
    finish_job(&mut workspace);

    for mode in [ViewMode::List, ViewMode::FlatList] {
        workspace.set_view(mode, &context);
        finish_job(&mut workspace);
        assert_eq!(visible_paths(&workspace), ["Dest/"], "{mode:?}");
    }
}

#[test]
fn closing_the_archive_ends_the_filter() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    stage(
        &mut workspace,
        rename(RowKey::Entry(0), "memo.txt"),
        &context,
    );
    workspace.dispatch_command(WorkspaceCommand::ToggleStagedChanges, &context);
    finish_job(&mut workspace);
    workspace.close_document();
    let state = workspace.toolbar_state();
    assert!(!state.showing_changes);
    assert!(!state.can_show_changes);
}

#[test]
fn applying_a_filename_encoding_keeps_the_filter() {
    use super::filename_review::ReviewScope;
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = three_entry_workspace(
        &fixture,
        &context,
        &[(b"S\x9bren.txt", b"legacy"), (b"plain.txt", b"ascii")],
    );
    stage(
        &mut workspace,
        rename(RowKey::Entry(1), "memo.txt"),
        &context,
    );
    workspace.dispatch_command(WorkspaceCommand::ToggleStagedChanges, &context);
    finish_job(&mut workspace);
    assert_eq!(visible_paths(&workspace), ["memo.txt"]);
    workspace.preview_filename_choice(
        ReviewScope::Archive,
        FilenameChoice {
            encoding: Some(FilenameEncoding::Cp850),
            ..FilenameChoice::default()
        },
        &context,
    );
    accept_filename_review(&mut workspace, &context);
    assert!(workspace.toolbar_state().showing_changes);
    assert!(workspace.applied_show_changes);
    assert_eq!(visible_paths(&workspace), ["memo.txt"]);
}

#[test]
fn the_monospace_style_uses_the_platform_size() {
    let context = egui::Context::default();
    configure_style(&context);
    let size = context.global_style().text_styles[&egui::TextStyle::Monospace].size;
    assert_eq!(size, METRICS.mono);
}

#[test]
fn the_filter_drops_hidden_items_from_the_selection() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    stage(
        &mut workspace,
        rename(RowKey::Entry(0), "memo.txt"),
        &context,
    );
    workspace.selected_entries.insert(0);
    workspace.selected_entries.insert(3);
    workspace.dispatch_command(WorkspaceCommand::ToggleStagedChanges, &context);
    finish_job(&mut workspace);
    assert_eq!(
        workspace
            .selected_entries
            .iter()
            .copied()
            .collect::<Vec<_>>(),
        [0]
    );
}

#[test]
fn folders_stay_as_they_were_while_the_filter_is_on() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    stage(
        &mut workspace,
        rename(RowKey::Entry(2), "icon.png"),
        &context,
    );
    workspace.dispatch_command(WorkspaceCommand::ToggleStagedChanges, &context);
    finish_job(&mut workspace);
    let before = workspace.expanded_folders.clone();
    workspace.toggle_folder("Docs/".into(), &context);
    finish_job(&mut workspace);
    assert_eq!(workspace.expanded_folders, before);
    assert!(workspace.outline_all_open());
}

#[test]
fn a_collapsed_folder_with_a_deleted_item_shows_the_dot() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    stage(
        &mut workspace,
        super::edits::EditAction::Delete {
            ids: [1].into(),
            folders: BTreeSet::new(),
            staged: BTreeSet::new(),
        },
        &context,
    );
    assert_eq!(
        mark_at(&workspace, "Docs/").as_deref(),
        Some("Contains staged changes")
    );
}

#[test]
fn a_pending_close_confirmation_blocks_pointer_input_to_the_archive_menu() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    context.set_os(egui::os::OperatingSystem::Nix);
    configure_style(&context);
    let mut workspace = moving_workspace(&fixture, &context);
    stage(
        &mut workspace,
        rename(RowKey::Entry(2), "icon.png"),
        &context,
    );
    let render = |workspace: &mut ArchiveWorkspace, events| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(980.0, 670.0),
            )),
            events,
            ..Default::default()
        };
        let mut output = context.run_ui(input, |ui| workspace.show_desktop_menu_bar(ui));
        output.textures_delta.clear();
        output
    };
    let headings = render(&mut workspace, vec![]);
    let file = painted_text_rect(&headings, "File").unwrap().0.center();
    let click_file = |workspace: &mut ArchiveWorkspace| {
        render(workspace, vec![egui::Event::PointerMoved(file)]);
        for pressed in [true, false] {
            render(
                workspace,
                vec![egui::Event::PointerButton {
                    pos: file,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
    };

    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    let pending = workspace
        .transition
        .as_mut()
        .expect("pending close confirmation");
    let super::super::lifecycle::Stage::Ask(prompt) = pending.stage else {
        panic!("the close waits for its alert");
    };
    pending.stage = super::super::lifecycle::Stage::Asking {
        prompt,
        future: Box::pin(std::future::pending()),
        waker: std::task::Waker::noop().clone(),
    };
    click_file(&mut workspace);
    assert!(
        !egui::Popup::is_any_open(&context),
        "File opened behind the native alert"
    );

    workspace.answer_transition(super::super::lifecycle::Decision::Cancel, &context);
    render(&mut workspace, vec![]);
    assert!(!egui::Popup::is_any_open(&context));
    assert!(workspace.has_unsaved_changes());
    click_file(&mut workspace);
    assert!(
        egui::Popup::is_any_open(&context),
        "File must work again after Cancel"
    );
}

/// Scene 42 shows the staged changes while the unsaved-changes alert of a
/// pending close is on screen, so the capture is ready then, and not while
/// the alert waits for the shell to present it.
#[cfg(feature = "native-capture")]
#[test]
fn the_staged_changes_capture_is_ready_while_the_close_alert_is_on_screen() {
    use super::super::lifecycle::Stage;
    use super::super::native_capture::ReadyScene;
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    stage(
        &mut workspace,
        rename(RowKey::Entry(2), "icon.png"),
        &context,
    );
    workspace.dispatch_command(WorkspaceCommand::ToggleStagedChanges, &context);
    finish_job(&mut workspace);
    let size = egui::vec2(1100.0, 760.0);
    native_workspace_frame(&context, &mut workspace, size, 0, Vec::new());
    assert!(matches!(
        workspace.prepare_staged_changes_capture(&context),
        Ok(Some(ReadyScene::StagedChanges(_)))
    ));

    workspace.dispatch_command(WorkspaceCommand::CloseArchive, &context);
    assert!(workspace.alert_pending() && !workspace.alert_on_screen());
    assert!(matches!(
        workspace.prepare_staged_changes_capture(&context),
        Ok(None)
    ));
    // The shell presents the alert; nobody answers it here.
    let pending = workspace.transition.as_mut().unwrap();
    let Stage::Ask(prompt) = pending.stage else {
        panic!("the close waits for its alert");
    };
    pending.stage = Stage::Asking {
        prompt,
        future: Box::pin(std::future::pending()),
        waker: std::task::Waker::noop().clone(),
    };
    match workspace.prepare_staged_changes_capture(&context) {
        Ok(Some(ReadyScene::StagedChanges(ready))) => {
            assert!(ready.discard_prompt && ready.dirty && ready.showing_changes);
        }
        other => panic!("not ready with the alert on screen: {:?}", other.is_ok()),
    }
}
