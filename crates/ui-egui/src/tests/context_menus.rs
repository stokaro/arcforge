//! The row and empty-area context menus (#162), drawn by egui or handed to
//! a native shell.

use super::*;
use crate::row_menu::{INFO_TITLE, MenuCommand, MenuEntry};

fn titles(entries: &[MenuEntry]) -> Vec<&'static str> {
    entries
        .iter()
        .map(|entry| match entry {
            MenuEntry::Item { title, .. } => *title,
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
        assert!(painted_text_rect(&output, title).is_some(), "{title}");
    }
    assert!(painted_text_rect(&output, "Delete Selected").is_none());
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
        painted_text_rect(&output, "Open in Default App").is_none(),
        "a native shell draws the menu, not egui"
    );
    let menu = workspace.take_context_menu().expect("a menu request");
    assert!(workspace.take_context_menu().is_none(), "taken once");
    let entries = titles(&menu.entries);
    assert_eq!(&entries[..3], ["Open in Default App", "Preview", "-"]);
    assert!(label.expand(4.0).contains(menu.anchor), "{:?}", menu.anchor);
    let delete = menu
        .entries
        .iter()
        .position(|entry| {
            matches!(
                entry,
                MenuEntry::Item {
                    title: "Delete Selected",
                    ..
                }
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
                    title: "Delete Selected",
                    ..
                }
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
                } if found == title => Some(shortcut),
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
                checked: true,
                ..
            } => Some(title),
            _ => None,
        })
        .collect();
    assert_eq!(checked, ["as Outline"]);
}

#[test]
fn add_items_are_left_out_until_the_desktop_can_add() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = moving_workspace(&fixture, &context);
    assert!(!workspace.can_add());
    let document = workspace.document.clone().unwrap();
    let folder = workspace
        .rows
        .iter()
        .position(|row| matches!(row_key(&document, *row), RowKey::Folder(_)))
        .expect("a folder row");
    workspace.select_row(folder, egui::Modifiers::NONE);
    let row = row_key(&document, workspace.rows[folder]);
    let row_menu = workspace.row_menu(&document, &row);
    assert_eq!(titles(&row_menu)[0], "Open Folder");
    for entry in workspace.background_menu().iter().chain(&row_menu) {
        assert!(
            !matches!(
                entry,
                MenuEntry::Item {
                    command: MenuCommand::AddFiles | MenuCommand::AddFolder,
                    ..
                }
            ),
            "{entry:?}"
        );
    }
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
            MenuEntry::Item {
                title: "Open in Default App",
                enabled,
                ..
            } => Some(enabled),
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
    // New Folder, then Extract All… (Paste is dimmed with nothing cut or
    // copied, so the highlight skips it), then Select All.
    for (frame, expected) in [(2, "New Folder"), (3, "Extract All…"), (4, "Select All")] {
        native_workspace_frame(
            &context,
            &mut workspace,
            size,
            frame,
            vec![key(egui::Key::ArrowDown)],
        );
        let pending = workspace.drawn_menu.as_ref().expect("still open");
        let focus = pending.focus.expect("an item is highlighted");
        assert_eq!(titles(&pending.menu.entries)[focus], expected);
    }
    assert_eq!(workspace.selection_count(), 0);
    native_workspace_frame(
        &context,
        &mut workspace,
        size,
        5,
        vec![key(egui::Key::Enter)],
    );
    assert!(workspace.drawn_menu.is_none());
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
fn a_keyboard_menu_for_a_selected_row_out_of_view_opens_at_the_top_of_the_list() {
    if cfg!(target_os = "macos") {
        return;
    }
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
    workspace.keyboard_context_menu(&context);
    context.end_pass().textures_delta.clear();
    let menu = workspace.take_context_menu().expect("the row menu");
    assert!(titles(&menu.entries).contains(&"Delete Selected"));
    assert!(list.contains(menu.anchor), "{:?} in {list:?}", menu.anchor);
}

#[test]
fn shift_f10_and_the_menu_key_open_the_row_menu_for_the_selection_off_macos() {
    for (key, modifiers) in [
        (egui::Key::F10, egui::Modifiers::SHIFT),
        (egui::Key::Menu, egui::Modifiers::NONE),
    ] {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        let mut workspace = moving_workspace(&fixture, &context);
        workspace.set_native_context_menus(true);
        workspace.select_row(0, egui::Modifiers::NONE);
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
        let menu = workspace.take_context_menu();
        if cfg!(target_os = "macos") {
            assert!(menu.is_none());
        } else {
            let menu = menu.unwrap_or_else(|| panic!("{key:?} opens the menu"));
            // The selected row's menu, not the folder menu.
            assert!(
                titles(&menu.entries).contains(&"Delete Selected"),
                "{key:?}"
            );
        }
    }
}
