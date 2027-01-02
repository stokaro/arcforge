//! Context menus for archive content and the Files tree. Each menu is
//! described without a toolkit, so a shell can show it with
//! the platform's own menu (#166); where there is none, as on Linux, egui
//! draws the same description.

use std::path::PathBuf;

use arcforge_core::archive::{EntryId, EntryKind, FilenameChoice, FilenameEncoding, UpdateMode};

#[cfg(any(windows, test))]
use super::desktop_menu::DesktopMenuTarget;
use super::new_archive::platform_case;
use super::{
    ArchiveWorkspace, ExtractionPolicy, FavoritesRow, FavoritesRowKind, RowKey, WorkspaceCommand,
    jobs::PreparedDocument, keys,
};

/// The checksum displayed for the inspector's selected file.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ChecksumAlgorithm {
    #[default]
    Crc32,
    Sha256,
}

impl ChecksumAlgorithm {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Crc32 => "CRC32",
            Self::Sha256 => "SHA-256",
        }
    }
}

/// Show the trigger for a system popup and describe its current value to assistive technology.
pub(super) fn native_choice_button(
    ui: &mut egui::Ui,
    name: &str,
    value: &str,
    width: f32,
) -> egui::Response {
    popup_button(ui, true, name, value, Some(width))
}

/// A pop-up button: the current value and a disclosure arrow. Clicking it
/// opens a menu of the choices with [`ArchiveWorkspace::open_context_menu`],
/// the platform's own menu where the shell shows menus, with a check mark on
/// the current one. Screen readers hear the purpose, the value and the
/// pop-up role (#665), for example "CRC32, pop-up button, Checksum
/// algorithm" in VoiceOver, rather than the value alone. A fixed `width`
/// cuts a long value at its end.
pub(super) fn popup_button(
    ui: &mut egui::Ui,
    enabled: bool,
    name: &str,
    value: &str,
    width: Option<f32>,
) -> egui::Response {
    let disclosure = egui::Atom::paint(egui::vec2(8.0, 8.0), |ui, atom| {
        super::paint_disclosure(
            ui.painter(),
            atom.rect,
            true,
            atom.fallback_text_color,
            None,
        );
    });
    let button = match width {
        Some(width) => {
            let width = width.min(ui.available_width());
            // `add_sized` centers the space it is given in the row. A button
            // taller than that space would hang below the row's center.
            let height = super::extract_into::control_height(ui);
            // The end of a path says more than its middle (#793). The
            // text gets what the padding, the 8-point disclosure and two
            // gaps leave: `right_text` puts an empty atom that grows
            // between the text and the disclosure, and each pair of atoms
            // has a gap.
            let spacing = ui.spacing();
            let room = width - 2.0 * spacing.button_padding.x - 2.0 * spacing.icon_spacing - 8.0;
            let shown = super::elide(ui, value, room, super::Elision::Middle);
            ui.add_enabled_ui(enabled, |ui| {
                ui.add_sized(
                    egui::vec2(width, height),
                    egui::Button::new(shown).truncate().right_text(disclosure),
                )
            })
            .inner
        }
        None => ui.add_enabled(enabled, egui::Button::new(value).right_text(disclosure)),
    };
    // The Inspector paints its menu later in the same frame. The press
    // opening the button must not also select the first algorithm or encoding.
    if button.has_focus() && button.clicked() {
        ui.input_mut(|input| {
            keys::consume(input, egui::Modifiers::NONE, egui::Key::Space);
            keys::consume(input, egui::Modifiers::NONE, egui::Key::Enter);
        });
    }
    let label = popup_name(ui.ctx().os(), name, value);
    button
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, button.enabled(), &label));
    ui.ctx().accesskit_node_builder(button.id, |node| {
        node.set_value(value);
        // UI Automation reports a combo box's ExpandCollapse state, which
        // Narrator reads as "collapsed", as for a native combo box. The
        // Win32 menu is modal, so the button is collapsed whenever the tree
        // updates. The AppKit and AT-SPI adapters ignore the state.
        node.set_expanded(false);
    });
    button
}

/// Keep the scroll bar of a drawn menu visible, so a menu taller than the
/// window shows that it scrolls, as GTK's scroll arrows do (#697).
pub(super) fn show_menu_scroll_bar(ui: &mut egui::Ui) {
    ui.spacing_mut().scroll = egui::style::ScrollStyle {
        dormant_handle_opacity: 0.6,
        ..egui::style::ScrollStyle::solid()
    };
}

/// The accessible name of a pop-up button that chooses `name` and shows
/// `value`. As in native pop-up buttons, the name is the purpose and the
/// value is the choice: AppKit reads the value as AXValue and UI
/// Automation through the Value pattern. AT-SPI gives a combo box no text
/// value, so Linux readers hear the choice only when the name carries it.
pub(super) fn popup_name(os: egui::os::OperatingSystem, name: &str, value: &str) -> String {
    if os == egui::os::OperatingSystem::Nix {
        format!("{name}, {value}")
    } else {
        name.to_owned()
    }
}

/// The encoding pop-up button a [`MenuCommand::ChooseEncoding`] came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EncodingMenu {
    /// The filename review's reading of the names.
    ReviewFilename,
    /// The conversion review's reading of entry comments.
    ReviewComment,
}

/// The pop-up menu of an encoding button: Automatic and each encoding,
/// with a mark on `current` unless a recorded name is chosen instead.
pub(super) fn encoding_entries(
    current: FilenameChoice,
    command: impl Fn(Option<FilenameEncoding>) -> MenuCommand,
) -> Vec<MenuEntry> {
    std::iter::once(None)
        .chain(FilenameEncoding::ALL.iter().copied().map(Some))
        .map(|encoding| MenuEntry::Item {
            title: match encoding {
                None => super::AUTOMATIC_ENCODING,
                // Windows UI Automation truncates native menu names at
                // "Shift JIS". Use the encoding's short alias here.
                Some(FilenameEncoding::ShiftJis) if cfg!(windows) => "Japanese (SJIS, WHATWG)",
                Some(encoding) => encoding.label(),
            }
            .into(),
            enabled: true,
            checked: Some(current.representation.is_none() && current.encoding == encoding),
            radio: true,
            shortcut: None,
            command: command(encoding),
        })
        .collect()
}

/// What a context menu item does.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MenuCommand {
    Workspace(WorkspaceCommand),
    RecentArchive(super::RecentArchiveChange),
    /// Start a review at a Files destination, or retarget an existing draft.
    ExtractTo(PathBuf),
    /// Change a preset on the current draft. Never opens a new Extract All.
    ReviewPreset(super::PresetChoice),
    ExtractResults,
    OpenFolder(String),
    /// A visit in this archive level, without opening another archive.
    RevisitFolder {
        from: usize,
        to: usize,
    },
    OpenItem(EntryId),
    OpenInDefaultApp(EntryId),
    /// Open Archive and Open as Archive: the entry in this window, as one
    /// more level of its navigation (#54).
    OpenArchive(EntryId),
    /// Open With: the entry in an application the platform listed.
    OpenWith {
        entry: EntryId,
        application: super::open_with::Application,
    },
    /// Open With > Other…: the platform's application chooser.
    OpenWithOther(EntryId),
    SetPreferredEditor {
        entry: EntryId,
        application: Option<super::open_with::Application>,
    },
    SetAutomaticEditorSaves {
        entry: EntryId,
        enabled: bool,
    },
    /// Show the inspector for the selection, or for the archive when
    /// nothing is selected.
    ShowInfo,
    ShowChecksum(ChecksumAlgorithm),
    SetInspectorFilenameEncoding {
        entry: EntryId,
        previous: FilenameChoice,
        encoding: Option<FilenameEncoding>,
    },
    /// A choice from the encoding pop-up button of Settings or of the
    /// filename review. `previous` is the choice the menu was opened with;
    /// a menu left open while that choice changed does nothing.
    ChooseEncoding {
        menu: EncodingMenu,
        previous: FilenameChoice,
        encoding: Option<FilenameEncoding>,
    },
    SetExtractionPolicy {
        request: u64,
        policy: ExtractionPolicy,
        choice: arcforge_core::archive::ConflictChoice,
    },
    ChooseExtractionConflict {
        serial: u64,
        row: usize,
        choice: arcforge_core::archive::ConflictChoice,
    },
    /// An option of a pop-up button in a window the workspace draws.
    ChooseInForm {
        window: super::forms::FormWindow,
        row: u16,
        option: usize,
    },
    Files(FilesAction),
    /// Copy Name, Copy Value or Export Value… on the inspector's macOS
    /// metadata (#554).
    AppleDouble(super::apple_double_view::ValueCommand),
}

/// Actions addressed to a row in the Files tree independently of the archive selection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FilesAction {
    Reveal(PathBuf),
    OpenArchive(PathBuf),
    ToggleFolder { path: PathBuf, expand: bool },
    RefreshFolder(PathBuf),
    AddLocation(PathBuf),
    RemoveLocation(PathBuf),
    RenameLocation(PathBuf),
    PinFolder,
    RefreshSelectedFolder,
    UnpinSelectedFolder,
    RenameSelectedFolder,
    MoveSelectedLocation(isize),
    ToggleArchiveCounts,
}

