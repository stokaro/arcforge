//! The list's context menus (#162): one for the rows and one for the empty
//! area. Each is described without a toolkit, so a shell can show it with
//! the platform's own menu (#166); where there is none, as on Linux, egui
//! draws the same description.

use arcforge_core::archive::{EntryAccess, EntryId, EntryKind, NameState};

use super::{ArchiveWorkspace, RowKey, WorkspaceCommand, jobs::PreparedDocument};

/// What a context menu item does.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MenuCommand {
    Workspace(WorkspaceCommand),
    OpenFolder(String),
    OpenItem(EntryId),
    AddFiles,
    AddFolder,
    /// Show the inspector for the selection, or for the archive when
    /// nothing is selected.
    ShowInfo,
}

/// One line of a context menu.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MenuEntry {
    Item {
        title: &'static str,
        enabled: bool,
        /// Drawn with a check mark, as the current view is.
        checked: bool,
        /// The shortcut the menu bar uses for the same command on this
        /// platform. GNOME Files shows it at the item's trailing edge; the
        /// macOS and Windows guidelines leave shortcuts out of context menus,
        /// since the menu is already the shortcut.
        shortcut: Option<egui::KeyboardShortcut>,
        command: MenuCommand,
    },
    Separator,
}

/// A context menu and the point it opens at, in window points.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextMenu {
    pub entries: Vec<MenuEntry>,
    pub anchor: egui::Pos2,
}

/// A menu waiting for the shell's native presentation, or shown by it and
/// waiting for the answer.
#[derive(Clone, Debug)]
pub(super) struct PendingMenu {
    pub menu: ContextMenu,
    pub generation: u64,
    pub shown: bool,
}

/// Context menus show shortcuts only where the platform's own file manager
/// does.
const SHOW_SHORTCUTS: bool = !cfg!(any(target_os = "macos", windows));

fn shortcut(
    modifiers: egui::Modifiers,
    key: egui::Key,
    platforms: bool,
) -> Option<egui::KeyboardShortcut> {
    platforms.then(|| egui::KeyboardShortcut::new(modifiers, key))
}

const COMMAND: egui::Modifiers = egui::Modifiers::COMMAND;

fn command_shift() -> egui::Modifiers {
    egui::Modifiers::COMMAND | egui::Modifiers::SHIFT
}

fn item(
    title: &'static str,
    enabled: bool,
    shortcut: Option<egui::KeyboardShortcut>,
    command: MenuCommand,
) -> MenuEntry {
    MenuEntry::Item {
        title,
        enabled,
        checked: false,
        shortcut,
        command,
    }
}

impl ArchiveWorkspace {
    /// Ask the host shell to show context menus with the platform's own
    /// menu. The shell takes each request with [`Self::take_context_menu`]
    /// and reports the choice with [`Self::answer_context_menu`].
    pub fn set_native_context_menus(&mut self, native: bool) {
        self.native_context_menus = native;
    }

    /// A context menu for the shell to show, once.
    pub fn take_context_menu(&mut self) -> Option<ContextMenu> {
        let pending = self
            .context_menu
            .as_mut()
            .filter(|pending| !pending.shown)?;
        pending.shown = true;
        Some(pending.menu.clone())
    }

    /// The item the user chose in the menu from [`Self::take_context_menu`],
    /// by its index in `entries`, or None when the menu was dismissed. A
    /// choice for an archive that has since changed is ignored.
    pub fn answer_context_menu(&mut self, index: Option<usize>, context: &egui::Context) {
        let Some(pending) = self.context_menu.take() else {
            return;
        };
        if pending.generation != self.generation {
            return;
        }
        if let Some(MenuEntry::Item {
            enabled: true,
            command,
            ..
        }) = index.and_then(|index| pending.menu.entries.get(index))
        {
            self.run_menu_command(command.clone(), context);
        }
    }

    /// Open `entries` at `anchor`: natively when the shell shows menus,
    /// otherwise as an egui popup on the next frames.
    pub(super) fn open_context_menu(&mut self, entries: Vec<MenuEntry>, anchor: egui::Pos2) {
        let menu = ContextMenu { entries, anchor };
        if self.native_context_menus {
            self.context_menu = Some(PendingMenu {
                menu,
                generation: self.generation,
                shown: false,
            });
        } else {
            self.drawn_menu = Some(PendingMenu {
                menu,
                generation: self.generation,
                shown: false,
            });
        }
    }

