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
fn replacing_the_clipboard_prevents_pasting_old_archive_rows() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    workspace.selected_entries = BTreeSet::from([0]);
    workspace.selected = Some(0);
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    frames.send(&mut workspace, vec![]);
    select_folder(&mut workspace, "Archive/");
    frames.send(
        &mut workspace,
        vec![egui::Event::Paste("External text".into())],
    );
    finish_job(&mut workspace);
    assert!(staged_copies(&workspace).is_empty());
    assert!(!workspace.has_staged_edits());
    assert!(!workspace.has_clipboard_items());
    assert!(workspace.status.starts_with("Clipboard changed."));
}

#[test]
fn menu_paste_uses_the_clipboard_response_in_a_native_toolbar_window() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.set_native_toolbar_attached(true);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    workspace.selected_entries = BTreeSet::from([0]);
    workspace.selected = Some(0);
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    select_folder(&mut workspace, "Archive/");
    workspace.dispatch_command(WorkspaceCommand::Paste, &context);
    let output = frames.send(&mut workspace, vec![]);
    let commands = &output.viewport_output[&egui::ViewportId::ROOT].commands;
    assert!(
        commands
            .iter()
            .any(|command| matches!(command, egui::ViewportCommand::RequestPaste))
    );
    assert!(
        !workspace.has_staged_edits(),
        "an empty clipboard produces no Paste event"
    );
    frames.send(&mut workspace, vec![egui::Event::Paste("notes.txt".into())]);
    finish_job(&mut workspace);
    assert_eq!(staged_copies(&workspace), ["Archive/notes.txt"]);
}

#[test]
fn paste_in_the_same_frame_as_copy_only_retries_after_the_copy_shortcut() {
    for paste_after_copy in [false, true] {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let mut workspace = moving_workspace(&fixture, &context);
        let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
        workspace.selected_entries = BTreeSet::from([0]);
        workspace.selected = Some(0);
        // The window layer read the old text before this frame processed Copy.
        let mut events = vec![
            egui::Event::Copy,
            egui::Event::Paste("Previous text".into()),
        ];
        if !paste_after_copy {
            events.reverse();
        }
        let output = frames.send(&mut workspace, events);
        assert!(output.platform_output.commands.iter().any(|command| {
            matches!(command, egui::OutputCommand::CopyText(text) if text == "notes.txt")
        }));
        let requested_paste = output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .iter()
            .any(|command| matches!(command, egui::ViewportCommand::RequestPaste));
        assert_eq!(requested_paste, paste_after_copy);
        assert!(!workspace.has_staged_edits());
        frames.send(&mut workspace, vec![egui::Event::Paste("notes.txt".into())]);
        finish_job(&mut workspace);
        assert_eq!(
            staged_copies(&workspace),
            [copy_name("notes.txt", 1, false)]
        );
    }
}

#[cfg(feature = "native-capture")]
#[test]
fn copy_capture_requests_paste_once_while_waiting_for_the_clipboard() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"Documents/README.txt", b"fixture")]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.selected_entries = BTreeSet::from([0]);
    workspace.selected = Some(0);
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    select_folder(&mut workspace, "Documents/");

    for expected in [1, 0] {
        let mut output = context.run_pass(egui::RawInput::default(), |context| {
            assert!(workspace.prepare_copies_capture(context).unwrap().is_none());
        });
        let requests = output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .iter()
            .filter(|command| matches!(command, egui::ViewportCommand::RequestPaste))
            .count();
        output.textures_delta.clear();
        assert_eq!(requests, expected);
    }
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
    workspace.paste_items(Some("notes.txt"), &context);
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

    // While the last copies are selected, Paste goes to the same folder, as
    // in Finder, so the next copies take the file manager's copy names.
    let first = format!("Archive/{}", copy_name("notes.txt", 1, false));
    let second = format!("Archive/{}", copy_name("notes.txt", 2, false));
    workspace.paste_items(Some("notes.txt"), &context);
    finish_job(&mut workspace);
    workspace.paste_items(Some("notes.txt"), &context);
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
    workspace.paste_items(Some("Docs/"), &context);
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
    assert!(workspace.selected_staged.is_empty());
    assert_eq!(fs::read(&fixture.path).unwrap(), original);
}

#[test]
fn pasting_a_folder_twice_puts_the_copies_side_by_side() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    select_folder(&mut workspace, "Docs/");
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    workspace.paste_items(Some("Docs/"), &context);
    finish_job(&mut workspace);
    let first = copy_name("Docs", 1, true);
    assert_eq!(
        workspace.selected_folders,
        BTreeSet::from([format!("{first}/")])
    );
    // The selected copy is not the destination of the next Paste.
    workspace.paste_items(Some("Docs/"), &context);
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let second = copy_name("Docs", 2, true);
    let mut expected = vec![
        format!("{first}/Images/logo.png"),
        format!("{first}/guide.txt"),
        format!("{second}/Images/logo.png"),
        format!("{second}/guide.txt"),
    ];
    expected.sort();
    assert_eq!(staged_copies(&workspace), expected);

    // Once another item is selected, Paste follows the selection again.
    select_folder(&mut workspace, "Archive/");
    workspace.paste_items(Some("Docs/"), &context);
    finish_job(&mut workspace);
    assert!(
        staged_copies(&workspace).contains(&"Archive/Docs/guide.txt".to_owned()),
        "{:?}",
        staged_copies(&workspace)
    );
}

