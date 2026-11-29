//! How the inline name editor ends (#181): Return stages the name, Escape
//! cancels, and a click elsewhere stages it on macOS and Windows, as Finder
//! and Explorer do, and cancels it on Linux, as GNOME Files does.

use super::*;

const SIZE: egui::Vec2 = egui::vec2(1300.0, 780.0);

fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

/// notes.txt in the editor with `name` typed over its whole name, and the
/// label of the Docs folder row.
fn editing(
    fixture: &Fixture,
    context: &egui::Context,
    name: &str,
) -> (ArchiveWorkspace, egui::Rect) {
    let mut workspace = moving_workspace(fixture, context);
    let output = native_workspace_frame(context, &mut workspace, SIZE, 0, vec![]);
    let (docs, _) = painted_text_rect(&output, "Docs").expect("the Docs row");
    let notes = workspace
        .rows
        .iter()
        .position(|row| matches!(row.entry, Some(0)))
        .expect("the notes.txt row");
    workspace.select_row(notes, egui::Modifiers::NONE);
    workspace.begin_inline_rename(context);
    native_workspace_frame(context, &mut workspace, SIZE, 1, vec![]);
    workspace.inline_rename.as_mut().expect("the editor").text = name.into();
    native_workspace_frame(context, &mut workspace, SIZE, 2, vec![]);
    (workspace, docs)
}

fn selected_folder(workspace: &ArchiveWorkspace) -> Option<&str> {
    workspace.selected_folders.iter().next().map(String::as_str)
}

#[test]
fn a_click_on_another_row_stages_the_name_on_macos_and_windows_and_drops_it_on_linux() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, docs) = editing(&fixture, &context, "manual.txt");
    click_workspace(
        &context,
        &mut workspace,
        SIZE,
        docs.center(),
        egui::PointerButton::Primary,
        3,
    );
    finish_job(&mut workspace);
    native_workspace_frame(&context, &mut workspace, SIZE, 6, vec![]);
    assert!(workspace.inline_rename.is_none());
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let expected = if cfg!(any(target_os = "macos", windows)) {
        "manual.txt"
    } else {
        "notes.txt"
    };
    assert_eq!(entry_name(&workspace, 0), expected);
    assert_eq!(workspace.toolbar_state().dirty, expected == "manual.txt");
    // The click still selects the row it was on, once the name is staged.
    assert_eq!(selected_folder(&workspace), Some("Docs/"));
    assert_eq!(workspace.selection_count(), 1);
}

#[test]
fn escape_drops_the_typed_name_everywhere() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, _) = editing(&fixture, &context, "manual.txt");
    native_workspace_frame(
        &context,
        &mut workspace,
        SIZE,
        3,
        vec![key(egui::Key::Escape)],
    );
    finish_job(&mut workspace);
    assert!(workspace.inline_rename.is_none());
    assert_eq!(entry_name(&workspace, 0), "notes.txt");
    assert!(!workspace.toolbar_state().dirty);
}

#[test]
fn a_refused_name_comes_back_in_the_editor_with_the_reason() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    // A folder already has the name.
    let (mut workspace, _) = editing(&fixture, &context, "Docs");
    native_workspace_frame(
        &context,
        &mut workspace,
        SIZE,
        3,
        vec![key(egui::Key::Enter)],
    );
    finish_job(&mut workspace);
    assert_eq!(entry_name(&workspace, 0), "notes.txt");
    assert!(
        workspace
            .error
            .as_deref()
            .is_some_and(|error| error.contains("\"Docs\"")),
        "{:?}",
        workspace.error
    );
    let rename = workspace
        .inline_rename
        .as_ref()
        .expect("the editor is back");
    assert_eq!(rename.key, RowKey::Entry(0));
    assert_eq!(rename.text, "Docs");
    // It takes the keyboard again.
    native_workspace_frame(&context, &mut workspace, SIZE, 4, vec![]);
    native_workspace_frame(&context, &mut workspace, SIZE, 5, vec![]);
    assert!(context.memory(|memory| memory.has_focus(crate::rename::editor_id())));
}

#[test]
fn a_command_from_the_toolbar_or_menu_runs_after_the_typed_name_is_staged() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, _) = editing(&fixture, &context, "manual.txt");
    // Select All goes to the name field.
    workspace.dispatch_command(WorkspaceCommand::SelectAll, &context);
    assert!(workspace.inline_rename.is_some());
    workspace.dispatch_command(WorkspaceCommand::ViewFlat, &context);
    finish_job(&mut workspace);
    native_workspace_frame(&context, &mut workspace, SIZE, 3, vec![]);
    finish_job(&mut workspace);
    assert!(workspace.inline_rename.is_none());
    let expected = if cfg!(any(target_os = "macos", windows)) {
        "manual.txt"
    } else {
        "notes.txt"
    };
    assert_eq!(entry_name(&workspace, 0), expected);
    assert_eq!(workspace.view_mode, ViewMode::Flat, "the command ran");
}

#[test]
fn a_right_click_on_another_row_ends_the_edit_by_the_platform_rule() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let (mut workspace, docs) = editing(&fixture, &context, "manual.txt");
    workspace.set_native_context_menus(true);
    click_workspace(
        &context,
        &mut workspace,
        SIZE,
        docs.center(),
        egui::PointerButton::Secondary,
        3,
    );
    finish_job(&mut workspace);
    assert!(workspace.inline_rename.is_none());
    if cfg!(any(target_os = "macos", windows)) {
        // The click staged the name; no menu for a selection that could not
        // follow it yet.
        assert_eq!(entry_name(&workspace, 0), "manual.txt");
        assert!(workspace.take_context_menu().is_none());
    } else {
        assert_eq!(entry_name(&workspace, 0), "notes.txt");
        assert!(workspace.take_context_menu().is_some());
    }
}