    pub(super) fn run_menu_command(&mut self, command: MenuCommand, context: &egui::Context) {
        match command {
            MenuCommand::Workspace(command) => self.dispatch_command(command, context),
            MenuCommand::OpenFolder(path) => self.navigate(Some(path), context),
            MenuCommand::OpenItem(entry) => self.open_file(entry, context),
            MenuCommand::AddFiles => self.request_add(false),
            MenuCommand::AddFolder => self.request_add(true),
            MenuCommand::ShowInfo => self.show_inspector = true,
        }
    }

    /// Handle a secondary click on a row: select it unless it is already in
    /// the selection, as Finder and Explorer do, and open the row menu.
    pub(super) fn entry_context_menu(
        &mut self,
        response: &egui::Response,
        document: &PreparedDocument,
        row: &RowKey,
        index: usize,
    ) -> bool {
        if !response.enabled() {
            return false;
        }
        let context_click = response.container_secondary_clicked()
            || (cfg!(target_os = "macos")
                && response.container_contains_pointer()
                && response
                    .ctx
                    .input(|input| input.modifiers.ctrl && input.pointer.primary_clicked()));
        if self.row_selected(row) {
            self.selected_row_rect = Some(response.rect);
        }
        #[cfg(feature = "native-capture")]
        if matches!(row, RowKey::Entry(entry) if self.selected == Some(*entry))
            && response.interact_rect.is_positive()
        {
            self.capture_entry_menu = Some((response.interact_rect.center(), drawn_menu_id()));
        }
        if !context_click {
            return false;
        }
        if !self.row_selected(row) {
            self.select_row(index, egui::Modifiers::NONE);
        }
        let anchor = response
            .ctx
            .pointer_interact_pos()
            .unwrap_or(response.rect.left_bottom());
        let entries = self.row_menu(document, row);
        self.open_context_menu(entries, anchor);
        true
    }

    /// Handle a secondary click on the empty area below the rows: clear the
    /// selection, as Finder does, and open the menu for the open folder.
    pub(super) fn empty_area_context_menu(&mut self, response: &egui::Response) {
        if !response.secondary_clicked() || !self.workspace_idle() || self.document.is_none() {
            return;
        }
        self.clear_selection();
        let anchor = response
            .ctx
            .pointer_interact_pos()
            .unwrap_or(response.rect.left_top());
        let entries = self.background_menu();
        self.open_context_menu(entries, anchor);
    }

