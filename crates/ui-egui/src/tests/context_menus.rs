//! The row and empty-area context menus (#162), drawn by egui or handed to
//! a native shell.

use super::*;
use crate::row_menu::{INFO_TITLE, MenuCommand, MenuEntry};

/// A menu title as this platform writes it: Windows in sentence case
/// (#502).
fn shown(title: &str) -> String {
    crate::new_archive::platform_case(title)
}

fn titles(entries: &[MenuEntry]) -> Vec<&str> {
    entries
        .iter()
        .map(|entry| match entry {
            MenuEntry::Item { title, .. } | MenuEntry::Submenu { title, .. } => title.as_str(),
            MenuEntry::Separator => "-",
        })
        .collect()
}

#[test]
fn a_right_click_below_the_rows_clears_the_selection_and_offers_folder_commands() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.select_row(0, egui::Modifiers::NONE);
    let size = egui::vec2(1300.0, 780.0);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let list = workspace.list_rect.expect("the list was drawn");
    let output = click_workspace(
        &context,
        &mut workspace,
        size,
        list.left_bottom() + egui::vec2(40.0, -40.0),
        egui::PointerButton::Secondary,
        1,
    );
    assert_eq!(workspace.selection_count(), 0);
    for title in [
        "New Folder",
        "Paste",
        "Extract All…",
        "Select All",
        "as Outline",
        "as List",
        INFO_TITLE,
    ] {
        let title = shown(title);
        assert!(painted_text_rect(&output, &title).is_some(), "{title}");
    }
    assert!(painted_text_rect(&output, &shown("Delete Selected")).is_none());
}

#[test]
fn a_native_shell_takes_the_menu_once_and_its_answer_runs_the_command() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    workspace.select_row(0, egui::Modifiers::NONE);
    let size = egui::vec2(1300.0, 780.0);
    let output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let (label, _) = painted_text_rect(&output, "notes.txt").expect("file row");
    let output = click_workspace(
        &context,
        &mut workspace,
        size,
        label.center(),
        egui::PointerButton::Secondary,
        1,
    );
    assert!(
        painted_text_rect(&output, &shown("Open in Default App")).is_none(),
        "a native shell draws the menu, not egui"
    );
    let menu = workspace.take_context_menu().expect("a menu request");
    assert!(workspace.take_context_menu().is_none(), "taken once");
    let entries = titles(&menu.entries);
    // A file whose name is not an archive's can still be tried as one
    // (#54).
    assert_eq!(
        &entries[..4],
        [
            shown("Open in Default App"),
            shown("Open as Archive"),
            shown("Preview"),
            "-".into()
        ]
    );
    assert!(label.expand(4.0).contains(menu.anchor), "{:?}", menu.anchor);
    let delete = menu
        .entries
        .iter()
        .position(|entry| {
            matches!(
                entry,
                MenuEntry::Item {
                    title,
                    ..
                } if *title == shown("Delete Selected")
            )
        })
        .unwrap();
    workspace.answer_context_menu(Some(delete), &context);
    finish_job(&mut workspace);
    assert!(
        workspace.toolbar_state().dirty,
        "Delete Selected staged a deletion"
    );
}

#[test]
fn preview_from_the_row_context_menu_opens_the_detached_window() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    workspace.show_inspector = false;
    workspace.select_row(0, egui::Modifiers::NONE);
    let size = egui::vec2(1300.0, 780.0);
    let output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let (label, _) = painted_text_rect(&output, "notes.txt").expect("file row");
    click_workspace(
        &context,
        &mut workspace,
        size,
        label.center(),
        egui::PointerButton::Secondary,
        1,
    );
    let menu = workspace
        .take_context_menu()
        .expect("a native menu request");
    let preview = menu
        .entries
        .iter()
        .position(|entry| matches!(entry, MenuEntry::Item { title, enabled: true, .. } if title == "Preview"))
        .expect("an enabled Preview item");
    workspace.answer_context_menu(Some(preview), &context);

    assert_eq!(
        workspace.preview_window_title().as_deref(),
        Some("notes.txt — Preview")
    );
    assert!(
        !workspace.show_inspector,
        "Preview leaves the inspector closed"
    );
}

#[test]
fn a_native_answer_after_the_archive_changed_is_ignored() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    workspace.select_row(0, egui::Modifiers::NONE);
    let document = workspace.document.clone().unwrap();
    let row = row_key(&document, workspace.rows[0]);
    let entries = workspace.row_menu(&document, &row);
    workspace.open_context_menu(entries, egui::pos2(10.0, 10.0));
    let menu = workspace.take_context_menu().unwrap();
    workspace.generation += 1;
    let delete = menu
        .entries
        .iter()
        .position(|entry| {
            matches!(
                entry,
                MenuEntry::Item {
                    title,
                    ..
                } if *title == shown("Delete Selected")
            )
        })
        .unwrap();
    workspace.answer_context_menu(Some(delete), &context);
    assert!(!workspace.toolbar_state().dirty);
    assert!(workspace.context_menu.is_none());
}

#[test]
fn shortcuts_match_the_menu_bar_on_this_platform() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let workspace = moving_workspace(&fixture, &context);
    let shortcut = |title: &str| {
        workspace
            .background_menu()
            .into_iter()
            .find_map(|entry| match entry {
                MenuEntry::Item {
                    title: found,
                    shortcut,
                    ..
                } if found == shown(title) => Some(shortcut),
                _ => None,
            })
    };
    assert_eq!(
        shortcut("New Folder").flatten(),
        Some(egui::KeyboardShortcut::new(
            egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
            egui::Key::N
        ))
    );
    // Extract All has Command-R only in the macOS menu bar.
    assert_eq!(
        shortcut("Extract All…").flatten().is_some(),
        cfg!(target_os = "macos")
    );
    let checked: Vec<_> = workspace
        .background_menu()
        .into_iter()
        .filter_map(|entry| match entry {
            MenuEntry::Item {
                title,
                checked: Some(true),
                ..
            } => Some(title),
            _ => None,
        })
        .collect();
    assert_eq!(checked, [shown("as Outline")]);
}