/// One line of a context menu.
///
/// A shell reports the chosen line by its position when the menu is walked
/// in order, a submenu's lines right after the submenu itself, every line
/// counted, separators included (see [`ContextMenu::entry`]).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MenuEntry {
    Item {
        title: String,
        enabled: bool,
        /// A toggle or radio choice has an on/off state. An ordinary
        /// command has no check state.
        checked: Option<bool>,
        /// One of a group of choices that exclude each other, as the views
        /// do. Windows and GNOME mark the chosen one with a dot; macOS uses
        /// a check mark for both kinds.
        radio: bool,
        /// The shortcut the menu bar uses for the same command on this
        /// platform. GNOME Files shows it at the item's trailing edge; the
        /// macOS and Windows guidelines leave shortcuts out of context menus,
        /// since the menu is already the shortcut.
        shortcut: Option<egui::KeyboardShortcut>,
        command: MenuCommand,
    },
    /// A submenu, as Open With is: a cascading menu on macOS and Windows,
    /// a page that slides in on Linux, as GTK 4 popover menus do.
    Submenu {
        title: String,
        enabled: bool,
        entries: Vec<MenuEntry>,
    },
    Separator,
}

impl MenuEntry {
    /// This line and every line inside it.
    pub(super) fn lines(&self) -> usize {
        match self {
            Self::Submenu { entries, .. } => 1 + entries.iter().map(Self::lines).sum::<usize>(),
            Self::Item { .. } | Self::Separator => 1,
        }
    }
}

/// A context menu and the point it opens at, in window points.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextMenu {
    pub entries: Vec<MenuEntry>,
    pub anchor: egui::Pos2,
    /// A menu-bar popup displays its keyboard shortcuts.
    pub show_shortcuts: bool,
}

impl ContextMenu {
    /// The line at `position` in the walk [`MenuEntry`] describes.
    pub fn entry(&self, position: usize) -> Option<&MenuEntry> {
        let mut level = self.entries.as_slice();
        let mut first = 0;
        'level: loop {
            for entry in level {
                if position == first {
                    return Some(entry);
                }
                let lines = entry.lines();
                if position < first + lines {
                    let MenuEntry::Submenu { entries, .. } = entry else {
                        return None;
                    };
                    level = entries;
                    first += 1;
                    continue 'level;
                }
                first += lines;
            }
            return None;
        }
    }
}

/// A menu waiting for the shell's native presentation, or shown by it and
/// waiting for the answer.
#[derive(Clone, Debug)]
pub(super) struct PendingMenu {
    pub menu: ContextMenu,
    #[cfg(any(windows, test))]
    desktop_target: Option<DesktopMenuTarget>,
    #[cfg(any(windows, test))]
    trigger: Option<egui::Rect>,
    pub generation: u64,
    pub shown: bool,
    /// The drawn menu's highlighted item, moved by the pointer and the
    /// arrow keys.
    pub focus: Option<usize>,
    /// The control that had keyboard focus when this menu opened.
    return_focus: Option<egui::Id>,
    /// When (egui input time) the button press that opened the menu
    /// happened, until its release.
    pub press: Option<f64>,
    /// The row a macOS right-click opened the menu for without selecting it,
    /// as Finder does; it gets a ring, and a chosen command acts on it.
    pub target: Option<RowKey>,
    /// The drawn menu's submenu showing in place of the menu, by its index
    /// in `menu.entries`.
    pub submenu: Option<usize>,
    /// Vertical scroll offsets of the root page and the current submenu.
    scroll_offsets: [f32; 2],
    reveal_focus: bool,
    pointer_focus: bool,
    /// When the menu was asked for. A native menu waits a moment for an
    /// Open With list that is being looked up.
    pub opened: std::time::Instant,
    /// The window a drawn menu belongs to: the archive window, or the
    /// Settings window whose pop-up button opened it.
    viewport: egui::ViewportId,
}

impl PendingMenu {
    pub(super) fn restore_keyboard_focus(&self, context: &egui::Context) {
        if let Some(id) = self.return_focus {
            context.memory_mut(|memory| memory.request_focus(id));
        }
    }

    pub(super) fn retains_editor(&self, editor: egui::Id) -> bool {
        self.return_focus == Some(editor)
    }
}

/// macOS and GTK open a context menu on the button press; Windows opens it
/// on the release, with `WM_CONTEXTMENU`.
pub(super) const OPENS_ON_PRESS: bool = !cfg!(windows);

/// Finder and `NSTableView` keep the selection when the user right-clicks
/// a row outside it (`clickedRow`); Explorer and GNOME Files select the row.
const KEEPS_SELECTION: bool = cfg!(target_os = "macos");

/// How far the pointer must move from the opening press before a release
/// over an item chooses it.
/// GTK ignores the release of the press that opened a menu within this
/// many seconds (`MENU_SHELL_TIMEOUT`), so a quick click leaves the menu
/// open; a later release chooses the item under the pointer or closes it.
const OPENING_RELEASE_IGNORED: f64 = 0.5;

/// Context menus show shortcuts only where the platform's own file manager
/// does.
const SHOW_SHORTCUTS: bool = !cfg!(any(target_os = "macos", windows));

/// The item that shows the inspector: named as the macOS menu bar names the
/// same command, and as Explorer and GNOME Files name it elsewhere.
pub(super) const INFO_TITLE: &str = if cfg!(target_os = "macos") {
    "Show Inspector"
} else {
    "Properties"
};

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

/// A menu item that names a command. Windows writes it in sentence case,
/// as its menus do; macOS and Linux keep the title as it is (#502).
pub(super) fn item(
    title: &str,
    enabled: bool,
    shortcut: Option<egui::KeyboardShortcut>,
    command: MenuCommand,
) -> MenuEntry {
    named_item(&platform_case(title), enabled, shortcut, command)
}

/// A menu item whose title is a name, such as a file's or the Recycle
/// Bin's, kept as it is on every platform.
pub(super) fn named_item(
    title: &str,
    enabled: bool,
    shortcut: Option<egui::KeyboardShortcut>,
    command: MenuCommand,
) -> MenuEntry {
    MenuEntry::Item {
        title: title.to_owned(),
        enabled,
        checked: None,
        radio: false,
        shortcut,
        command,
    }
}

/// The opening press (release on Windows) and any Control-click release
/// that would otherwise be mistaken for an ordinary selection click.
pub(super) fn row_context_click(response: &egui::Response) -> (bool, bool) {
    let over = response.container_contains_pointer();
    let (press, control_release) = response.ctx.input(|input| {
        let pointer = &input.pointer;
        let control = cfg!(target_os = "macos") && input.modifiers.ctrl;
        (
            pointer.button_pressed(egui::PointerButton::Secondary)
                || control && pointer.button_pressed(egui::PointerButton::Primary),
            control && pointer.primary_clicked(),
        )
    });
    let click = if OPENS_ON_PRESS {
        over && press
    } else {
        response.container_secondary_clicked()
    };
    (click, over && control_release)
}

impl ArchiveWorkspace {
    /// Ask the host shell to show context menus with the platform's own
    /// menu. The shell takes each request with [`Self::take_context_menu`]
    /// and reports the choice with [`Self::answer_context_menu`].
    pub fn set_native_context_menus(&mut self, native: bool) {
        self.native_context_menus = native;
    }

    /// A context menu for the shell to show, once. A menu whose Open With
    /// list is being looked up waits for it, briefly: a native menu cannot
    /// change once it is open.
    pub fn take_context_menu(&mut self) -> Option<ContextMenu> {
        let mut pending = self.context_menu.take()?;
        let mut menu = None;
        if !pending.shown {
            #[cfg(any(windows, test))]
            if let Some(target) = pending.desktop_target {
                // Windows can return focus before the picker's result arrives.
                // Its completion wakes the UI so the menu can try again.
                if self.native_picker_pending() {
                    self.context_menu = Some(pending);
                    return None;
                }
                // Freeze the entire bar so a command chosen after switching
                // headings still indexes the same generation and editor.
                let menus = self.desktop_menus_with_text_history(
                    super::desktop_menu::caption_edits_text(pending.return_focus),
                );
                pending.menu.entries = if self.caption.headings.len() > 1 {
                    menus
                } else {
                    target.entries(menus)
                };
                pending.generation = self.generation;
            }
            self.refresh_open_with(&mut pending.menu);
            if !self.open_with_looking(&pending.menu) || super::open_with::wait_over(pending.opened)
            {
                pending.shown = true;
                menu = Some(pending.menu.clone());
            } else if let Some(context) = &self.open_with_context {
                // Ask again once the wait is over, if no list arrives first.
                context.request_repaint_after(
                    super::open_with::MENU_WAIT.saturating_sub(pending.opened.elapsed()),
                );
            }
        }
        self.context_menu = Some(pending);
        menu
    }

    /// Put each Open With submenu's current list in `menu`.
    pub(super) fn refresh_open_with(&mut self, menu: &mut ContextMenu) {
        for line in &mut menu.entries {
            let MenuEntry::Submenu { entries, .. } = line else {
                continue;
            };
            let fresh = if let Some(entry) = super::open_with::submenu_entry(entries) {
                self.open_with_entries(entry)
            } else if let Some(entry) = super::open_with::preferred_submenu_entry(entries) {
                self.preferred_editor_entries(entry)
            } else {
                None
            };
            if let Some(fresh) = fresh {
                *entries = fresh;
            }
        }
    }

    /// Whether a list in `menu` is still being looked up.
    fn open_with_looking(&self, menu: &ContextMenu) -> bool {
        let (Some(document), Some(open_with), Some(context)) =
            (&self.document, &self.open_with, &self.open_with_context)
        else {
            return false;
        };
        menu.entries.iter().any(|line| match line {
            MenuEntry::Submenu { entries, .. } => super::open_with::submenu_entry(entries)
                .and_then(|entry| document.entry(entry))
                .is_some_and(|entry| open_with.looking(&entry.name.display, context)),
            _ => false,
        })
    }

