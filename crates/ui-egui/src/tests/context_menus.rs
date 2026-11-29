//! The row and empty-area context menus (#162), drawn by egui or handed to
//! a native shell.

use super::*;
use crate::row_menu::{MenuCommand, MenuEntry};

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
        "Show Info",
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
fn add_items_stay_disabled_until_the_desktop_can_add() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let workspace = moving_workspace(&fixture, &context);
    for entry in workspace.background_menu() {
        if let MenuEntry::Item {
            command: MenuCommand::AddFiles | MenuCommand::AddFolder,
            enabled,
            ..
        } = entry
        {
            assert_eq!(enabled, workspace.can_add());
        }
    }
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