#[test]
fn add_items_appear_in_folder_and_background_menus_only_when_available() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    assert!(workspace.can_add());
    let document = workspace.document.clone().unwrap();
    let folder = workspace
        .rows
        .iter()
        .position(|row| matches!(row_key(&document, *row), RowKey::Folder(_)))
        .expect("a folder row");
    workspace.select_row(folder, egui::Modifiers::NONE);
    let row = row_key(&document, workspace.rows[folder]);
    for menu in [
        workspace.background_menu(),
        workspace.row_menu(&document, &row),
    ] {
        assert!(titles(&menu).contains(&shown("Add Files…").as_str()));
        assert!(titles(&menu).contains(&shown("Add Folder…").as_str()));
        let submenu = menu.iter().find_map(|entry| match entry {
            MenuEntry::Submenu { title, entries, .. } if *title == shown("Update from Disk") => {
                Some(entries)
            }
            _ => None,
        });
        assert!(titles(submenu.unwrap()).contains(&shown("Synchronize Folder…").as_str()));
    }
    workspace.source_changed = true;
    assert!(!titles(&workspace.background_menu()).contains(&shown("Add Files…").as_str()));
}

#[test]
fn a_file_with_a_provisional_name_can_be_opened_as_a_double_click_can() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = super::staged_changes::three_entry_workspace(
        &fixture,
        &context,
        &[(b"S\x9bren.txt", b"legacy"), (b"plain.txt", b"ascii")],
    );
    let document = workspace.document.clone().unwrap();
    let legacy = workspace
        .rows
        .iter()
        .position(|row| row_key(&document, *row) == RowKey::Entry(0))
        .unwrap();
    workspace.select_row(legacy, egui::Modifiers::NONE);
    let row = row_key(&document, workspace.rows[legacy]);
    let open = workspace
        .row_menu(&document, &row)
        .into_iter()
        .find_map(|entry| match entry {
            MenuEntry::Item { title, enabled, .. } if title == shown("Open in Default App") => {
                Some(enabled)
            }
            _ => None,
        });
    assert_eq!(open, Some(true));
}

#[test]
fn the_drawn_menu_follows_the_arrow_keys_and_runs_the_item_on_return() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let size = egui::vec2(1300.0, 780.0);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let entries = workspace.background_menu();
    workspace.open_context_menu(entries, egui::pos2(300.0, 300.0));
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    // The input commands are enabled. Paste stays disabled when the
    // collection is empty, so the highlight skips it.
    let mut enabled_items = vec!["New Folder"];
    if cfg!(not(target_os = "macos")) {
        enabled_items.extend(["New Archive…", "Portable Cleanup…"]);
    }
    enabled_items.extend([
        "Add Files…",
        "Add Folder…",
        "Update from Disk",
        "Extract All…",
        "Select All",
    ]);
    let enter_frame = u32::try_from(enabled_items.len()).unwrap() + 2;
    for (index, expected) in enabled_items.into_iter().enumerate() {
        let frame = u32::try_from(index).unwrap() + 2;
        native_workspace_frame(
            &context,
            &mut workspace,
            size,
            frame,
            vec![key(egui::Key::ArrowDown)],
        );
        let pending = workspace.drawn_menu.as_ref().expect("still open");
        let focus = pending.focus.expect("an item is highlighted");
        assert_eq!(titles(&pending.menu.entries)[focus], shown(expected));
    }
    assert_eq!(workspace.selection_count(), 0);
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        enter_frame,
        vec![key(egui::Key::Enter)],
    );
    assert!(workspace.drawn_menu.is_none());
    assert_eq!(workspace.selection_count(), workspace.rows.len());
}

#[test]
fn a_tall_drawn_menu_reveals_its_last_command_to_the_keyboard_and_wheel() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = moving_workspace(&fixture, &context);
    let size = egui::vec2(520.0, 280.0);
    let first = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let header = first
        .platform_output
        .accesskit_update
        .unwrap()
        .nodes
        .into_iter()
        .find(|(_, node)| {
            node.role() == egui::accesskit::Role::ColumnHeader && node.label() == Some("Name")
        })
        .expect("the Name heading")
        .0;
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        0,
        vec![egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Focus,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: header,
                data: None,
            },
        )],
    );
    assert_eq!(
        context
            .memory(|memory| memory.focused())
            .map(|id| id.accesskit_id()),
        Some(header)
    );
    let mut entries = (1..=16)
        .map(|index| MenuEntry::Item {
            title: format!("Test menu command {index}"),
            enabled: true,
            checked: None,
            radio: false,
            shortcut: None,
            command: MenuCommand::Workspace(WorkspaceCommand::ToggleInspector),
        })
        .collect::<Vec<_>>();
    let last = "Select all entries from the menu";
    entries.push(MenuEntry::Item {
        title: last.into(),
        enabled: true,
        checked: None,
        radio: false,
        shortcut: None,
        command: MenuCommand::Workspace(WorkspaceCommand::SelectAll),
    });
    let anchor = egui::pos2(45.0, 70.0);
    let visible_text = |output: &egui::FullOutput, title| {
        painted_text_rect(output, title)
            .filter(|(rect, clip)| clip.contains_rect(*rect))
            .map(|(rect, _)| rect.center())
    };
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };

    workspace.open_context_menu(entries[..1].to_vec(), anchor);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        1,
        vec![key(egui::Key::Escape)],
    );
    workspace.open_context_menu(entries.clone(), anchor);
    let opened = native_workspace_frame(&context, &mut workspace, size, 2, vec![]);
    assert!(visible_text(&opened, "Test menu command 5").is_some());
    assert!(visible_text(&opened, last).is_none());
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        3,
        vec![key(egui::Key::ArrowUp)],
    );
    let focus = native_workspace_frame(&context, &mut workspace, size, 4, vec![]);
    assert!(
        visible_text(&focus, last).is_some(),
        "wrapping up reveals the focused command"
    );
    let tree = focus.platform_output.accesskit_update.unwrap();
    let command = tree
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(last))
        .unwrap()
        .0;
    assert_eq!(
        tree.focus, command,
        "keyboard highlight must expose the same focus to assistive technology"
    );
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        5,
        vec![key(egui::Key::Enter)],
    );
    assert!(workspace.drawn_menu.is_none());
    assert_eq!(
        context
            .memory(|memory| memory.focused())
            .map(|id| id.accesskit_id()),
        Some(header)
    );
    assert_eq!(workspace.selection_count(), workspace.rows.len());

    workspace.clear_selection();
    workspace.open_context_menu(entries, anchor);
    native_workspace_frame(&context, &mut workspace, size, 6, vec![]);
    let reopened = native_workspace_frame(&context, &mut workspace, size, 7, vec![]);
    assert!(
        visible_text(&reopened, last).is_none(),
        "a newly opened menu starts at the top"
    );
    let pointer = visible_text(&reopened, "Test menu command 2").expect("first page of the menu");
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        8,
        vec![egui::Event::PointerMoved(pointer)],
    );
    for frame in 9..16 {
        native_workspace_frame(
            &context,
            &mut workspace,
            size,
            frame,
            vec![egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -180.0),
                phase: egui::TouchPhase::Move,
                modifiers: egui::Modifiers::NONE,
                source: egui::MouseWheelSource::Trackpad,
            }],
        );
    }
    let scrolled = native_workspace_frame(&context, &mut workspace, size, 16, vec![]);
    let target = visible_text(&scrolled, last).expect("wheel scroll reveals the last command");
    pointer_frame(&context, &mut workspace, size, 17, target, None);
    let outside = egui::pos2(size.x - 2.0, size.y - 2.0);
    pointer_frame(&context, &mut workspace, size, 18, outside, None);
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        19,
        vec![key(egui::Key::Enter)],
    );
    assert!(
        workspace.drawn_menu.is_some(),
        "leaving the menu clears pointer focus"
    );
    assert_eq!(workspace.selection_count(), 0);
    let button = egui::PointerButton::Primary;
    pointer_frame(
        &context,
        &mut workspace,
        size,
        20,
        target,
        Some((button, true)),
    );
    pointer_frame(
        &context,
        &mut workspace,
        size,
        21,
        target,
        Some((button, false)),
    );
    assert!(
        workspace.drawn_menu.is_none(),
        "the revealed command accepts a pointer click"
    );
    assert_eq!(workspace.selection_count(), workspace.rows.len());
}

