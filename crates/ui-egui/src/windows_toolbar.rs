//! Menus initiated by the Windows command bar, using the workspace's normal
//! context menu dispatch and selection state.

use arcforge_core::archive::UpdateMode;
use arcforge_core::settings::ListView;

use super::{
    Appearance, ArchiveWorkspace, FilesAction, HelpItem, ListingFormat, ListingScope, MenuCommand,
    MenuEntry, ToolbarState, WorkspaceCommand as Command, appearance, native_path, preferences,
    relocation,
};

#[derive(Clone, Copy)]
pub enum WindowsToolbarMenu {
    Extract,
    View,
    More,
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
    pub fn open_windows_toolbar_menu(&mut self, menu: WindowsToolbarMenu, anchor: egui::Pos2) {
        let state = self.toolbar_state();
        let entries = match menu {
            WindowsToolbarMenu::Extract => vec![
                action(
                    "Extract selected…",
                    state.can_extract_selected,
                    Command::ExtractSelected,
                ),
                action("Extract all…", state.can_extract_all, Command::ExtractAll),
            ],
            WindowsToolbarMenu::View => view(&state),
            WindowsToolbarMenu::More => self.windows_more_menu(&state),
        };
        self.open_context_menu(entries, anchor);
    }

    fn windows_more_menu(&self, state: &ToolbarState) -> Vec<MenuEntry> {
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
        let help = HelpItem::MENU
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
            action("Save as…", state.can_save_as, Command::SaveAs),
            action("Test archive", state.can_test, Command::TestArchive),
            submenu("Export listing", state.can_export_listing, export.into()),
            action(
                "Add folder…",
                state.can_add,
                Command::AddFolder(UpdateMode::AddReplace),
            ),
            action("New folder", state.can_new_folder, Command::NewFolder),
            action("Rename…", state.can_rename, Command::RenameSelected),
            action("Undo", state.can_undo, Command::Undo),
            action("Redo", state.can_redo, Command::Redo),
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
            submenu("Help", true, help),
        ]);
        menu
    }
}

fn view(state: &ToolbarState) -> Vec<MenuEntry> {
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