    /// Shift+F10 and the Menu key open the row menu for the selection, at
    /// the selected row, on Windows and Linux.
    pub(super) fn keyboard_context_menu(&mut self, context: &egui::Context) {
        if cfg!(target_os = "macos") || context.text_edit_focused() {
            return;
        }
        // The keyboard's menu key and Shift+F10, as on Windows and in GTK.
        let pressed = context.input_mut(|input| {
            input.consume_key(egui::Modifiers::SHIFT, egui::Key::F10)
                || input.consume_key(egui::Modifiers::NONE, egui::Key::Menu)
        });
        if !pressed || !self.workspace_idle() {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        let selected = self
            .rows
            .iter()
            .map(|row| super::row_key(&document, *row))
            .find(|key| self.row_selected(key));
        match (selected, self.selected_row_rect) {
            (Some(row), Some(rect)) => {
                let entries = self.row_menu(&document, &row);
                self.open_context_menu(entries, rect.left_bottom() + egui::vec2(24.0, 0.0));
            }
            _ => {
                let anchor = self.list_rect.map_or(egui::pos2(24.0, 24.0), |rect| {
                    rect.left_top() + egui::vec2(24.0, 8.0)
                });
                let entries = self.background_menu();
                self.open_context_menu(entries, anchor);
            }
        }
    }

    /// The menu for the selected rows, in the order Finder and Explorer
    /// use: open, extract, edit, clipboard, delete, info.
    pub(super) fn row_menu(&self, document: &PreparedDocument, row: &RowKey) -> Vec<MenuEntry> {
        let state = self.toolbar_state();
        let mut entries = Vec::new();
        let single = self.selection_count() == 1 && self.row_selected(row);
        let file = match row {
            RowKey::Entry(id) => document.entry(*id),
            RowKey::Folder(_) | RowKey::Staged(_) => None,
        };
        let folder = match row {
            RowKey::Folder(path) => Some(path.clone()),
            RowKey::Staged(_) => None,
            RowKey::Entry(_) => file.filter(|entry| entry.is_directory).and_then(|entry| {
                let path = format!("{}/", entry.name.display.trim_end_matches('/'));
                document.folders.binary_search(&path).ok()?;
                Some(path)
            }),
        };
        if single {
            if let Some(path) = &folder {
                entries.push(item(
                    "Open Folder",
                    self.workspace_idle(),
                    None,
                    MenuCommand::OpenFolder(path.clone()),
                ));
                entries.push(MenuEntry::Separator);
            } else if let Some(entry) = file.filter(|entry| !entry.is_directory) {
                let can_open = state.can_extract_selected
                    && entry.kind == EntryKind::File
                    && entry.name.state == NameState::Resolved
                    && document
                        .snapshot
                        .check_entry(EntryAccess::Extract, entry.id)
                        .is_ok();
                entries.push(item(
                    "Open in Default App",
                    can_open,
                    None,
                    MenuCommand::OpenItem(entry.id),
                ));
                entries.push(item(
                    "Preview",
                    state.can_preview,
                    None,
                    MenuCommand::Workspace(WorkspaceCommand::PreviewSelected),
                ));
                entries.push(MenuEntry::Separator);
            }
        }
        entries.push(item(
            "Extract Selected…",
            state.can_extract_selected,
            shortcut(command_shift(), egui::Key::R, cfg!(target_os = "macos")),
            MenuCommand::Workspace(WorkspaceCommand::ExtractSelected),
        ));
        entries.push(MenuEntry::Separator);
        entries.push(item(
            "Rename…",
            state.can_rename,
            shortcut(
                egui::Modifiers::NONE,
                egui::Key::F2,
                !cfg!(target_os = "macos"),
            ),
            MenuCommand::Workspace(WorkspaceCommand::RenameSelected),
        ));
        entries.push(item(
            "New Folder",
            state.can_new_folder,
            shortcut(command_shift(), egui::Key::N, true),
            MenuCommand::Workspace(WorkspaceCommand::NewFolder),
        ));
        if single && folder.is_some() {
            entries.push(item(
                "Add Files…",
                self.can_add(),
                None,
                MenuCommand::AddFiles,
            ));
            entries.push(item(
                "Add Folder…",
                self.can_add(),
                None,
                MenuCommand::AddFolder,
            ));
        }
        entries.push(MenuEntry::Separator);
        let selected = self.selection_count() > 0;
        entries.push(item(
            "Cut",
            state.can_move && selected,
            shortcut(COMMAND, egui::Key::X, true),
            MenuCommand::Workspace(WorkspaceCommand::Cut),
        ));
        entries.push(item(
            "Copy",
            state.can_copy && selected,
            shortcut(COMMAND, egui::Key::C, true),
            MenuCommand::Workspace(WorkspaceCommand::Copy),
        ));
        entries.push(item(
            "Paste",
            self.can_paste(),
            shortcut(COMMAND, egui::Key::V, true),
            MenuCommand::Workspace(WorkspaceCommand::Paste),
        ));
        entries.push(MenuEntry::Separator);
        entries.push(item(
            "Delete Selected",
            state.can_delete,
            shortcut(
                egui::Modifiers::NONE,
                egui::Key::Delete,
                !cfg!(target_os = "macos"),
            ),
            MenuCommand::Workspace(WorkspaceCommand::DeleteSelected),
        ));
        entries.push(MenuEntry::Separator);
        entries.push(item(
            "Show Info",
            true,
            shortcut(COMMAND, egui::Key::I, cfg!(target_os = "macos")),
            MenuCommand::ShowInfo,
        ));
        entries
    }

    /// The menu for the open folder, from a click on the empty area.
    pub(super) fn background_menu(&self) -> Vec<MenuEntry> {
        let state = self.toolbar_state();
        let outline = state.outline_view;
        vec![
            item(
                "New Folder",
                state.can_new_folder,
                shortcut(command_shift(), egui::Key::N, true),
                MenuCommand::Workspace(WorkspaceCommand::NewFolder),
            ),
            item("Add Files…", self.can_add(), None, MenuCommand::AddFiles),
            item("Add Folder…", self.can_add(), None, MenuCommand::AddFolder),
            item(
                "Paste",
                self.can_paste(),
                shortcut(COMMAND, egui::Key::V, true),
                MenuCommand::Workspace(WorkspaceCommand::Paste),
            ),
            MenuEntry::Separator,
            item(
                "Extract All…",
                state.can_extract_all,
                shortcut(COMMAND, egui::Key::R, cfg!(target_os = "macos")),
                MenuCommand::Workspace(WorkspaceCommand::ExtractAll),
            ),
            item(
                "Select All",
                state.can_select_all,
                shortcut(COMMAND, egui::Key::A, true),
                MenuCommand::Workspace(WorkspaceCommand::SelectAll),
            ),
            MenuEntry::Separator,
            MenuEntry::Item {
                title: "as Outline",
                enabled: state.can_change_view,
                checked: outline,
                shortcut: shortcut(COMMAND, egui::Key::Num2, true),
                command: MenuCommand::Workspace(WorkspaceCommand::ViewOutline),
            },
            MenuEntry::Item {
                title: "as List",
                enabled: state.can_change_view,
                checked: !outline,
                shortcut: shortcut(COMMAND, egui::Key::Num1, true),
                command: MenuCommand::Workspace(WorkspaceCommand::ViewFlat),
            },
            MenuEntry::Separator,
            item(
                "Show Info",
                true,
                shortcut(COMMAND, egui::Key::I, cfg!(target_os = "macos")),
                MenuCommand::ShowInfo,
            ),
        ]
    }

    /// Draw a menu that no native shell shows, until the user picks an item
    /// or dismisses it.
    pub(super) fn show_drawn_menu(&mut self, context: &egui::Context) {
        let Some(pending) = &mut self.drawn_menu else {
            return;
        };
        if pending.generation != self.generation {
            self.drawn_menu = None;
            return;
        }
        let first = !pending.shown;
        pending.shown = true;
        let menu = pending.menu.clone();
        let mut chosen = None;
        let area = egui::Area::new(drawn_menu_id())
            .kind(egui::UiKind::Menu)
            .order(egui::Order::Foreground)
            .fixed_pos(menu.anchor)
            .constrain(true)
            .show(context, |ui| {
                egui::Frame::menu(ui.style()).show(ui, |ui| {
                    ui.set_min_width(172.0);
                    for (index, entry) in menu.entries.iter().enumerate() {
                        match entry {
                            MenuEntry::Separator => {
                                ui.separator();
                            }
                            MenuEntry::Item {
                                title,
                                enabled,
                                checked,
                                shortcut,
                                ..
                            } => {
                                let mut button = egui::Button::new(*title).selected(*checked);
                                if let Some(shortcut) = shortcut
                                    && SHOW_SHORTCUTS
                                {
                                    button =
                                        button.shortcut_text(context.format_shortcut(shortcut));
                                }
                                if ui.add_enabled(*enabled, button).clicked() {
                                    chosen = Some(index);
                                }
                            }
                        }
                    }
                });
            });
        let dismissed = !first
            && (context.input(|input| input.key_pressed(egui::Key::Escape))
                || area.response.clicked_elsewhere());
        if chosen.is_some() || dismissed {
            let pending = self.drawn_menu.take();
            if let (Some(index), Some(pending)) = (chosen, pending)
                && let Some(MenuEntry::Item {
                    enabled: true,
                    command,
                    ..
                }) = pending.menu.entries.get(index)
            {
                self.run_menu_command(command.clone(), context);
            }
        }
    }

    pub(super) fn drawn_menu_open(&self) -> bool {
        self.drawn_menu.is_some()
    }
}

pub(super) fn drawn_menu_id() -> egui::Id {
    egui::Id::unique("archive-context-menu")
}

impl ArchiveWorkspace {
    /// Files and folders from disk can be staged into the archive.
    pub(super) fn can_add(&self) -> bool {
        false
    }

    /// Ask for files (or one folder) to add to the selected or open folder.
    pub(super) fn request_add(&mut self, _folder: bool) {}
}