#[test]
fn escape_dismisses_the_drawn_menu_without_running_anything() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let size = egui::vec2(1300.0, 780.0);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let entries = workspace.background_menu();
    workspace.open_context_menu(entries, egui::pos2(300.0, 300.0));
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        2,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(workspace.drawn_menu.is_none());
    assert!(!workspace.toolbar_state().dirty);
}

#[test]
fn a_keyboard_menu_for_a_focused_column_header_keeps_the_file_selection() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    let size = egui::vec2(900.0, 660.0);
    let output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let file = painted_text_rect(&output, "notes.txt")
        .expect("archive entry")
        .0;
    click_workspace(
        &context,
        &mut workspace,
        size,
        file.center(),
        egui::PointerButton::Primary,
        1,
    );
    finish_job(&mut workspace);
    let original_selection = workspace.selected_entries.clone();
    assert_eq!(original_selection.len(), 1);
    context.enable_accesskit();
    let output = native_workspace_frame(&context, &mut workspace, size, 4, vec![]);
    let header = painted_text_rect(&output, "Name")
        .expect("Name column header")
        .0;
    let (header_node, _) = output
        .platform_output
        .accesskit_update
        .expect("accessibility tree")
        .nodes
        .into_iter()
        .find(|(_, node)| {
            node.role() == egui::accesskit::Role::ColumnHeader && node.label() == Some("Name")
        })
        .expect("accessible Name header");
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        5,
        vec![egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Focus,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: header_node,
                data: None,
            },
        )],
    );
    let header_focus = context
        .memory(|memory| memory.focused())
        .expect("focused header");
    assert_eq!(header_focus.accesskit_id(), header_node);
    let original_columns = workspace.column_mask;

    let press = |workspace: &mut ArchiveWorkspace, frame, key, modifiers| {
        native_workspace_frame_with(
            &context,
            workspace,
            size,
            frame,
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            modifiers,
        )
    };
    for (frame, key, modifiers, activate) in [
        (9, egui::Key::F10, egui::Modifiers::SHIFT, false),
        (11, egui::Key::Menu, egui::Modifiers::NONE, true),
    ] {
        press(&mut workspace, frame, key, modifiers);
        let menu = workspace
            .take_context_menu()
            .expect("the column settings menu");
        let menu_titles = titles(&menu.entries);
        assert!(
            menu_titles.contains(&shown("Auto Size Columns").as_str()),
            "opened {menu_titles:?}"
        );
        assert!(!menu_titles.contains(&shown("Delete Selected").as_str()));
        assert!(menu.anchor.y >= header.bottom());
        let choice = activate.then(|| {
            menu_titles
                .iter()
                .position(|title| *title == "Packed")
                .expect("Packed column command")
        });
        workspace.answer_context_menu(choice, &context);
        native_workspace_frame(&context, &mut workspace, size, frame + 1, vec![]);
        assert_eq!(
            context.memory(|memory| memory.focused()),
            Some(header_focus)
        );
        assert_eq!(workspace.selected_entries, original_selection);
    }
    let packed = original_columns ^ Column::Packed.bit();
    assert_eq!(workspace.column_mask, packed);

    workspace.set_native_context_menus(false);
    let none = egui::Modifiers::NONE;
    let sort = workspace.list_order.sort;
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        13,
        vec![egui::Event::PointerMoved(
            header.left_bottom() + egui::vec2(80.0, 130.0),
        )],
    );
    press(&mut workspace, 14, egui::Key::Menu, none);
    native_workspace_frame(&context, &mut workspace, size, 15, vec![]);
    assert_eq!(
        workspace.drawn_menu.as_ref().expect("drawn menu").focus,
        Some(0),
        "the stationary pointer does not change the first keyboard target"
    );
    press(&mut workspace, 16, egui::Key::Escape, none);
    assert!(workspace.drawn_menu.is_none());
    assert_eq!(
        context.memory(|memory| memory.focused()),
        Some(header_focus)
    );
    press(&mut workspace, 17, egui::Key::Menu, none);
    press(&mut workspace, 18, egui::Key::ArrowUp, none);
    press(&mut workspace, 19, egui::Key::Enter, none);
    assert!(workspace.drawn_menu.is_none());
    assert_eq!(workspace.column_mask, packed ^ Column::Method.bit());
    assert_eq!(
        workspace.list_order.sort, sort,
        "Enter activated only the menu item"
    );
    assert_eq!(workspace.selected_entries, original_selection);
    assert_eq!(
        context.memory(|memory| memory.focused()),
        Some(header_focus)
    );
}