    /// The Open With submenu's lines for `entry`, asking for its list when
    /// it is not known. None without the platform's applications.
    pub(super) fn open_with_entries(&mut self, entry: EntryId) -> Option<Vec<MenuEntry>> {
        let name = self.document.as_ref()?.entry(entry)?.name.display.clone();
        let context = self.open_with_context.clone()?;
        let open_with = self.open_with.as_mut()?;
        let listing = open_with.listing(&name, &context);
        let chooser = cfg!(target_os = "macos") || open_with.provider.has_chooser();
        Some(super::open_with::entries(entry, &listing, chooser))
    }

    fn preferred_editor_entries(&mut self, entry: EntryId) -> Option<Vec<MenuEntry>> {
        let name = &self.document.as_ref()?.entry(entry)?.name.display;
        let preferred = self
            .preferred_editors
            .get(&super::open_with::preferred_key(name)?)
            .map(String::as_str);
        let context = self.open_with_context.as_ref()?;
        let listing = self.open_with.as_mut()?.listing(name, context);
        Some(super::open_with::preferred_entries(
            entry, &listing, preferred,
        ))
    }

    /// The item the user chose in the menu from [`Self::take_context_menu`],
    /// by its index in `entries`, or None when the menu was dismissed. A
    /// choice for an archive that has since changed is ignored.
    pub fn answer_context_menu(&mut self, index: Option<usize>, context: &egui::Context) {
        let Some(pending) = self.context_menu.take() else {
            return;
        };
        // A native row menu can take the release of Shift+F10. Forget the
        // press on return so the next bare F10 can focus the File heading.
        if self.windows_workspace && self.native_context_menus {
            context.input_mut(|input| input.keys_down.remove(&egui::Key::F10));
        }
        #[cfg(any(windows, test))]
        if pending.desktop_target.is_some() {
            // TrackPopupMenuEx can consume the release of the key which
            // opened it. Otherwise the next Down looks like auto-repeat.
            context.input_mut(|input| {
                for key in [egui::Key::ArrowDown, egui::Key::Enter, egui::Key::Space] {
                    input.keys_down.remove(&key);
                }
            });
            context.memory_mut(|memory| {
                if let Some(id) = memory.focused()
                    && self.menu_headings.contains(&id)
                {
                    memory.surrender_focus(id);
                }
            });
        }
        if pending.generation != self.generation {
            return;
        }
        #[cfg(any(windows, test))]
        if pending.desktop_target.is_some() {
            pending.restore_keyboard_focus(context);
        }
        if let Some(MenuEntry::Item {
            enabled: true,
            command,
            ..
        }) = index.and_then(|index| pending.menu.entry(index))
            && pending
                .target
                .as_ref()
                .is_none_or(|target| self.select_menu_target(target))
        {
            self.run_menu_command(command.clone(), context);
        }
        pending.restore_keyboard_focus(context);
    }

    /// Open `entries` at `anchor`: natively when the shell shows menus,
    /// otherwise as an egui popup on the next frames.
    pub(super) fn open_context_menu(&mut self, entries: Vec<MenuEntry>, anchor: egui::Pos2) {
        self.open_menu(entries, anchor, false);
    }

    /// Keep a button's hit area for the native menu loop. A context
    /// menu at the pointer has no trigger and takes the ordinary path.
    pub(super) fn open_button_menu(&mut self, entries: Vec<MenuEntry>, bounds: egui::Rect) {
        self.open_context_menu(entries, bounds.left_bottom());
        #[cfg(any(windows, test))]
        if let Some(pending) = &mut self.context_menu {
            pending.trigger = Some(bounds);
        }
    }

    pub(super) fn can_edit_inspector_filename(&self) -> bool {
        !self.source_changed && !self.blocks_selection && self.workspace_idle()
    }

    fn inspector_menu_filename_choice(&self, entry: EntryId) -> Option<FilenameChoice> {
        if self.selected != Some(entry) || !self.can_edit_inspector_filename() {
            return None;
        }
        self.policy.entries.get(&entry).copied()
    }

    pub(super) fn open_inspector_filename_menu(&mut self, entry: EntryId, button: &egui::Response) {
        if self.menu_open() {
            return;
        }
        let Some(previous) = self.inspector_menu_filename_choice(entry) else {
            return;
        };
        let entries = encoding_entries(previous, |encoding| {
            MenuCommand::SetInspectorFilenameEncoding {
                entry,
                previous,
                encoding,
            }
        });
        self.open_choice_menu(entries, button);
    }

    /// The menu of an encoding pop-up button in Settings or the filename
    /// review, which shows `current`.
    pub(super) fn open_encoding_menu(
        &mut self,
        menu: EncodingMenu,
        current: FilenameChoice,
        button: &egui::Response,
    ) {
        if self.menu_open() {
            return;
        }
        let entries = encoding_entries(current, |encoding| MenuCommand::ChooseEncoding {
            menu,
            previous: current,
            encoding,
        });
        self.open_choice_menu(entries, button);
    }

    /// A native menu is waiting for the shell, or a drawn menu is open.
    pub(super) fn menu_open(&self) -> bool {
        self.context_menu.is_some() || self.drawn_menu.is_some()
    }

    /// Open the menu of a pop-up button below it, with the keyboard focus
    /// on its first item and back on the button when it closes. The
    /// shell places its menus over the archive window only, so a button in
    /// another egui window, the Linux Settings window, draws its menu there.
    pub(super) fn open_choice_menu(&mut self, entries: Vec<MenuEntry>, button: &egui::Response) {
        self.open_choice_menu_in(button.ctx.viewport_id(), entries, button.rect, button.id);
    }

    /// The same for a button in the egui window `viewport`. The context of
    /// the button names that window only while it is drawn.
    pub(super) fn open_choice_menu_in(
        &mut self,
        viewport: egui::ViewportId,
        entries: Vec<MenuEntry>,
        bounds: egui::Rect,
        button: egui::Id,
    ) {
        let first = entries.iter().position(selectable);
        self.open_button_menu(entries, bounds);
        if viewport != egui::ViewportId::ROOT
            && let Some(pending) = self.context_menu.take()
        {
            self.drawn_menu = Some(pending);
        }
        let pending = if viewport == egui::ViewportId::ROOT {
            self.opened_menu()
        } else {
            self.drawn_menu.as_mut()
        };
        if let Some(pending) = pending {
            pending.focus = first;
            pending.return_focus = Some(button);
            pending.pointer_focus = false;
            pending.reveal_focus = first.is_some();
            pending.viewport = viewport;
        }
    }

    /// Close a drawn menu of the egui window `viewport`, which has closed.
    pub(super) fn close_drawn_menu_in(&mut self, viewport: egui::ViewportId) {
        if self
            .drawn_menu
            .as_ref()
            .is_some_and(|pending| pending.viewport == viewport)
        {
            self.drawn_menu = None;
        }
    }

    fn can_change_extraction_policy(&self, policy: ExtractionPolicy) -> bool {
        self.extraction.open
            && matches!(self.extraction.state, super::ExtractionState::Editing)
            && self.extraction.metadata_review.is_none()
            && !self.native_picker_pending()
            && policy.is_visible(self.extraction.placement, self.extraction_defaults.flatten)
    }

    pub(super) fn open_extraction_policy_menu(
        &mut self,
        policy: ExtractionPolicy,
        button: &egui::Response,
    ) {
        if self.menu_open() || !self.can_change_extraction_policy(policy) {
            return;
        }
        let current = policy.current(&self.extraction_defaults);
        let entries = policy
            .choices()
            .iter()
            .map(|&choice| MenuEntry::Item {
                title: policy.label(choice).into(),
                enabled: true,
                checked: Some(choice == current),
                radio: true,
                shortcut: None,
                command: MenuCommand::SetExtractionPolicy {
                    request: self.request,
                    policy,
                    choice,
                },
            })
            .collect();
        self.open_choice_menu(entries, button);
    }

    pub(super) fn dismiss_extraction_options_menu(&mut self) {
        let policy_menu = |pending: &Option<PendingMenu>| {
            pending.as_ref().is_some_and(|pending| {
                matches!(
                    pending.menu.entries.first(),
                    Some(MenuEntry::Item {
                        command: MenuCommand::SetExtractionPolicy { .. },
                        ..
                    })
                )
            })
        };
        if policy_menu(&self.context_menu) {
            self.context_menu = None;
        }
        if policy_menu(&self.drawn_menu) {
            self.drawn_menu = None;
        }
    }

    #[cfg(any(windows, test))]
    pub fn windows_menu_trigger(&self) -> Option<egui::Rect> {
        let pending = self.context_menu.as_ref().filter(|menu| menu.shown)?;
        match (pending.desktop_target, self.caption.headings.as_slice()) {
            (Some(_), [button]) => Some(*button),
            _ => pending.trigger,
        }
    }

    #[cfg(any(windows, test))]
    pub fn windows_menu_heading(&self) -> Option<(usize, &[egui::Rect])> {
        let pending = self.context_menu.as_ref()?;
        let DesktopMenuTarget::Heading(index) = pending.desktop_target? else {
            return None;
        };
        (pending.shown && self.caption.headings.len() > 1)
            .then_some((index, self.caption.headings.as_slice()))
    }

    #[cfg(any(windows, test))]
    pub fn set_windows_open_heading(&mut self, active: Option<usize>) {
        self.caption.active = if self.caption.headings.len() == 1 {
            self.context_menu.as_ref().and_then(|pending| {
                (pending.shown && pending.desktop_target.is_some()).then_some(0)
            })
        } else {
            active
        };
    }