#[test]
fn listings_and_extraction_leave_out_staged_copies() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.copy_items(vec![RowKey::Entry(0)], "Archive".into(), &context);
    finish_job(&mut workspace);
    assert!(
        workspace
            .rows
            .iter()
            .any(|row| row.entry.is_some_and(|index| index >= 4)),
        "the copy has a row"
    );
    // Only the copy is selected: it has no data in the archive yet.
    let state = workspace.toolbar_state();
    assert!(!state.can_extract_selected);
    assert!(!state.can_export_listing_selection);
    workspace.dispatch_command(
        WorkspaceCommand::ExportListing {
            scope: ListingScope::CurrentView,
            format: ListingFormat::Csv,
        },
        &context,
    );
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    let prepared = workspace.listing.prepared.as_ref().expect("listing");
    let current = prepared.request(arcforge_core::archive::ListingScope::CurrentView);
    assert_eq!(current.entry_ids, [3, 0], "Archive/old.txt and notes.txt");
}

#[test]
fn an_empty_copied_folder_has_a_marked_row() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"Empty/", b""),
            (b"notes.txt", b"notes"),
            (b"Archive/old.txt", b"old"),
        ]),
    )
    .unwrap();
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.copy_items(
        vec![RowKey::Folder("Empty/".into())],
        "Archive".into(),
        &context,
    );
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(staged_copies(&workspace), ["Archive/Empty/"]);
    let document = workspace.document.clone().unwrap();
    let row = workspace
        .rows
        .iter()
        .copied()
        .find(|row| row_full_path(&document, *row) == "Archive/Empty/")
        .unwrap_or_else(|| panic!("no row for the copied folder"));
    assert_eq!(
        super::super::row_mark(&document, row, false)
            .map(|mark| mark.text)
            .as_deref(),
        Some("Copy of Empty/, written when you save")
    );
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    let output = frames.send(&mut workspace, vec![]);
    assert_eq!(added_marks(&output), 1);
}

#[test]
fn a_staged_copy_is_renamed_in_place_from_the_keyboard() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.copy_items(vec![RowKey::Entry(0)], "Archive".into(), &context);
    finish_job(&mut workspace);
    assert!(workspace.toolbar_state().can_rename);
    workspace.dispatch_command(WorkspaceCommand::RenameSelected, &context);
    assert_eq!(
        workspace.inline_rename.as_ref().map(|rename| &rename.key),
        Some(&RowKey::Staged("Archive/notes.txt".into()))
    );
    let size = egui::vec2(1300.0, 780.0);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        1,
        vec![egui::Event::Text("manual".into())],
    );
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        2,
        vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    finish_job(&mut workspace);
    assert!(workspace.error.is_none(), "{:?}", workspace.error);
    assert_eq!(staged_copies(&workspace), ["Archive/manual.txt"]);
    assert_eq!(
        workspace.selected_staged,
        BTreeSet::from(["Archive/manual.txt".to_owned()])
    );
}

#[test]
fn copy_with_selected_label_text_copies_the_text() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.copy_items(vec![RowKey::Entry(0)], "Archive".into(), &context);
    finish_job(&mut workspace);
    let mut frames = Frames::new(&context, egui::vec2(1300.0, 780.0));
    let output = frames.send(&mut workspace, vec![]);
    let note = "A copy of notes.txt. Save writes the original's compressed data unchanged.";
    let (text, _) = painted_text_rect(&output, note).expect("the inspector note");
    let press = egui::Event::PointerButton {
        pos: text.left_center(),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    };
    frames.send(
        &mut workspace,
        vec![egui::Event::PointerMoved(text.left_center()), press],
    );
    for step in 1..=4 {
        let at = text
            .left_center()
            .lerp(text.right_center(), step as f32 / 4.0);
        frames.send(&mut workspace, vec![egui::Event::PointerMoved(at)]);
    }
    frames.release_only(&mut workspace, text.right_center());
    frames.send(&mut workspace, vec![]);
    assert!(super::super::label_text_selected(&context));
    workspace.clipboard = None;
    workspace.dispatch_command(WorkspaceCommand::Copy, &context);
    assert!(!workspace.has_clipboard_items(), "macOS Edit > Copy");
    frames.send(&mut workspace, vec![egui::Event::Copy]);
    assert!(!workspace.has_clipboard_items(), "Ctrl+C");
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

/// The radius of the added-item marker on a list icon.
fn mark_radius() -> f32 {
    super::super::added_mark_radius(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(METRICS.list_icon, METRICS.list_icon),
    ))
}

/// The green circles of the added-item marker.
fn added_marks(output: &egui::FullOutput) -> usize {
    fn count(shape: &egui::epaint::Shape) -> usize {
        match shape {
            egui::epaint::Shape::Circle(circle)
                if circle.radius == mark_radius() && circle.fill == Palette::LIGHT.added =>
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