#[test]
fn a_keyboard_menu_for_a_selected_row_out_of_view_opens_at_the_top_of_the_list() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    let size = egui::vec2(1300.0, 780.0);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let list = workspace.list_rect.expect("the list was drawn");
    workspace.select_row(0, egui::Modifiers::NONE);
    // The rectangle a row had before it scrolled out of the list.
    let stale = egui::Rect::from_min_size(
        list.left_bottom() + egui::vec2(0.0, 400.0),
        egui::vec2(200.0, 24.0),
    );
    workspace.selected_row_rect = Some(stale);
    let menu_key = egui::Event::Key {
        key: egui::Key::Menu,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    // Draw no rows this frame by handing the key to the handler directly.
    context.begin_pass(egui::RawInput {
        events: vec![menu_key],
        ..Default::default()
    });
    workspace.keyboard_context_menu(&context, None);
    context.end_pass().textures_delta.clear();
    let menu = workspace.take_context_menu().expect("the row menu");
    assert!(titles(&menu.entries).contains(&shown("Delete Selected").as_str()));
    assert!(list.contains(menu.anchor), "{:?} in {list:?}", menu.anchor);
}

#[test]
fn keyboard_context_menu_targets_the_focused_files_row() {
    let fixture = Fixture::new(b"guide.txt");
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    workspace.show_sidebar = true;
    workspace.favorites_rows = vec![
        FavoritesRow {
            root_id: egui::Id::NULL,
            path: fixture.path.parent().unwrap().to_owned(),
            label: "Sample Folder".into(),
            depth: 0,
            kind: FavoritesRowKind::Directory {
                expanded: true,
                count: Some(1),
            },
            status: None,
        },
        FavoritesRow {
            root_id: egui::Id::NULL,
            path: fixture.path.clone(),
            label: "Sample Archive".into(),
            depth: 1,
            kind: FavoritesRowKind::Archive,
            status: None,
        },
    ];
    let alias_id = egui::Id::unique("alias location");
    let mut alias_rows = workspace.favorites_rows.clone();
    alias_rows[0].label = "Alias Folder".into();
    for row in &mut alias_rows {
        row.root_id = alias_id;
    }
    workspace.favorites_rows.extend(alias_rows);
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    let generation = workspace.generation;
    let size = egui::vec2(1280.0, 620.0);
    let initial = native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let nodes = initial.platform_output.accesskit_update.unwrap().nodes;
    let archive_ids: Vec<_> = nodes
        .iter()
        .filter(|(_, node)| {
            node.role() == egui::accesskit::Role::TreeItem && node.label() == Some("Sample Archive")
        })
        .map(|(id, node)| {
            if cfg!(target_os = "macos") {
                assert_eq!(node.toggled(), None, "a toggle masks the name in AppKit");
                assert_eq!(
                    node.is_selected(),
                    None,
                    "AppKit turns AX selection into a click"
                );
            }
            id
        })
        .collect();
    assert_eq!(archive_ids.len(), 2);
    assert_ne!(archive_ids[0], archive_ids[1]);

    for (frame, label, title, key, modifiers) in [
        (
            2,
            "Sample Folder",
            "Show Archive Count",
            egui::Key::F10,
            egui::Modifiers::SHIFT,
        ),
        (
            5,
            "Sample Archive",
            "Show Archive Info",
            egui::Key::Menu,
            egui::Modifiers::NONE,
        ),
    ] {
        let (row, _) = nodes
            .iter()
            .find(|(_, node)| {
                node.role() == egui::accesskit::Role::TreeItem && node.label() == Some(label)
            })
            .expect("rendered Files row");
        native_workspace_frame(
            &context,
            &mut workspace,
            size,
            frame,
            vec![egui::Event::AccessKitActionRequest(
                egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Focus,
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node: *row,
                    data: None,
                },
            )],
        );
        // The Files tree takes the focus and follows the row inside it (#707).
        let focused = context
            .memory(|memory| memory.focused())
            .expect("focused Files tree");
        assert_eq!(focused, crate::pane_focus::Pane::Files.id());
        let output = native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
        let update = output.platform_output.accesskit_update.unwrap();
        let pane = update
            .nodes
            .iter()
            .find(|(id, _)| *id == focused.accesskit_id())
            .map(|(_, node)| node)
            .expect("Files pane node");
        assert_eq!(pane.active_descendant(), Some(*row));
        // A refresh can move the focused row before the shortcut arrives.
        workspace.favorites_rows.rotate_left(1);
        native_workspace_frame_with(
            &context,
            &mut workspace,
            size,
            frame + 1,
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            modifiers,
        );

        let menu = workspace
            .take_context_menu()
            .expect("keyboard menu for Files row");
        let item = menu.entries.iter().position(|entry| {
            matches!(entry, MenuEntry::Item { title: entry_title, enabled: true, .. } if *entry_title == shown(title))
        }).expect("focused Files row action");
        assert_eq!(workspace.selection_count(), 1);
        workspace.answer_context_menu((key == egui::Key::Menu).then_some(item), &context);
        assert_eq!(context.memory(|memory| memory.focused()), Some(focused));
        assert_eq!(workspace.generation, generation);
        assert_eq!(
            workspace.selection_count(),
            usize::from(key != egui::Key::Menu)
        );
    }

    // In the drawn menu, Return chooses Reveal. It must not also invoke
    // the focused archive row's default action and clear its selection.
    workspace.set_native_context_menus(false);
    workspace.set_desktop(Arc::new(super::open_failure::Shown::default()));
    workspace.select_row_key(&RowKey::Entry(0), egui::Modifiers::NONE, &context);
    finish_job(&mut workspace);
    for (frame, key) in [(8, egui::Key::Menu), (9, egui::Key::Enter)] {
        native_workspace_frame(
            &context,
            &mut workspace,
            size,
            frame,
            vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(workspace.drawn_menu_open(), key == egui::Key::Menu);
        assert_eq!(workspace.selection_count(), 1);
    }
}