    #[cfg(any(windows, test))]
    pub(super) fn open_desktop_menu(
        &mut self,
        target: DesktopMenuTarget,
        anchor: egui::Pos2,
        context: &egui::Context,
    ) {
        let focus = super::desktop_menu::take_caption_menu_focus(context);
        if self.native_context_menus {
            self.open_menu(Vec::new(), anchor, true);
            if let Some(pending) = &mut self.context_menu {
                pending.desktop_target = Some(target);
                pending.return_focus = focus;
            }
        } else {
            let entries = self
                .desktop_menus_with_text_history(super::desktop_menu::caption_edits_text(focus));
            self.open_menu(target.entries(entries), anchor, true);
            if let Some(pending) = &mut self.drawn_menu {
                pending.return_focus = focus;
            }
        }
    }

    #[cfg(any(windows, test))]
    pub(super) fn dismiss_pending_desktop_menu(&mut self) {
        if self
            .context_menu
            .as_ref()
            .is_some_and(|pending| !pending.shown && pending.desktop_target.is_some())
        {
            self.context_menu = None;
        }
    }

    pub(super) fn open_menu(
        &mut self,
        entries: Vec<MenuEntry>,
        anchor: egui::Pos2,
        show_shortcuts: bool,
    ) {
        let mut menu = ContextMenu {
            entries: super::edition::offered(self.edition(), entries),
            anchor,
            show_shortcuts,
        };
        // Ask for an Open With list now, or fill it from what is known.
        self.refresh_open_with(&mut menu);
        let pending = PendingMenu {
            menu,
            #[cfg(any(windows, test))]
            desktop_target: None,
            #[cfg(any(windows, test))]
            trigger: None,
            generation: self.generation,
            shown: false,
            focus: None,
            return_focus: None,
            press: None,
            target: None,
            submenu: None,
            scroll_offsets: [0.0; 2],
            reveal_focus: false,
            pointer_focus: true,
            opened: std::time::Instant::now(),
            viewport: egui::ViewportId::ROOT,
        };
        if self.native_context_menus {
            self.context_menu = Some(pending);
        } else {
            self.drawn_menu = Some(pending);
        }
    }

    /// The menu just opened, native or drawn.
    fn opened_menu(&mut self) -> Option<&mut PendingMenu> {
        if self.native_context_menus {
            self.context_menu.as_mut()
        } else {
            self.drawn_menu.as_mut()
        }
    }

    /// The row an open menu acts on without having selected it.
    pub(super) fn menu_target(&self) -> Option<&RowKey> {
        self.context_menu
            .as_ref()
            .or(self.drawn_menu.as_ref())?
            .target
            .as_ref()
    }

    /// Select the row a menu was opened for, before its command runs. False
    /// when the row is gone or cannot be selected now.
    fn select_menu_target(&mut self, target: &RowKey) -> bool {
        let Some(document) = self.document.clone() else {
            return false;
        };
        let Some(index) = self
            .rows
            .iter()
            .position(|row| super::row_key(&document, *row) == *target)
        else {
            return false;
        };
        self.select_row(index, egui::Modifiers::NONE);
        self.row_selected(target) && self.selection_count() == 1
    }

    /// Build with the selection set to one row, then put the selection back
    /// untouched: no preview, job or other side effect of selecting runs.
    fn with_selection_of<R>(
        &mut self,
        document: &PreparedDocument,
        index: usize,
        build: impl FnOnce(&Self) -> R,
    ) -> R {
        let saved = (
            std::mem::take(&mut self.selected_entries),
            std::mem::take(&mut self.selected_folders),
            std::mem::take(&mut self.selected_staged),
            self.selected.take(),
            self.selected_folder.take(),
            self.selection_anchor.take(),
        );
        if let Some(row) = self.rows.get(index).copied() {
            let key = super::row_key(document, row);
            self.mark_row(&key, true);
            match key {
                RowKey::Entry(id) => self.selected = Some(id),
                RowKey::Folder(path) => {
                    self.selected_folder = Some(path);
                    self.selected = row.entry.map(|entry| document.snapshot.entries[entry].id);
                }
                RowKey::Staged(_) => {}
            }
        }
        let result = build(self);
        (
            self.selected_entries,
            self.selected_folders,
            self.selected_staged,
            self.selected,
            self.selected_folder,
            self.selection_anchor,
        ) = saved;
        result
    }

    pub(super) fn run_menu_command(&mut self, command: MenuCommand, context: &egui::Context) {
        if !self.offers_menu_command(&command) {
            return;
        }
        match command {
            MenuCommand::Workspace(command) => self.dispatch_command(command, context),
            MenuCommand::ExtractTo(path) => self.review_at_place(path),
            MenuCommand::ReviewPreset(choice) => self.review_with_preset(choice),
            MenuCommand::ExtractResults => self.review_filtered_results(),
            MenuCommand::OpenFolder(path) => self.navigate(Some(path), context),
            MenuCommand::RevisitFolder { from, to } => {
                // PendingMenu already guards the document generation. The
                // user can also move within that document before we return.
                if self.windows_workspace
                    && self.can_browse_folders()
                    && self.history.index() == from
                    && self.history.current() == self.folder.as_deref()
                    && let Some(folder) = self.history.revisit(to)
                {
                    self.folder = folder;
                    self.filter(context);
                }
            }
            MenuCommand::OpenItem(entry) => self.open_file_in(
                entry,
                super::open_file::OpenTarget::PreferredEditor,
                context,
            ),
            MenuCommand::OpenArchive(entry) => self.open_entry_as_archive(entry, context),
            MenuCommand::OpenInDefaultApp(entry) => {
                self.open_file_in(entry, super::open_file::OpenTarget::DefaultApp, context)
            }
            MenuCommand::OpenWith { entry, application } => self.open_file_in(
                entry,
                super::open_file::OpenTarget::Application(application),
                context,
            ),
            MenuCommand::OpenWithOther(entry) => {
                self.open_file_in(entry, super::open_file::OpenTarget::Chooser, context)
            }
            MenuCommand::SetPreferredEditor { entry, application } => {
                self.set_preferred_editor(entry, application, context);
            }
            MenuCommand::SetAutomaticEditorSaves { entry, enabled } => {
                if self.workspace_idle()
                    && let Some(document) = &self.document
                    && self.temporary.editors.set_automatic(
                        self.document_token,
                        document,
                        entry,
                        enabled,
                    )
                {
                    self.status = if enabled {
                        "Waiting for completed saves reported by the editor's save hook.".into()
                    } else {
                        "ArcForge will ask before staging editor saves.".into()
                    };
                }
            }
            MenuCommand::ChooseInForm {
                window,
                row,
                option,
            } => self.apply_form_event(
                window,
                arcforge_form::FormEvent::Choose { row, option },
                context,
            ),
            MenuCommand::ShowInfo => self.show_inspector = true,
            MenuCommand::ShowChecksum(algorithm) => self.testing.checksum_algorithm = algorithm,
            MenuCommand::SetInspectorFilenameEncoding {
                entry,
                previous,
                encoding,
            } => {
                if self.inspector_menu_filename_choice(entry) == Some(previous) {
                    let choice = super::filename_encoding_choice(previous, encoding);
                    if choice != previous {
                        self.preview_filename_choice(
                            super::filename_review::ReviewScope::Entry(entry),
                            choice,
                            context,
                        );
                    }
                }
            }
            MenuCommand::ChooseEncoding {
                menu,
                previous,
                encoding,
            } => self.choose_menu_encoding(menu, previous, encoding, context),
            MenuCommand::SetExtractionPolicy {
                request,
                policy,
                choice,
            } => {
                if self.request == request
                    && self.can_change_extraction_policy(policy)
                    && policy.choices().contains(&choice)
                    && policy.current(&self.extraction_defaults) != choice
                {
                    policy.set(&mut self.extraction_defaults, choice);
                }
            }
            MenuCommand::ChooseExtractionConflict {
                serial,
                row,
                choice,
            } => {
                if self.extraction.open
                    && self.extraction_conflict_serial == serial
                    && let super::ExtractionState::Conflicts(conflicts) = &mut self.extraction.state
                    && row < conflicts.rows.len()
                {
                    conflicts.set(row, choice);
                }
            }
            MenuCommand::Files(action) => self.run_files_action(action, context),
            MenuCommand::RecentArchive(change) => self.change_recent_archives(change, context),
            MenuCommand::AppleDouble(command) => self.run_apple_double_command(command, context),
        }
    }

