//! File, Edit, View, and Help menus for the Windows and portable shells.

use arcforge_core::archive::UpdateMode;
use arcforge_core::settings::ListView;

use super::{
    Appearance, ArchiveWorkspace, FilesAction, HelpItem, ListingFormat, ListingScope, MenuCommand,
    MenuEntry, ToolbarState, WorkspaceCommand as Command, appearance, native_path, preferences,
    relocation,
};

#[cfg(windows)]
#[derive(Clone, Copy)]
pub enum WindowsToolbarMenu {
    Extract,
    View,
}

fn action(title: &str, enabled: bool, command: Command) -> MenuEntry {
    super::row_menu::item(title, enabled, None, MenuCommand::Workspace(command))
}

fn marked(title: &str, enabled: bool, checked: bool, radio: bool, command: Command) -> MenuEntry {
    MenuEntry::Item {
        title: title.into(),
        enabled,
        checked,
        radio,
        shortcut: None,
        command: MenuCommand::Workspace(command),
    }
}

fn submenu(title: &str, enabled: bool, entries: Vec<MenuEntry>) -> MenuEntry {
    MenuEntry::Submenu {
        title: title.into(),
        enabled,
        entries,
    }
}

impl ArchiveWorkspace {
    #[cfg(windows)]
    pub fn open_windows_toolbar_menu(&mut self, menu: WindowsToolbarMenu, anchor: egui::Pos2) {
        let state = self.toolbar_state();
        let entries = match menu {
            WindowsToolbarMenu::Extract => extract(&state),
            WindowsToolbarMenu::View => view(&state, self.can_open_preview_window()),
        };
        self.open_context_menu(entries, anchor);
    }

    /// The current menu-bar commands and checked states for the native shell.
    pub fn desktop_menus(&self) -> Vec<MenuEntry> {
        let state = self.toolbar_state();
        vec![
            submenu("File", true, self.file_menu(&state)),
            submenu("Edit", true, self.desktop_edit_menu(&state)),
            submenu("View", true, view(&state, self.can_open_preview_window())),
            submenu("Help", true, self.desktop_help_menu()),
        ]
    }

    #[cfg(windows)]
    pub fn activate_desktop_menu(
        &mut self,
        menu: &[MenuEntry],
        index: usize,
        context: &egui::Context,
    ) {
        let mut line = index;
        let mut entries = menu;
        'level: loop {
            for entry in entries {
                if line == 0 {
                    if let MenuEntry::Item {
                        enabled: true,
                        command,
                        ..
                    } = entry
                    {
                        self.run_menu_command(command.clone(), context);
                    }
                    return;
                }
                let lines = entry.lines();
                if line < lines {
                    if let MenuEntry::Submenu {
                        enabled: true,
                        entries: children,
                        ..
                    } = entry
                    {
                        line -= 1;
                        entries = children;
                        continue 'level;
                    }
                    return;
                }
                line -= lines;
            }
            return;
        }
    }

    pub(super) fn show_desktop_menu_bar(&mut self, ui: &mut egui::Ui) {
        let menus = self.desktop_menus();
        egui::Panel::top("desktop_menu_bar")
            .frame(
                egui::Frame::NONE
                    .fill(super::chrome_color(ui))
                    .inner_margin(egui::Margin::symmetric(8, 2)),
            )
            .show(ui, |ui| {
                egui::MenuBar::new().ui(ui, |ui| self.desktop_menu_lines(ui, &menus));
            });
    }

    fn desktop_menu_lines(&mut self, ui: &mut egui::Ui, entries: &[MenuEntry]) {
        for entry in entries {
            match entry {
                MenuEntry::Item {
                    title,
                    enabled,
                    checked,
                    radio,
                    command,
                    ..
                } => {
                    let clicked = if *radio {
                        ui.add_enabled(*enabled, egui::RadioButton::new(*checked, title))
                            .clicked()
                    } else {
                        ui.add_enabled(*enabled, egui::Button::new(title).selected(*checked))
                            .clicked()
                    };
                    if clicked {
                        self.run_menu_command(command.clone(), ui.ctx());
                        ui.close();
                    }
                }
                MenuEntry::Submenu {
                    title,
                    enabled,
                    entries,
                } => {
                    ui.add_enabled_ui(*enabled, |ui| {
                        ui.menu_button(title, |ui| self.desktop_menu_lines(ui, entries));
                    });
                }
                MenuEntry::Separator => {
                    ui.separator();
                }
            }
        }
    }

    fn file_menu(&self, state: &ToolbarState) -> Vec<MenuEntry> {
        let recent = self
            .recent_archives
            .iter()
            .map(|path| {
                super::row_menu::item(
                    &native_path::bounded(std::path::Path::new(
                        path.file_name().unwrap_or(path.as_os_str()),
                    )),
                    state.can_open,
                    None,
                    MenuCommand::Files(FilesAction::OpenArchive(path.clone())),
                )
            })
            .collect();
        let export = [
            ("Full archive", ListingScope::Archive),
            ("Current view", ListingScope::CurrentView),
            ("Selection", ListingScope::Selection),
        ]
        .map(|(title, scope)| {
            submenu(
                title,
                scope != ListingScope::Selection || state.can_export_listing_selection,
                [("CSV…", ListingFormat::Csv), ("Text…", ListingFormat::Text)]
                    .map(|(label, format)| {
                        action(label, true, Command::ExportListing { scope, format })
                    })
                    .into(),
            )
        });
        let mut menu = vec![
            action("New archive…", state.can_open, Command::NewArchive),
            action("Open archive…", state.can_open, Command::OpenArchive),
            submenu(
                "Open recent",
                state.can_open && !self.recent_archives.is_empty(),
                recent,
            ),
            action("Open by path…", state.can_open, Command::OpenByPath),
            action("Close archive", state.can_close, Command::CloseArchive),
            action("Revert to saved", state.can_reopen, Command::ReopenArchive),
        ];
        menu.extend(relocation::ARCHIVE_FILE_ITEMS.map(|(title, target)| {
            action(title, state.can_move_archive, Command::MoveArchive(target))
        }));
        menu.extend([
            MenuEntry::Separator,
            action("Save", state.can_save || state.can_save_as, Command::Save),
            action("Save as…", state.can_save_as, Command::SaveAs),
            submenu(
                "Extract",
                state.can_extract_all || state.can_extract_selected,
                extract(state),
            ),
            action("Test archive", state.can_test, Command::TestArchive),
            submenu("Export listing", state.can_export_listing, export.into()),
            action(
                "Add folder…",
                state.can_add,
                Command::AddFolder(UpdateMode::AddReplace),
            ),
            action(
                "Add files…",
                state.can_add,
                Command::AddFiles(UpdateMode::AddReplace),
            ),
            action("New folder", state.can_new_folder, Command::NewFolder),
            MenuEntry::Separator,
            action(
                "Filename encoding…",
                state.can_filename_encoding,
                Command::FilenameEncoding,
            ),
            action(
                "Convert filenames to UTF-8…",
                state.can_convert_filenames,
                Command::ConvertFilenamesToUtf8,
            ),
            action(
                preferences::ZIP_WRITE_LIMITS,
                state.can_choose_write_limits,
                Command::ZipWriteLimits,
            ),
            action("Settings…", state.can_open, Command::OpenSettings),
        ]);
        menu
    }

    fn desktop_edit_menu(&self, state: &ToolbarState) -> Vec<MenuEntry> {
        vec![
            action("Undo", state.can_undo, Command::Undo),
            action("Redo", state.can_redo, Command::Redo),
            MenuEntry::Separator,
            action(
                "Cut",
                state.can_move && self.selection_count() != 0,
                Command::Cut,
            ),
            action(
                "Copy",
                state.can_copy && self.selection_count() != 0,
                Command::Copy,
            ),
            action("Paste", self.can_paste(), Command::Paste),
            action("Rename…", state.can_rename, Command::RenameSelected),
            action("Delete", state.can_delete, Command::DeleteSelected),
            MenuEntry::Separator,
            action("Select all", state.can_select_all, Command::SelectAll),
            action("Search archive", state.can_search, Command::FocusSearch),
        ]
    }

    fn desktop_help_menu(&self) -> Vec<MenuEntry> {
        HelpItem::MENU
            .into_iter()
            .flat_map(|(item, separate)| {
                (separate.then_some(MenuEntry::Separator))
                    .into_iter()
                    .chain([action(
                        item.title(),
                        self.help_item_enabled(item),
                        Command::Help(item),
                    )])
            })
            .chain([
                MenuEntry::Separator,
                action(
                    "Command availability…",
                    true,
                    Command::ShowCommandAvailability,
                ),
            ])
            .collect()
    }
}