#[test]
fn shift_f10_and_the_menu_key_open_the_archive_menu_for_the_current_selection() {
    for (key, modifiers) in [
        (egui::Key::F10, egui::Modifiers::SHIFT),
        (egui::Key::Menu, egui::Modifiers::NONE),
    ] {
        for (selected, expected_item) in [(true, "Delete Selected"), (false, "Select All")] {
            let fixture = Fixture::new(b"unused.txt");
            let context = egui::Context::default();
            let mut workspace = moving_workspace(&fixture, &context);
            workspace.set_native_context_menus(true);
            if selected {
                workspace.select_row(0, egui::Modifiers::NONE);
            }
            let size = egui::vec2(1300.0, 780.0);
            native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
            native_workspace_frame_with(
                &context,
                &mut workspace,
                size,
                1,
                vec![egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
                modifiers,
            );
            let menu = workspace
                .take_context_menu()
                .unwrap_or_else(|| panic!("{key:?} opens the archive menu"));
            assert!(titles(&menu.entries).contains(&shown(expected_item).as_str()));
            workspace.answer_context_menu(None, &context);
            assert_eq!(workspace.selection_count(), usize::from(selected));
        }
    }
}

fn pointer_frame(
    context: &egui::Context,
    workspace: &mut ArchiveWorkspace,
    size: egui::Vec2,
    frame: u32,
    pos: egui::Pos2,
    button: Option<(egui::PointerButton, bool)>,
) -> egui::FullOutput {
    let mut events = vec![egui::Event::PointerMoved(pos)];
    if let Some((button, pressed)) = button {
        events.push(egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    native_workspace_frame(context, workspace, size, frame, events)
}

#[test]
fn the_menu_opens_on_the_press_on_macos_and_linux_and_on_the_release_on_windows() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    let size = egui::vec2(1300.0, 780.0);
    let output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let (label, _) = painted_text_rect(&output, "notes.txt").expect("file row");
    let secondary = egui::PointerButton::Secondary;
    pointer_frame(
        &context,
        &mut workspace,
        size,
        1,
        label.center(),
        Some((secondary, true)),
    );
    let on_press = workspace.take_context_menu();
    assert_eq!(on_press.is_some(), !cfg!(windows));
    pointer_frame(
        &context,
        &mut workspace,
        size,
        2,
        label.center(),
        Some((secondary, false)),
    );
    let on_release = workspace.take_context_menu();
    assert_eq!(on_release.is_some(), cfg!(windows));
}

/// Opens the drawn menu for the empty area with a secondary press at
/// frame 1 and returns the press point and the "Select All" item's centre.
fn press_drawn_background_menu(
    context: &egui::Context,
    workspace: &mut ArchiveWorkspace,
    size: egui::Vec2,
) -> (egui::Pos2, egui::Pos2) {
    native_workspace_frame(context, workspace, size, 0, vec![]);
    let list = workspace.list_rect.expect("the list was drawn");
    let press = list.left_bottom() + egui::vec2(40.0, -200.0);
    let secondary = egui::PointerButton::Secondary;
    pointer_frame(context, workspace, size, 1, press, Some((secondary, true)));
    let output = pointer_frame(context, workspace, size, 2, press, None);
    let (select_all, _) = painted_text_rect(&output, &shown("Select All")).expect("the drawn menu");
    (press, select_all.center())
}

fn select_all_index(workspace: &ArchiveWorkspace) -> usize {
    workspace
        .drawn_menu
        .as_ref()
        .expect("the drawn menu is open")
        .menu
        .entries
        .iter()
        .position(|entry| {
            matches!(
                entry,
                MenuEntry::Item {
                    title,
                    ..
                } if *title == shown("Select All")
            )
        })
        .expect("Select All")
}

#[test]
fn a_press_dragged_onto_a_drawn_item_highlights_it_and_a_late_release_chooses_it() {
    if cfg!(windows) {
        // Windows opens the menu on the release.
        return;
    }
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let size = egui::vec2(1300.0, 780.0);
    let (_, select_all) = press_drawn_background_menu(&context, &mut workspace, size);
    let index = select_all_index(&workspace);
    // Frames are 0.1 s apart: the release comes 0.9 s after the press.
    for frame in 3..10 {
        pointer_frame(&context, &mut workspace, size, frame, select_all, None);
    }
    assert_eq!(
        workspace.drawn_menu.as_ref().and_then(|menu| menu.focus),
        Some(index),
        "the item under the held button is highlighted"
    );
    let secondary = egui::PointerButton::Secondary;
    pointer_frame(
        &context,
        &mut workspace,
        size,
        10,
        select_all,
        Some((secondary, false)),
    );
    assert!(workspace.drawn_menu.is_none(), "the release chose an item");
    assert_eq!(workspace.selection_count(), workspace.rows.len());
}

#[test]
fn a_quick_release_leaves_the_drawn_menu_open_even_over_an_item() {
    if cfg!(windows) {
        return;
    }
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let size = egui::vec2(1300.0, 780.0);
    let (_, select_all) = press_drawn_background_menu(&context, &mut workspace, size);
    // A right-click that drifts onto an item, released 0.2 s after the press.
    let secondary = egui::PointerButton::Secondary;
    pointer_frame(
        &context,
        &mut workspace,
        size,
        3,
        select_all,
        Some((secondary, false)),
    );
    let output = native_workspace_frame(&context, &mut workspace, size, 4, vec![]);
    assert!(workspace.drawn_menu.is_some());
    assert!(painted_text_rect(&output, &shown("Select All")).is_some());
    assert_eq!(workspace.selection_count(), 0, "nothing ran");
}

#[test]
fn a_late_release_outside_the_drawn_menu_closes_it() {
    if cfg!(windows) {
        return;
    }
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let size = egui::vec2(1300.0, 780.0);
    let (press, _) = press_drawn_background_menu(&context, &mut workspace, size);
    let away = press - egui::vec2(20.0, 20.0);
    for frame in 3..10 {
        pointer_frame(&context, &mut workspace, size, frame, away, None);
    }
    let secondary = egui::PointerButton::Secondary;
    pointer_frame(
        &context,
        &mut workspace,
        size,
        10,
        away,
        Some((secondary, false)),
    );
    assert!(workspace.drawn_menu.is_none());
    assert_eq!(workspace.selection_count(), 0, "nothing ran");
}

#[test]
fn the_drawn_menu_takes_the_keyboard() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let size = egui::vec2(1300.0, 780.0);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let list = workspace.list_rect.expect("the list was drawn");
    click_workspace(
        &context,
        &mut workspace,
        size,
        list.left_bottom() + egui::vec2(40.0, -200.0),
        egui::PointerButton::Secondary,
        1,
    );
    assert!(workspace.drawn_menu.is_some());
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        4,
        vec![key(egui::Key::A, egui::Modifiers::COMMAND)],
    );
    assert_eq!(workspace.selection_count(), 0, "Select All did not run");
    assert!(workspace.drawn_menu.is_some());
}