    pub(super) fn open_files_context_menu(
        &mut self,
        row: FavoritesRow,
        anchor: egui::Pos2,
        context: &egui::Context,
        return_focus: Option<egui::Id>,
    ) {
        use self::FilesAction as Action;

        let action =
            |title, enabled, command| item(title, enabled, None, MenuCommand::Files(command));
        let path = row.path;
        let reveal_title = if cfg!(target_os = "macos") {
            "Reveal in Finder"
        } else if cfg!(windows) {
            "Show in File Explorer"
        } else {
            "Show in File Manager"
        };
        // File Explorer is a name.
        let mut entries = vec![named_item(
            reveal_title,
            self.help.desktop.is_some(),
            None,
            MenuCommand::Files(Action::Reveal(path.clone())),
        )];
        match row.kind {
            FavoritesRowKind::Directory { expanded, .. } => {
                let browsing = self.filesystem.is_some();
                entries.extend([
                    action(
                        if expanded {
                            "Collapse Folder"
                        } else {
                            "Expand Folder"
                        },
                        browsing,
                        Action::ToggleFolder {
                            path: path.clone(),
                            expand: !expanded,
                        },
                    ),
                    action(
                        "Refresh Folder",
                        browsing,
                        Action::RefreshFolder(path.clone()),
                    ),
                ]);
                if self.windows_workspace {
                    entries.push(item(
                        "Extract to This Folder…",
                        self.inline_extraction() || self.primary_extraction().enabled,
                        None,
                        MenuCommand::ExtractTo(path.clone()),
                    ));
                }
                let saved = self.favorite_places.iter().any(|place| place.path == path);
                let root = self
                    .filesystem
                    .as_ref()
                    .is_some_and(|browser| browser.roots().iter().any(|place| place.path == path));
                if saved {
                    entries.push(MenuEntry::Separator);
                    if row.depth == 0 {
                        entries.push(action(
                            "Rename Pinned Folder…",
                            true,
                            Action::RenameLocation(path.clone()),
                        ));
                    }
                    entries.push(action("Unpin Folder", true, Action::RemoveLocation(path)));
                } else if !root && !path.starts_with(std::env::temp_dir()) {
                    entries.extend([
                        MenuEntry::Separator,
                        action(
                            "Pin Folder to Sidebar",
                            self.favorite_places.len()
                                < arcforge_core::settings::MAX_FAVORITE_PLACES,
                            Action::AddLocation(path),
                        ),
                    ]);
                }
                entries.push(MenuEntry::Separator);
                let mut counts = action("Show Archive Count", true, Action::ToggleArchiveCounts);
                if let MenuEntry::Item { checked, .. } = &mut counts {
                    *checked = Some(self.show_file_archive_counts);
                }
                entries.push(counts);
            }
            FavoritesRowKind::Archive => {
                let active = self
                    .document
                    .as_ref()
                    .is_some_and(|doc| doc.snapshot.path() == path);
                entries.push(action(
                    if active {
                        "Show Archive Info"
                    } else {
                        "Open Archive"
                    },
                    self.workspace_idle(),
                    Action::OpenArchive(path),
                ));
                if active {
                    entries.extend([
                        MenuEntry::Separator,
                        item(
                            "Rename Archive…",
                            self.can_move_archive(),
                            None,
                            MenuCommand::Workspace(WorkspaceCommand::MoveArchive(
                                super::MoveTarget::Rename,
                            )),
                        ),
                        named_item(
                            super::MOVE_TO_TRASH,
                            self.can_trash_archive(),
                            None,
                            MenuCommand::Workspace(WorkspaceCommand::MoveArchive(
                                super::MoveTarget::Trash,
                            )),
                        ),
                    ]);
                }
            }
            FavoritesRowKind::Notice | FavoritesRowKind::LoadMore => return,
        };
        if return_focus.is_some() {
            self.open_keyboard_menu(entries, anchor, return_focus);
            return;
        }
        self.open_context_menu(entries, anchor);
        let pressed_at = context.input(|input| input.time);
        if let Some(pending) = self.opened_menu() {
            pending.press = OPENS_ON_PRESS.then_some(pressed_at);
        }
    }

    pub(super) fn run_files_action(&mut self, action: FilesAction, context: &egui::Context) {
        if !matches!(action, FilesAction::RefreshSelectedFolder)
            && (!self.workspace_idle() || self.native_picker_pending())
        {
            return;
        }
        match action {
            FilesAction::Reveal(path) => self.reveal_path(path, "The item in Files", context),
            FilesAction::OpenArchive(path) => self.open_files_archive(path, context),
            FilesAction::ToggleFolder { path, expand } => {
                if self.expanded_places.contains(&path) != expand {
                    self.toggle_place(path);
                }
            }
            FilesAction::RefreshFolder(path) => self.refresh_place(path),
            FilesAction::AddLocation(path) => self.add_favorite(path, context),
            FilesAction::RemoveLocation(path) => {
                if let Some(index) = self.favorite_index(&path) {
                    self.remove_favorite(index, context);
                }
            }
            FilesAction::RenameLocation(path) => {
                self.select_files_folder(path);
                self.begin_favorite_label_edit();
            }
            FilesAction::PinFolder => self.request_add_favorite(),
            FilesAction::RefreshSelectedFolder => {
                if let Some(path) = self.selected_place.clone() {
                    self.refresh_place(path);
                }
            }
            FilesAction::UnpinSelectedFolder => self.remove_selected_favorite(context),
            FilesAction::RenameSelectedFolder => self.begin_favorite_label_edit(),
            FilesAction::MoveSelectedLocation(direction) => {
                self.move_selected_favorite(direction, context)
            }
            FilesAction::ToggleArchiveCounts => {
                self.show_file_archive_counts = !self.show_file_archive_counts;
            }
        }
    }

    pub(super) fn open_compact_files_menu(&mut self, bounds: egui::Rect) {
        use FilesAction as Action;

        let selected = self.selected_favorite_index();
        let can_manage = self.workspace_idle() && !self.native_picker_pending();
        let actions = [
            (
                "Refresh Folder",
                self.selected_place.is_some(),
                Action::RefreshSelectedFolder,
            ),
            ("Pin Folder to Sidebar", can_manage, Action::PinFolder),
            (
                "Unpin Folder",
                can_manage && selected.is_some(),
                Action::UnpinSelectedFolder,
            ),
            (
                "Rename Pinned Folder",
                can_manage && selected.is_some(),
                Action::RenameSelectedFolder,
            ),
            (
                "Move Location Up",
                can_manage && selected.is_some_and(|index| index > 0),
                Action::MoveSelectedLocation(-1),
            ),
            (
                "Move Location Down",
                can_manage && selected.is_some_and(|index| index + 1 < self.favorite_places.len()),
                Action::MoveSelectedLocation(1),
            ),
        ];
        self.open_button_menu(
            actions
                .into_iter()
                .map(|(title, enabled, action)| {
                    item(title, enabled, None, MenuCommand::Files(action))
                })
                .collect(),
            bounds,
        );
    }