fn extract(state: &ToolbarState) -> Vec<MenuEntry> {
    vec![
        action(
            "Extract selected…",
            state.can_extract_selected,
            Command::ExtractSelected,
        ),
        action("Extract all…", state.can_extract_all, Command::ExtractAll),
    ]
}

fn view(state: &ToolbarState, can_open_preview_window: bool) -> Vec<MenuEntry> {
    let mut entries: Vec<_> = [
        ("Outline", ListView::Outline, Command::ViewOutline),
        ("Full paths", ListView::List, Command::ViewFlat),
        ("Flat list", ListView::FlatList, Command::ViewFlatList),
        ("Columns", ListView::Columns, Command::ViewColumns),
        ("Icons", ListView::Icons, Command::ViewIcons),
    ]
    .into_iter()
    .map(|(title, mode, command)| {
        marked(
            title,
            state.can_change_view,
            state.archive_view == mode,
            true,
            command,
        )
    })
    .collect();
    entries.extend([
        MenuEntry::Separator,
        action(
            "Preview selected",
            state.can_preview,
            Command::PreviewSelected,
        ),
        action(
            "Open Preview Window",
            can_open_preview_window,
            Command::OpenPreviewWindow,
        ),
        marked(
            "Folders first",
            state.can_change_folder_order,
            state.folders_first,
            false,
            Command::ToggleFoldersFirst,
        ),
        marked(
            "Only staged changes",
            state.can_show_changes,
            state.showing_changes,
            false,
            Command::ToggleStagedChanges,
        ),
        marked(
            "Files pane",
            true,
            state.favorites_visible,
            false,
            Command::ToggleFavorites,
        ),
        marked(
            "Info and preview",
            true,
            state.inspector_visible,
            false,
            Command::ToggleInspector,
        ),
        marked(
            "Hidden items",
            true,
            state.hidden_files_visible,
            false,
            Command::ToggleHiddenFiles,
        ),
        submenu(
            "Appearance",
            true,
            Appearance::ALL
                .map(|choice| {
                    marked(
                        appearance::label(choice),
                        true,
                        choice == state.appearance,
                        true,
                        Command::Appearance(choice),
                    )
                })
                .into(),
        ),
    ]);
    entries
}