#[test]
fn a_menu_opened_on_another_row_ends_the_inline_rename() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    let size = egui::vec2(1300.0, 780.0);
    let output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let (label, _) = painted_text_rect(&output, "notes.txt").expect("file row");
    let document = workspace.document.clone().unwrap();
    let other = workspace
        .rows
        .iter()
        .position(|row| {
            !matches!(row_key(&document, *row), RowKey::Entry(id)
                if document.entry(id).is_some_and(|entry| entry.name.display == "notes.txt"))
        })
        .unwrap();
    workspace.select_row(other, egui::Modifiers::NONE);
    workspace.begin_inline_rename(&context);
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    assert!(workspace.inline_rename.is_some());
    let secondary = egui::PointerButton::Secondary;
    pointer_frame(
        &context,
        &mut workspace,
        size,
        2,
        label.center(),
        Some((secondary, true)),
    );
    pointer_frame(
        &context,
        &mut workspace,
        size,
        3,
        label.center(),
        Some((secondary, false)),
    );
    assert!(workspace.inline_rename.is_none());
    let menu = workspace.take_context_menu().expect("a menu request");
    assert!(
        menu.entries.iter().any(|entry| matches!(
            entry,
            MenuEntry::Item {
                title,
                enabled: true,
                ..
            } if title == "Rename…"
        )),
        "the clicked row can be renamed"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn a_control_click_below_the_rows_opens_the_folder_menu_on_macos() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    let size = egui::vec2(1300.0, 780.0);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let list = workspace.list_rect.expect("the list was drawn");
    let pos = list.left_bottom() + egui::vec2(40.0, -200.0);
    native_workspace_frame_with(
        &context,
        &mut workspace,
        size,
        1,
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::CTRL,
            },
        ],
        egui::Modifiers::CTRL,
    );
    let menu = workspace.take_context_menu().expect("a menu request");
    assert_eq!(titles(&menu.entries)[0], shown("New Folder"));
}

#[test]
fn a_release_where_the_menu_opened_keeps_it_open() {
    if cfg!(windows) {
        return;
    }
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let size = egui::vec2(1300.0, 780.0);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let list = workspace.list_rect.expect("the list was drawn");
    let press = list.left_bottom() + egui::vec2(40.0, -200.0);
    let secondary = egui::PointerButton::Secondary;
    pointer_frame(
        &context,
        &mut workspace,
        size,
        1,
        press,
        Some((secondary, true)),
    );
    pointer_frame(
        &context,
        &mut workspace,
        size,
        2,
        press,
        Some((secondary, false)),
    );
    let output = native_workspace_frame(&context, &mut workspace, size, 3, vec![]);
    assert!(workspace.drawn_menu.is_some());
    assert!(painted_text_rect(&output, &shown("Select All")).is_some());
}

#[test]
fn a_secondary_drag_from_a_row_does_not_move_it() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    let size = egui::vec2(1300.0, 780.0);
    let output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let (label, _) = painted_text_rect(&output, "notes.txt").expect("file row");
    let secondary = egui::PointerButton::Secondary;
    pointer_frame(
        &context,
        &mut workspace,
        size,
        1,
        label.center(),
        Some((secondary, true)),
    );
    for (frame, offset) in [(2, 20.0), (3, 60.0), (4, 120.0)] {
        pointer_frame(
            &context,
            &mut workspace,
            size,
            frame,
            label.center() + egui::vec2(0.0, offset),
            None,
        );
        assert!(
            !egui::DragAndDrop::has_any_payload(&context),
            "frame {frame}"
        );
    }
}