    /// Handle a secondary click (or a Control-click on macOS) on a row and
    /// open the row menu: on the press on macOS and Linux, on the release on
    /// Windows. A row outside the selection is selected first, as Explorer
    /// and GNOME Files do; on macOS it keeps the selection and gets a ring,
    /// as Finder does, and the menu acts on that row alone.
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
        let (context_click, control_release) = row_context_click(response);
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
            // The release that ends a Control-click is not a selection click.
            return control_release;
        }
        if self.end_inline_rename_elsewhere(&response.ctx) {
            // This click staged the typed name and opens no menu: until the
            // name is staged the selection cannot follow the click, and a
            // menu would act on the renamed row.
            return false;
        }
        let anchor = response
            .ctx
            .pointer_interact_pos()
            .unwrap_or(response.rect.left_bottom());
        let target = (KEEPS_SELECTION && !self.row_selected(row)).then(|| row.clone());
        let entries = if target.is_some() {
            self.with_selection_of(document, index, |workspace| {
                workspace.row_menu(document, row)
            })
        } else {
            if !self.row_selected(row) {
                self.select_row(index, egui::Modifiers::NONE);
            }
            self.row_menu(document, row)
        };
        self.open_context_menu(entries, anchor);
        let pressed_at = response.ctx.input(|input| input.time);
        if let Some(pending) = self.opened_menu() {
            pending.press = OPENS_ON_PRESS.then_some(pressed_at);
            pending.target = target;
        }
        true
    }

    /// Handle a secondary click on the empty area below the rows: clear the
    /// selection, as Finder does, and open the menu for the open folder.
    pub(super) fn empty_area_context_menu(&mut self, response: &egui::Response) {
        let context_click = if OPENS_ON_PRESS {
            response.contains_pointer()
                && response.ctx.input(|input| {
                    let pointer = &input.pointer;
                    pointer.button_pressed(egui::PointerButton::Secondary)
                        || (cfg!(target_os = "macos")
                            && input.modifiers.ctrl
                            && pointer.button_pressed(egui::PointerButton::Primary))
                })
        } else {
            response.secondary_clicked()
        };
        if !context_click || !self.workspace_idle() || self.document.is_none() {
            return;
        }
        if self.end_inline_rename_elsewhere(&response.ctx) {
            return;
        }
        self.clear_selection();
        let anchor = response
            .ctx
            .pointer_interact_pos()
            .unwrap_or(response.rect.left_top());
        let entries = self.background_menu();
        self.open_context_menu(entries, anchor);
        let pressed_at = response.ctx.input(|input| input.time);
        if let Some(pending) = self.opened_menu() {
            pending.press = OPENS_ON_PRESS.then_some(pressed_at);
        }
    }

    pub(super) fn archive_column_menu(&self, heading: Option<super::Column>) -> Vec<MenuEntry> {
        super::columns::menu(
            heading,
            self.column_order,
            self.column_mask,
            self.auto_size_columns,
            self.applied_list_order.folders_first,
            self.can_change_folder_order(),
        )
    }

    /// Ask for the context menu of the control that currently has focus.
    pub(super) fn keyboard_context_menu_pressed(&self, context: &egui::Context) -> bool {
        !context.text_edit_focused()
            && !egui::Popup::is_any_open(context)
            && self.workspace_idle()
            && !self.native_picker_pending()
            && !self.drawn_menu_open()
            && self.context_menu.is_none()
            && context.input_mut(|input| {
                keys::consume(input, egui::Modifiers::SHIFT, egui::Key::F10)
                    || keys::consume(input, egui::Modifiers::NONE, egui::Key::Menu)
            })
    }

    /// Right-click or Shift+F10 on a history arrow shows visits in that
    /// direction, nearest first. Crossing an archive boundary still needs
    /// the ordinary Back or Forward command and its own checks.
    pub(super) fn windows_history_menu(
        &mut self,
        button: &egui::Response,
        back: bool,
        root: &str,
        snapshot: &arcforge_core::archive::ArchiveSnapshot,
    ) {
        if !self.windows_workspace || !button.enabled() || !self.can_browse_folders() {
            return;
        }
        // Never put protected member names in a history menu.
        if snapshot.names_encrypted() || snapshot.inside_encrypted_layer() {
            return;
        }
        let from = self.history.index();
        let steps = self.history.steps();
        let count = if back { from } else { steps.len() - from - 1 };
        if count == 0 || self.menu_open() {
            return;
        }
        let keyboard = button.has_focus() && self.keyboard_context_menu_pressed(&button.ctx);
        if !keyboard && !button.secondary_clicked() {
            return;
        }
        let entries = (1..=count)
            .map(|distance| {
                let to = if back {
                    from - distance
                } else {
                    from + distance
                };
                let title = match &steps[to] {
                    Some(folder) => super::bounded_display(folder.trim_end_matches('/')),
                    None => root.to_owned(),
                };
                named_item(&title, true, None, MenuCommand::RevisitFolder { from, to })
            })
            .collect();
        if keyboard {
            self.open_keyboard_menu(entries, button.rect.left_bottom(), Some(button.id));
        } else {
            self.open_context_menu(
                entries,
                button
                    .interact_pointer_pos()
                    .unwrap_or(button.rect.left_bottom()),
            );
        }
    }

    /// Shift+F10 and the Menu key open the focused column header's menu,
    /// the selected archive row's menu, or the open folder's menu.
    pub(super) fn keyboard_context_menu(
        &mut self,
        context: &egui::Context,
        column_header: Option<(egui::Id, super::Column, egui::Pos2)>,
    ) {
        // Only use a row or header drawn in this layout pass.
        let selected_rect = self.selected_row_rect.take();
        if !self.keyboard_context_menu_pressed(context) {
            return;
        }
        let Some(document) = self.document.clone() else {
            return;
        };
        if let Some((id, column, anchor)) = column_header {
            self.open_keyboard_menu(self.archive_column_menu(Some(column)), anchor, Some(id));
            return;
        }
        let list = self.list_rect;
        let list_corner = list.map_or(egui::pos2(24.0, 24.0), |rect| {
            rect.left_top() + egui::vec2(24.0, 8.0)
        });
        let selected = self
            .rows
            .iter()
            .map(|row| super::row_key(&document, *row))
            .find(|key| self.row_selected(key));
        let (entries, anchor) = match selected {
            Some(row) => {
                // At the selected row while it is in view, otherwise at the
                // top of the list.
                let anchor = selected_rect
                    .filter(|rect| list.is_none_or(|list| list.contains(rect.left_bottom())))
                    .map_or(list_corner, |rect| {
                        rect.left_bottom() + egui::vec2(24.0, 0.0)
                    });
                (self.row_menu(&document, &row), anchor)
            }
            None => (self.background_menu(), list_corner),
        };
        self.open_keyboard_menu(entries, anchor, None);
    }

    fn open_keyboard_menu(
        &mut self,
        entries: Vec<MenuEntry>,
        anchor: egui::Pos2,
        return_focus: Option<egui::Id>,
    ) {
        let first = entries.iter().position(selectable);
        self.open_context_menu(entries, anchor);
        if let Some(pending) = self.opened_menu() {
            pending.focus = first;
            pending.return_focus = return_focus;
            pending.pointer_focus = false;
            pending.reveal_focus = first.is_some();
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
                // A provisional name goes through the filename review first,
                // as a double-click does.
                let can_open = state.can_extract_selected
                    && entry.kind == EntryKind::File
                    && super::password_prompt::check_file(document, entry.id).is_ok();
                let preferred = self.preferred_editor(&entry.name.display);
                // An archive by its name offers the window first; a staged
                // change in this archive turns the command off rather than
                // hiding it (#54). No command here asks how to open a file,
                // as a double-click may (#1057): each says what it does.
                let offer = self.offer_by_name(&document.snapshot, entry.id);
                let can_open_archive = self.workspace_idle()
                    && !self.blocks_selection
                    && self.archive_offer(entry.id).available();
                // An archive's name that cannot be opened, such as an
                // encrypted ZIP entry, keeps the command, turned off.
                let named = offer == arcforge_core::archive::nesting::NestedOffer::ByName
                    || (!offer.available()
                        && !self.is_document(std::path::Path::new(&entry.name.display))
                        && arcforge_core::archive::nesting::named_as_archive(&entry.name.display));
                let open_archive = named.then(|| {
                    item(
                        "Open Archive",
                        can_open_archive,
                        None,
                        MenuCommand::OpenArchive(entry.id),
                    )
                });
                // An editor chosen for the kind is what a double-click
                // opens, so it stays first.
                if preferred.is_none() {
                    entries.extend(open_archive.clone());
                }
                entries.push(item(
                    if preferred.is_some() {
                        self.preferred_editor_titles().0
                    } else {
                        "Open in Default App"
                    },
                    can_open,
                    None,
                    MenuCommand::OpenItem(entry.id),
                ));
                if preferred.is_some() {
                    entries.push(item(
                        "Open in Default App",
                        can_open,
                        None,
                        MenuCommand::OpenInDefaultApp(entry.id),
                    ));
                    entries.extend(open_archive);
                }
                // Finder and Explorer put Open With right below Open.
                if self.open_with.is_some() {
                    entries.push(MenuEntry::Submenu {
                        title: platform_case(super::open_with::TITLE),
                        enabled: can_open,
                        // Filled from the platform's list when the menu
                        // opens; see `refresh_open_with`.
                        entries: super::open_with::entries(
                            entry.id,
                            &super::open_with::Listing::Looking,
                            false,
                        ),
                    });
                    if super::open_with::preferred_key(&entry.name.display).is_some() {
                        entries.push(MenuEntry::Submenu {
                            title: platform_case(self.preferred_editor_titles().1),
                            enabled: can_open,
                            entries: super::open_with::preferred_entries(
                                entry.id,
                                &super::open_with::Listing::Looking,
                                preferred,
                            ),
                        });
                    }
                }
                // Any other file may still hold an archive, which its
                // content shows: an executable, a disk image or a file
                // with a wrong name.
                if offer == arcforge_core::archive::nesting::NestedOffer::ByContent {
                    entries.push(item(
                        "Open as Archive",
                        can_open_archive,
                        None,
                        MenuCommand::OpenArchive(entry.id),
                    ));
                }
                entries.push(item(
                    "Preview",
                    self.can_open_preview_window(),
                    None,
                    MenuCommand::Workspace(WorkspaceCommand::OpenPreviewWindow),
                ));
                if let Some(checked) =
                    self.temporary
                        .editors
                        .automatic(self.document_token, document, entry.id)
                {
                    entries.push(MenuEntry::Item {
                        title: platform_case("Automatically Stage Confirmed Editor Saves"),
                        enabled: checked || can_open,
                        checked: Some(checked),
                        radio: false,
                        shortcut: None,
                        command: MenuCommand::SetAutomaticEditorSaves {
                            entry: entry.id,
                            enabled: !checked,
                        },
                    });
                }
                entries.push(MenuEntry::Separator);
            }
        }
        entries.push(item(
            "Extract Selected…",
            state.can_extract_selected,
            shortcut(command_shift(), egui::Key::R, cfg!(target_os = "macos")),
            MenuCommand::Workspace(WorkspaceCommand::ExtractSelected),
        ));
        if self.document_exports_messages() {
            entries.push(item(
                "Export as EML…",
                state.can_export_messages,
                None,
                MenuCommand::Workspace(WorkspaceCommand::ExportMessages),
            ));
        }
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
        if single && folder.is_some() && self.can_add() {
            entries.extend(add_entries());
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
            self.can_copy_selection(),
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
            INFO_TITLE,
            true,
            shortcut(COMMAND, egui::Key::I, cfg!(target_os = "macos")),
            MenuCommand::ShowInfo,
        ));
        entries
    }

    /// The menu for the open folder, from a click on the empty area.
    pub(super) fn background_menu(&self) -> Vec<MenuEntry> {
        let state = self.toolbar_state();
        let mut entries = vec![item(
            "New Folder",
            state.can_new_folder,
            shortcut(command_shift(), egui::Key::N, true),
            MenuCommand::Workspace(WorkspaceCommand::NewFolder),
        )];
        if cfg!(not(target_os = "macos")) {
            entries.push(item(
                "New Archive…",
                state.can_open,
                shortcut(COMMAND, egui::Key::N, true),
                MenuCommand::Workspace(WorkspaceCommand::NewArchive),
            ));
            entries.push(item(
                "Portable Cleanup…",
                state.can_cleanup,
                None,
                MenuCommand::Workspace(WorkspaceCommand::PortableCleanup),
            ));
        }
        if self.can_add() {
            entries.extend(add_entries());
        }
        entries.extend([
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
        ]);
        entries.extend(
            super::entry_views::VIEWS.map(|(mode, title, key, command)| MenuEntry::Item {
                title: platform_case(&format!("as {title}")),
                enabled: state.can_change_view,
                checked: Some(state.archive_view == mode),
                radio: true,
                shortcut: shortcut(COMMAND, key, true),
                command: MenuCommand::Workspace(command),
            }),
        );
        entries.extend([
            MenuEntry::Separator,
            item(
                INFO_TITLE,
                true,
                shortcut(COMMAND, egui::Key::I, cfg!(target_os = "macos")),
                MenuCommand::ShowInfo,
            ),
        ]);
        entries
    }

    /// Draw a menu that no native shell shows, until the user picks an item
    /// or dismisses it. Rows span the menu, with the shortcut at the
    /// trailing edge, as GTK menus have them. The pointer and the arrow keys
    /// move the highlight; Return or Space chooses it, Escape dismisses. A
    /// submenu slides in place of the menu, as in a GTK 4 popover menu, with
    /// a row that goes back at its top: Right opens it, Left goes back.
    pub(super) fn show_drawn_menu(&mut self, context: &egui::Context) {
        if self.modal_archive_alert_pending() {
            self.drawn_menu = None;
            return;
        }
        // A drawn menu shows an Open With list as soon as it arrives.
        if let Some(mut pending) = self.drawn_menu.take() {
            self.refresh_open_with(&mut pending.menu);
            self.drawn_menu = Some(pending);
        }
        let Some(pending) = &mut self.drawn_menu else {
            return;
        };
        if pending.viewport != context.viewport_id() {
            return;
        }
        if pending.generation != self.generation {
            self.drawn_menu = None;
            return;
        }
        let first = !pending.shown;
        if first && pending.return_focus.is_none() {
            pending.return_focus = context.memory(|memory| memory.focused());
        }
        pending.shown = true;
        let menu = pending.menu.clone();
        let rows = drawn_rows(&menu, pending.submenu);
        let enabled: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.selectable())
            .map(|(index, _)| index)
            .collect();
        let none = egui::Modifiers::NONE;
        let (down, up, right, left, activate, escape) = context.input_mut(|input| {
            (
                keys::consume(input, none, egui::Key::ArrowDown),
                keys::consume(input, none, egui::Key::ArrowUp),
                keys::consume(input, none, egui::Key::ArrowRight),
                keys::consume(input, none, egui::Key::ArrowLeft),
                keys::consume(input, none, egui::Key::Enter)
                    || keys::consume(input, none, egui::Key::Space),
                keys::consume(input, none, egui::Key::Escape),
            )
        });
        if down || up || right || left {
            // The menu owns arrows, including wrapping and submenu navigation.
            context.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
        }
        if down || up {
            pending.focus = step_focus(pending.focus, &enabled, down);
        }
        let reveal_focus = std::mem::take(&mut pending.reveal_focus) || down || up;
        // The release of the press that opened the menu, as GTK handles it:
        // soon after the press it leaves the menu open; later it chooses the
        // item under the pointer, or closes the menu anywhere else. It never
        // counts as a click elsewhere.
        let (now, released, pointer, pointer_input) = context.input(|input| {
            (
                input.time,
                input.pointer.any_released(),
                input.pointer.latest_pos(),
                input.pointer.delta() != egui::Vec2::ZERO
                    || input
                        .events
                        .iter()
                        .any(|event| matches!(event, egui::Event::MouseWheel { .. })),
            )
        });
        let holding = pending.press.is_some();
        let pointer_over_menu = pointer.is_some_and(|position| {
            context.layer_id_at(position)
                == Some(egui::LayerId::new(egui::Order::Foreground, drawn_menu_id()))
        });
        if reveal_focus {
            pending.pointer_focus = false;
        } else if holding || (pointer_over_menu && pointer_input) {
            pending.pointer_focus = true;
        }
        let opening_release = if released {
            pending
                .press
                .take()
                .map(|pressed| now - pressed > OPENING_RELEASE_IGNORED)
        } else {
            None
        };
        let focus = pending.focus;
        let mut activated = activate.then_some(focus).flatten();
        if right && focus.is_some_and(|index| matches!(rows[index], DrawnRow::Submenu { .. })) {
            activated = focus;
        }
        let mut back = left && pending.submenu.is_some();
        let mut hovered = None;
        let layout_rows = drawn_rows(&menu, None)
            .into_iter()
            .chain(
                menu.entries
                    .iter()
                    .enumerate()
                    .filter_map(|(index, entry)| {
                        matches!(entry, MenuEntry::Submenu { .. }).then_some(index)
                    })
                    .flat_map(|index| drawn_rows(&menu, Some(index))),
            )
            .collect::<Vec<_>>();
        let page = usize::from(pending.submenu.is_some());
        let content_bounds = context.content_rect();
        let area = egui::Area::new(drawn_menu_id())
            .kind(egui::UiKind::Menu)
            .order(egui::Order::Foreground)
            .fixed_pos(menu.anchor)
            .constrain_to(content_bounds)
            .show(context, |ui| {
                egui::containers::menu::menu_style(ui.style_mut());
                let frame = egui::Frame::menu(ui.style());
                let scroll_height =
                    (content_bounds.height() - frame.total_margin().sum().y).max(0.0);
                frame.show(ui, |ui| {
                    // The shared Area reuses its previous size, which may have
                    // come from a short popup or submenu.
                    ui.set_max_height(scroll_height);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    show_menu_scroll_bar(ui);
                    // One width for the menu and its submenus, so a page
                    // that slides in keeps the menu's edges.
                    let layout = DrawnLayout::measure(
                        ui,
                        &layout_rows,
                        menu.show_shortcuts || SHOW_SHORTCUTS,
                    );
                    use egui::scroll_area::ScrollSource;
                    let scroll = egui::ScrollArea::vertical()
                        .max_height(scroll_height)
                        .min_scrolled_height(0.0)
                        .vertical_scroll_offset(pending.scroll_offsets[page])
                        .scroll_source(ScrollSource::SCROLL_BAR | ScrollSource::MOUSE_WHEEL)
                        .animated(false)
                        .show(ui, |ui| {
                            for (index, row) in rows.iter().enumerate() {
                                if matches!(row, DrawnRow::Separator) {
                                    ui.add(egui::Separator::default().spacing(DRAWN_SEPARATOR));
                                    continue;
                                }
                                let focused = focus == Some(index);
                                let (response, over) = layout.row(
                                    ui,
                                    row,
                                    !pending.pointer_focus && focused,
                                    pending.pointer_focus,
                                    pointer.filter(|_| holding),
                                );
                                if reveal_focus && focused {
                                    response.scroll_to_me(None);
                                    response.request_focus();
                                }
                                if over && row.selectable() {
                                    hovered = Some(index);
                                }
                                if response.clicked() {
                                    activated = Some(index);
                                }
                            }
                        });
                    crate::appearance::name_scroll_bars(ui.ctx(), scroll.id);
                    pending.scroll_offsets[page] = scroll.state.clamped_offset().y;
                });
            });
        if let Some(pending) = &mut self.drawn_menu
            && pending.pointer_focus
        {
            pending.focus = hovered;
        }
        if opening_release == Some(true) {
            activated = activated.or(hovered);
        }
        let mut chosen = None;
        match activated.map(|index| &rows[index]) {
            Some(DrawnRow::Entry(MenuEntry::Item { command, .. })) => {
                chosen = Some(command.clone())
            }
            Some(DrawnRow::Submenu { index, .. }) => {
                if let Some(pending) = &mut self.drawn_menu {
                    let opened = drawn_rows(&menu, Some(*index));
                    pending.submenu = Some(*index);
                    pending.scroll_offsets[1] = 0.0;
                    // The keyboard lands on the submenu's first item; the
                    // pointer highlights what it is over.
                    pending.focus = (activate || right)
                        .then(|| opened.iter().skip(1).position(DrawnRow::selectable))
                        .flatten()
                        .map(|position| position + 1);
                    pending.reveal_focus = pending.focus.is_some();
                }
            }
            Some(DrawnRow::Back(_)) => back = true,
            _ => {}
        }
        if back && let Some(pending) = &mut self.drawn_menu {
            let parent = pending.submenu.take();
            // The keyboard returns to the submenu's row; the pointer
            // highlights what it is over.
            pending.focus = if activate || left { parent } else { None };
            pending.reveal_focus = pending.focus.is_some();
        }
        let dismissed = escape
            || (opening_release == Some(true) && hovered.is_none())
            || (!first && opening_release.is_none() && area.response.clicked_elsewhere());
        if chosen.is_some() || dismissed {
            let pending = self.drawn_menu.take();
            if (chosen.is_some() || escape)
                && let Some(menu) = &pending
            {
                menu.restore_keyboard_focus(context);
            }
            if let (Some(command), Some(pending)) = (chosen, pending)
                && pending
                    .target
                    .as_ref()
                    .is_none_or(|target| self.select_menu_target(target))
            {
                self.run_menu_command(command, context);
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

/// An item the highlight can rest on.
fn selectable(entry: &MenuEntry) -> bool {
    matches!(
        entry,
        MenuEntry::Item { enabled: true, .. } | MenuEntry::Submenu { enabled: true, .. }
    )
}

/// A row of the drawn menu's page: the menu, or a submenu below the row
/// that goes back.
#[derive(Clone, Copy)]
enum DrawnRow<'a> {
    Entry(&'a MenuEntry),
    /// Opens the submenu at `index` in the menu.
    Submenu {
        entry: &'a MenuEntry,
        index: usize,
    },
    /// Goes back to the menu from the submenu with this title.
    Back(&'a str),
    Separator,
}

impl DrawnRow<'_> {
    fn selectable(&self) -> bool {
        match self {
            Self::Entry(entry) | Self::Submenu { entry, .. } => selectable(entry),
            Self::Back(_) => true,
            Self::Separator => false,
        }
    }
}

/// The rows of the menu's page, or of the submenu at `submenu`.
fn drawn_rows(menu: &ContextMenu, submenu: Option<usize>) -> Vec<DrawnRow<'_>> {
    fn row((index, entry): (usize, &MenuEntry)) -> DrawnRow<'_> {
        match entry {
            MenuEntry::Separator => DrawnRow::Separator,
            MenuEntry::Submenu { .. } => DrawnRow::Submenu { entry, index },
            MenuEntry::Item { .. } => DrawnRow::Entry(entry),
        }
    }
    match submenu.and_then(|index| menu.entries.get(index)) {
        Some(MenuEntry::Submenu { title, entries, .. }) => {
            // A submenu holds no further submenus.
            std::iter::once(DrawnRow::Back(title))
                .chain(std::iter::once(DrawnRow::Separator))
                .chain(entries.iter().map(|entry| match entry {
                    MenuEntry::Separator => DrawnRow::Separator,
                    _ => DrawnRow::Entry(entry),
                }))
                .collect()
        }
        _ => menu.entries.iter().enumerate().map(row).collect(),
    }
}

/// The next enabled item after (or before) `focus`, wrapping around.
fn step_focus(focus: Option<usize>, enabled: &[usize], down: bool) -> Option<usize> {
    let position = focus.and_then(|focus| enabled.iter().position(|index| *index == focus));
    let count = enabled.len();
    if count == 0 {
        return None;
    }
    let next = match (position, down) {
        (None, true) => 0,
        (None, false) => count - 1,
        (Some(position), true) => (position + 1) % count,
        (Some(position), false) => (position + count - 1) % count,
    };
    Some(enabled[next])
}

/// Space above and below a drawn separator.
const DRAWN_SEPARATOR: f32 = 6.0;
/// Horizontal padding inside a drawn row.
const DRAWN_PADDING: f32 = 10.0;
/// The column for check marks and radio dots, when a menu has them.
const DRAWN_MARK: f32 = 16.0;
/// Room between a title and its shortcut.
const DRAWN_GAP: f32 = 24.0;
/// The column of a submenu row's arrow and of the back row's arrow.
const DRAWN_ARROW: f32 = 16.0;

/// The width and row height of a drawn menu, measured from its items.
struct DrawnLayout {
    width: f32,
    height: f32,
    mark: f32,
    show_shortcuts: bool,
}

impl DrawnLayout {
    fn measure(ui: &egui::Ui, rows: &[DrawnRow<'_>], show_shortcuts: bool) -> Self {
        let font = egui::TextStyle::Button.resolve(ui.style());
        let context = ui.ctx();
        let text_width = |text: &str| {
            ui.fonts_mut(|fonts| {
                fonts
                    .layout_no_wrap(text.to_owned(), font.clone(), egui::Color32::WHITE)
                    .size()
                    .x
            })
        };
        let mark = if rows.iter().any(|row| {
            matches!(
                row,
                DrawnRow::Entry(MenuEntry::Item {
                    checked: Some(_),
                    ..
                })
            )
        }) {
            DRAWN_MARK
        } else {
            0.0
        };
        let widest = rows
            .iter()
            .filter_map(|row| match row {
                DrawnRow::Entry(MenuEntry::Item {
                    title, shortcut, ..
                }) => {
                    let shortcut = shortcut.filter(|_| show_shortcuts).map_or(0.0, |shortcut| {
                        DRAWN_GAP + text_width(&crate::keys::shortcut_text(context, &shortcut))
                    });
                    Some(text_width(title) + shortcut)
                }
                DrawnRow::Submenu {
                    entry: MenuEntry::Submenu { title, .. },
                    ..
                } => Some(text_width(title) + DRAWN_GAP + DRAWN_ARROW),
                DrawnRow::Back(title) => Some(text_width(title) + 2.0 * (DRAWN_ARROW + DRAWN_GAP)),
                _ => None,
            })
            .fold(0.0_f32, f32::max);
        Self {
            width: (widest + mark + 2.0 * DRAWN_PADDING).max(160.0),
            height: (ui.text_style_height(&egui::TextStyle::Button) + 12.0).round(),
            mark,
            show_shortcuts,
        }
    }

    fn row(
        &self,
        ui: &mut egui::Ui,
        row: &DrawnRow<'_>,
        highlighted: bool,
        pointer_focus: bool,
        held_pointer: Option<egui::Pos2>,
    ) -> (egui::Response, bool) {
        let (title, enabled, checked, radio, shortcut, arrow) = match row {
            DrawnRow::Entry(MenuEntry::Item {
                title,
                enabled,
                checked,
                radio,
                shortcut,
                ..
            }) => (title.as_str(), *enabled, *checked, *radio, *shortcut, None),
            DrawnRow::Submenu {
                entry: MenuEntry::Submenu { title, enabled, .. },
                ..
            } => (title.as_str(), *enabled, None, false, None, Some(false)),
            DrawnRow::Back(title) => (*title, true, None, false, None, Some(true)),
            _ => {
                return (
                    ui.allocate_response(egui::Vec2::ZERO, egui::Sense::hover()),
                    false,
                );
            }
        };
        let sense = if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let (rect, response) = ui.allocate_exact_size(egui::vec2(self.width, self.height), sense);
        // A held opening press can highlight a visible row without normal hover.
        let over = response.hovered()
            || held_pointer.is_some_and(|position| response.interact_rect.contains(position));
        let visuals = ui.visuals();
        if enabled && (highlighted || (pointer_focus && over)) {
            ui.painter().rect_filled(
                rect,
                visuals.widgets.hovered.corner_radius,
                visuals.widgets.hovered.weak_bg_fill,
            );
        }
        let color = if enabled {
            visuals.text_color()
        } else {
            visuals.weak_text_color()
        };
        let font = egui::TextStyle::Button.resolve(ui.style());
        let left = rect.left() + DRAWN_PADDING;
        let center = rect.center().y;
        if checked == Some(true) {
            let mark = egui::pos2(left + DRAWN_MARK / 2.0 - 2.0, center);
            paint_menu_mark(ui.painter(), mark, radio, color);
        }
        // GTK's pan-end and pan-start arrows: a chevron at the trailing edge
        // of a submenu row, and at the leading edge of the row that goes
        // back, whose title is centered.
        let chevron = |x: f32, back: bool| {
            let stroke = egui::Stroke::new(1.5, color);
            let (tip, tail) = if back { (-2.5, 2.5) } else { (2.5, -2.5) };
            ui.painter().line_segment(
                [
                    egui::pos2(x + tail, center - 4.5),
                    egui::pos2(x + tip, center),
                ],
                stroke,
            );
            ui.painter().line_segment(
                [
                    egui::pos2(x + tip, center),
                    egui::pos2(x + tail, center + 4.5),
                ],
                stroke,
            );
        };
        match arrow {
            Some(true) => {
                chevron(left + DRAWN_ARROW / 2.0, true);
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    title,
                    font.clone(),
                    color,
                );
            }
            Some(false) => {
                chevron(rect.right() - DRAWN_PADDING - DRAWN_ARROW / 2.0, false);
                ui.painter().text(
                    egui::pos2(left + self.mark, center),
                    egui::Align2::LEFT_CENTER,
                    title,
                    font.clone(),
                    color,
                );
            }
            None => {
                ui.painter().text(
                    egui::pos2(left + self.mark, center),
                    egui::Align2::LEFT_CENTER,
                    title,
                    font.clone(),
                    color,
                );
            }
        }
        if let Some(shortcut) = shortcut.filter(|_| self.show_shortcuts) {
            ui.painter().text(
                egui::pos2(rect.right() - DRAWN_PADDING, center),
                egui::Align2::RIGHT_CENTER,
                crate::keys::shortcut_text(ui.ctx(), &shortcut),
                font,
                visuals.weak_text_color(),
            );
        }
        response.widget_info(|| menu_item_info(title, enabled, checked, radio));
        (response, over)
    }
}