#[test]
fn a_right_click_outside_the_selection_rings_the_row_on_macos_and_selects_it_elsewhere() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    let size = egui::vec2(1300.0, 780.0);
    let output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let document = workspace.document.clone().unwrap();
    let notes = workspace
        .rows
        .iter()
        .position(|row| {
            matches!(row_key(&document, *row), RowKey::Entry(id)
                if document.entry(id).is_some_and(|entry| entry.name.display == "notes.txt"))
        })
        .unwrap();
    let other = (0..workspace.rows.len())
        .find(|index| *index != notes)
        .unwrap();
    workspace.select_row(other, egui::Modifiers::NONE);
    let selected = row_key(&document, workspace.rows[other]);
    let notes_key = row_key(&document, workspace.rows[notes]);
    let (label, _) = painted_text_rect(&output, "notes.txt").expect("file row");
    click_workspace(
        &context,
        &mut workspace,
        size,
        label.center(),
        egui::PointerButton::Secondary,
        1,
    );
    let menu = workspace.take_context_menu().expect("a menu request");
    assert_eq!(
        titles(&menu.entries)[0],
        shown("Open in Default App"),
        "the clicked file's menu"
    );
    if cfg!(target_os = "macos") {
        assert!(workspace.row_selected(&selected) && workspace.selection_count() == 1);
        assert_eq!(workspace.menu_target(), Some(&notes_key));
    } else {
        assert!(workspace.row_selected(&notes_key) && workspace.selection_count() == 1);
        assert_eq!(workspace.menu_target(), None);
    }
    // The chosen command acts on the clicked row alone.
    let delete = menu
        .entries
        .iter()
        .position(|entry| {
            matches!(
                entry,
                MenuEntry::Item {
                    title,
                    ..
                } if *title == shown("Delete Selected")
            )
        })
        .unwrap();
    workspace.answer_context_menu(Some(delete), &context);
    finish_job(&mut workspace);
    assert!(workspace.toolbar_state().dirty);
    assert_eq!(workspace.menu_target(), None);
    let document = workspace.document.clone().unwrap();
    assert!(
        !workspace
            .rows
            .iter()
            .any(|row| row_key(&document, *row) == notes_key),
        "notes.txt was deleted"
    );
    assert!(
        workspace
            .rows
            .iter()
            .any(|row| row_key(&document, *row) == selected),
        "the other selected item was kept"
    );
}

#[test]
fn a_dismissed_macos_menu_leaves_the_selection_as_it_was() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    let size = egui::vec2(1300.0, 780.0);
    let output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    workspace.select_row(0, egui::Modifiers::NONE);
    let document = workspace.document.clone().unwrap();
    let first = row_key(&document, workspace.rows[0]);
    let (label, _) = painted_text_rect(&output, "notes.txt").expect("file row");
    click_workspace(
        &context,
        &mut workspace,
        size,
        label.center(),
        egui::PointerButton::Secondary,
        1,
    );
    workspace.take_context_menu().expect("a menu request");
    workspace.answer_context_menu(None, &context);
    assert_eq!(workspace.menu_target(), None);
    if cfg!(target_os = "macos") {
        assert!(workspace.row_selected(&first) && workspace.selection_count() == 1);
    }
}

#[test]
fn no_row_tooltip_shows_under_an_open_context_menu() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    let size = egui::vec2(1300.0, 780.0);
    let output = native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    let (label, _) = painted_text_rect(&output, "notes.txt").expect("file row");
    click_workspace(
        &context,
        &mut workspace,
        size,
        label.center(),
        egui::PointerButton::Secondary,
        1,
    );
    workspace.take_context_menu().expect("a menu request");
    let document = workspace.document.clone().unwrap();
    let notes = workspace
        .rows
        .iter()
        .find(|row| {
            matches!(row_key(&document, **row), RowKey::Entry(id)
            if document.entry(id).is_some_and(|entry| entry.name.display == "notes.txt"))
        })
        .map(|row| row_full_path(&document, *row))
        .unwrap();
    fn count(shape: &egui::epaint::Shape, expected: &str) -> usize {
        match shape {
            egui::epaint::Shape::Text(text) => usize::from(text.galley.job.text == expected),
            egui::epaint::Shape::Vec(shapes) => {
                shapes.iter().map(|shape| count(shape, expected)).sum()
            }
            _ => 0,
        }
    }
    let painted = |output: &egui::FullOutput| -> usize {
        output
            .shapes
            .iter()
            .map(|shape| count(&shape.shape, &notes))
            .sum()
    };
    // The macOS shell moves the pointer away and back as it releases the
    // button, then the pointer rests on the row while the menu is open.
    let mut output = native_workspace_frame(
        &context,
        &mut workspace,
        size,
        4,
        vec![
            egui::Event::PointerMoved(egui::pos2(-10_000.0, -10_000.0)),
            egui::Event::PointerMoved(label.center()),
        ],
    );
    let before = painted(&output);
    for frame in 5..25 {
        output = native_workspace_frame(&context, &mut workspace, size, frame, vec![]);
    }
    assert_eq!(
        painted(&output),
        before,
        "the row's tooltip is painted under the menu"
    );
}

fn view_submenu() -> Vec<MenuEntry> {
    let choice = |title: &str, command| MenuEntry::Item {
        title: title.into(),
        enabled: true,
        checked: None,
        radio: false,
        shortcut: None,
        command: MenuCommand::Workspace(command),
    };
    vec![
        choice("New Folder", WorkspaceCommand::NewFolder),
        MenuEntry::Submenu {
            title: "View".into(),
            enabled: true,
            entries: vec![
                choice("as Outline", WorkspaceCommand::ViewOutline),
                MenuEntry::Separator,
                choice("as List", WorkspaceCommand::ViewFlat),
            ],
        },
        MenuEntry::Separator,
        choice("Select All", WorkspaceCommand::SelectAll),
    ]
}

#[test]
fn a_menu_numbers_a_submenus_lines_right_after_it() {
    let menu = ContextMenu {
        entries: view_submenu(),
        anchor: egui::Pos2::ZERO,
        show_shortcuts: false,
    };
    let titles: Vec<&str> = (0..8)
        .map(|position| match menu.entry(position) {
            Some(MenuEntry::Item { title, .. } | MenuEntry::Submenu { title, .. }) => title,
            Some(MenuEntry::Separator) => "-",
            None => "none",
        })
        .collect();
    assert_eq!(
        titles,
        [
            "New Folder",
            "View",
            "as Outline",
            "-",
            "as List",
            "-",
            "Select All",
            "none"
        ]
    );
}

#[test]
fn a_native_choice_inside_a_submenu_runs_that_item() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    let size = egui::vec2(1300.0, 780.0);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    assert_eq!(workspace.view_mode, ViewMode::Outline);
    workspace.open_context_menu(view_submenu(), egui::pos2(300.0, 300.0));
    assert!(workspace.take_context_menu().is_some());
    // as List, the second item of the submenu.
    workspace.answer_context_menu(Some(4), &context);
    assert_eq!(workspace.view_mode, ViewMode::List);
}