pub(super) fn paint_menu_mark(
    painter: &egui::Painter,
    center: egui::Pos2,
    radio: bool,
    color: egui::Color32,
) {
    if radio {
        painter.circle_filled(center, 3.0, color);
    } else {
        painter.add(egui::Shape::line(
            vec![
                center + egui::vec2(-4.0, 0.0),
                center + egui::vec2(-1.0, 3.0),
                center + egui::vec2(4.0, -3.5),
            ],
            egui::Stroke::new(1.5, color),
        ));
    }
}

pub(super) fn menu_item_info(
    title: &str,
    enabled: bool,
    checked: Option<bool>,
    radio: bool,
) -> egui::WidgetInfo {
    let Some(checked) = checked else {
        return egui::WidgetInfo::labeled(egui::Role::MenuItem, enabled, title);
    };
    let role = if radio {
        egui::Role::MenuItemRadio
    } else {
        egui::Role::MenuItemCheckBox
    };
    egui::WidgetInfo::selected(role, enabled, checked, title)
}

fn add_entries() -> [MenuEntry; 3] {
    let command = |title, command| item(title, true, None, MenuCommand::Workspace(command));
    [
        command(
            "Add Files…",
            WorkspaceCommand::AddFiles(UpdateMode::AddReplace),
        ),
        command(
            "Add Folder…",
            WorkspaceCommand::AddFolder(UpdateMode::AddReplace),
        ),
        MenuEntry::Submenu {
            title: platform_case("Update from Disk"),
            enabled: true,
            entries: vec![
                command(
                    "Update Files…",
                    WorkspaceCommand::AddFiles(UpdateMode::UpdateNewer),
                ),
                command(
                    "Update Folder…",
                    WorkspaceCommand::AddFolder(UpdateMode::UpdateNewer),
                ),
                command(
                    "Freshen Files…",
                    WorkspaceCommand::AddFiles(UpdateMode::Freshen),
                ),
                command(
                    "Freshen Folder…",
                    WorkspaceCommand::AddFolder(UpdateMode::Freshen),
                ),
                MenuEntry::Separator,
                command(
                    "Synchronize Folder…",
                    WorkspaceCommand::AddFolder(UpdateMode::Synchronize),
                ),
            ],
        },
    ]
}