#[test]
fn a_drawn_submenu_slides_in_and_the_arrow_keys_go_in_and_back() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    let size = egui::vec2(1300.0, 780.0);
    native_workspace_frame(&context, &mut workspace, size, 0, vec![]);
    workspace.open_context_menu(view_submenu(), egui::pos2(300.0, 300.0));
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let state = |workspace: &ArchiveWorkspace| {
        let pending = workspace.drawn_menu.as_ref().expect("still open");
        (pending.submenu, pending.focus)
    };
    native_workspace_frame(&context, &mut workspace, size, 1, vec![]);
    let mut frame = 2;
    let mut press = |workspace: &mut ArchiveWorkspace, pressed| {
        native_workspace_frame(&context, workspace, size, frame, vec![key(pressed)]);
        frame += 1;
    };
    press(&mut workspace, egui::Key::ArrowDown);
    press(&mut workspace, egui::Key::ArrowDown);
    assert_eq!(state(&workspace), (None, Some(1)), "View is highlighted");
    press(&mut workspace, egui::Key::ArrowRight);
    // The page shows the row back, a separator, then the submenu, with the
    // highlight on its first item.
    assert_eq!(state(&workspace), (Some(1), Some(2)));
    press(&mut workspace, egui::Key::ArrowDown);
    assert_eq!(
        state(&workspace),
        (Some(1), Some(4)),
        "the separator is skipped"
    );
    press(&mut workspace, egui::Key::ArrowLeft);
    assert_eq!(state(&workspace), (None, Some(1)), "back on View");
    press(&mut workspace, egui::Key::Enter);
    assert_eq!(state(&workspace), (Some(1), Some(2)), "Return opens it too");
    press(&mut workspace, egui::Key::ArrowUp);
    assert_eq!(state(&workspace), (Some(1), Some(0)), "the row back");
    press(&mut workspace, egui::Key::Enter);
    assert_eq!(state(&workspace), (None, Some(1)));
    press(&mut workspace, egui::Key::ArrowRight);
    press(&mut workspace, egui::Key::ArrowDown);
    assert_eq!(workspace.view_mode, ViewMode::Outline);
    press(&mut workspace, egui::Key::Enter);
    assert!(workspace.drawn_menu.is_none());
    assert_eq!(workspace.view_mode, ViewMode::List);
}

/// Windows writes every menu item and submenu title in sentence case, as
/// its own menus do; macOS and Linux keep theirs (#502). Names keep their
/// case: a file's, a folder's, an application's, File Explorer and the
/// Recycle Bin.
#[test]
fn every_windows_menu_is_in_sentence_case() {
    use crate::new_archive::platform_case;
    use crate::open_with::{Listing, entries as open_with_entries};

    fn walk<'a>(entries: &'a [MenuEntry], titles: &mut Vec<&'a str>) {
        for entry in entries {
            match entry {
                MenuEntry::Item { title, .. } => titles.push(title),
                MenuEntry::Submenu { title, entries, .. } => {
                    titles.push(title);
                    walk(entries, titles);
                }
                MenuEntry::Separator => {}
            }
        }
    }

    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    workspace.set_native_context_menus(true);
    // The recent archives are file names.
    workspace.recent_archives.clear();
    let document = workspace.document.clone().unwrap();
    let mut menus = vec![
        workspace.desktop_menus(),
        workspace.background_menu(),
        workspace.archive_column_menu(None),
        workspace.move_menu(),
        open_with_entries(0, &Listing::Looking, true),
        open_with_entries(0, &Listing::Found(Vec::new()), false),
    ];
    for index in 0..workspace.rows.len() {
        workspace.select_row(index, egui::Modifiers::NONE);
        let row = row_key(&document, workspace.rows[index]);
        menus.push(workspace.row_menu(&document, &row));
    }
    let shelf = std::path::PathBuf::from("/Shelf");
    let rows = [
        (
            shelf.clone(),
            crate::FavoritesRowKind::Directory {
                expanded: false,
                count: None,
            },
        ),
        (
            shelf.clone(),
            crate::FavoritesRowKind::Directory {
                expanded: true,
                count: None,
            },
        ),
        (fixture.path.clone(), crate::FavoritesRowKind::Archive),
        (shelf.join("other.zip"), crate::FavoritesRowKind::Archive),
    ];
    for (path, kind) in rows {
        let row = crate::FavoritesRow {
            root_id: egui::Id::NULL,
            path,
            label: String::new(),
            depth: 0,
            kind,
            status: None,
        };
        workspace.open_files_context_menu(row, egui::Pos2::ZERO, &context, None);
        menus.push(
            workspace
                .take_context_menu()
                .expect("the Files menu")
                .entries,
        );
    }
    workspace.open_compact_files_menu(egui::Pos2::ZERO);
    menus.push(
        workspace
            .take_context_menu()
            .expect("the Files actions")
            .entries,
    );

    let mut titles = Vec::new();
    for menu in &menus {
        walk(menu, &mut titles);
    }
    // The walk reaches the menu bar, the row, list, column, Move, Open With
    // and Files menus.
    for title in [
        "Enclosing Folder",
        "Open Preview Window",
        "Open Folder",
        "Open in Default App",
        "Update from Disk",
        "Select All",
        "Auto Size Columns",
        "Total Size",
        "Other Folder…",
        "Looking for Applications…",
        "No Applications Found",
        "Pin Folder to Sidebar",
        "Show Archive Info",
        "Move Location Up",
    ] {
        let shown = platform_case(title);
        assert!(titles.contains(&shown.as_str()), "no {shown} in {titles:?}");
    }
    let names = [
        crate::relocation::MOVE_TO_TRASH,
        "Show in File Explorer",
        "Show in File Manager",
        "Reveal in Finder",
        // Files is the pane's name.
        "Search in Files",
        "Refresh Files pane",
    ];
    assert!(titles.contains(&"Search in Files"), "{titles:?}");
    for title in titles {
        if !names.contains(&title) {
            assert_eq!(
                title,
                platform_case(title),
                "{title} is not in the platform's case"
            );
        }
    }
}
