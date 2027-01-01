//! The menu bar for Windows and the portable shell.

use arcforge_core::archive::UpdateMode;
use arcforge_core::settings::ListView;
use egui::{Key, KeyboardShortcut, Modifiers};

use super::new_archive::platform_case;
use super::{
    Appearance, ArchiveWorkspace, FilesAction, FilterStart, HelpItem, ListingFormat, ListingScope,
    MenuCommand, MenuEntry, MoveTarget, PresetChoice, PresetMenu, ToolbarState,
    WorkspaceCommand as Command, appearance, entry_views, preferences,
    preset_use::{EDIT_PRESETS, NO_PRESET},
};

const CLOSE_ARCHIVE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::W);
const SEARCH_ARCHIVE: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::F);
const SEARCH_FILES: KeyboardShortcut = KeyboardShortcut::new(
    Modifiers::COMMAND.plus(if cfg!(target_os = "macos") {
        Modifiers::ALT
    } else {
        Modifiers::SHIFT
    }),
    Key::F,
);

fn pane_shortcut(macos: bool, forward: bool) -> KeyboardShortcut {
    if macos {
        KeyboardShortcut::new(
            Modifiers::COMMAND | Modifiers::ALT,
            if forward {
                Key::ArrowRight
            } else {
                Key::ArrowLeft
            },
        )
    } else {
        KeyboardShortcut::new(
            if forward {
                Modifiers::NONE
            } else {
                Modifiers::SHIFT
            },
            Key::F6,
        )
    }
}

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug)]
pub(super) enum DesktopMenuTarget {
    All,
    Heading(usize),
}

#[cfg(any(windows, test))]
#[derive(Default)]
pub(super) struct Caption {
    pub(super) headings: Vec<egui::Rect>,
    pub(super) active: Option<usize>,
    toggle: bool,
}

#[cfg(any(windows, test))]
impl DesktopMenuTarget {
    pub(super) fn entries(self, menus: Vec<MenuEntry>) -> Vec<MenuEntry> {
        match self {
            Self::All => menus,
            Self::Heading(index) => match menus.into_iter().nth(index) {
                Some(MenuEntry::Submenu { entries, .. }) => entries,
                _ => Vec::new(),
            },
        }
    }
}

/// Placement in the shared desktop menu bar. AppKit builds its own app menu.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SettingsMenu {
    File,
    Edit,
    Plasma,
}

impl SettingsMenu {
    fn current() -> Self {
        if !cfg!(target_os = "linux") {
            Self::File
        } else if super::kdialog::on_plasma() {
            Self::Plasma
        } else {
            Self::Edit
        }
    }

    fn item(self, state: &ToolbarState) -> MenuEntry {
        let title = match self {
            Self::File => "Settings…",
            Self::Edit => "Preferences…",
            Self::Plasma => "Configure ArcForge…",
        };
        action(title, state.can_open_settings, Command::OpenSettings)
    }
}

const GO_ITEMS: [(&str, egui::KeyboardShortcut, Command); 4] = [
    (
        "Back",
        egui::KeyboardShortcut::new(egui::Modifiers::ALT, egui::Key::ArrowLeft),
        Command::GoBack,
    ),
    (
        "Forward",
        egui::KeyboardShortcut::new(egui::Modifiers::ALT, egui::Key::ArrowRight),
        Command::GoForward,
    ),
    (
        // A folder, or a file as a double-click opens it (#54, #1057).
        "Open",
        egui::KeyboardShortcut::new(egui::Modifiers::NONE, egui::Key::Enter),
        Command::OpenSelectedFolder,
    ),
    (
        "Enclosing Folder",
        egui::KeyboardShortcut::new(egui::Modifiers::ALT, egui::Key::ArrowUp),
        Command::GoToEnclosingFolder,
    ),
];

pub(super) fn action(title: &str, enabled: bool, command: Command) -> MenuEntry {
    super::row_menu::item(
        title,
        enabled,
        shortcut(&command),
        MenuCommand::Workspace(command),
    )
}

fn marked(title: &str, enabled: bool, checked: bool, radio: bool, command: Command) -> MenuEntry {
    MenuEntry::Item {
        title: platform_case(title),
        enabled,
        checked: Some(checked),
        radio,
        shortcut: shortcut(&command),
        command: MenuCommand::Workspace(command),
    }
}

fn shortcut(command: &Command) -> Option<KeyboardShortcut> {
    let ctrl = Modifiers::COMMAND;
    let shift_ctrl = ctrl | Modifiers::SHIFT;
    let (modifiers, key) = match command {
        Command::NewArchive => (ctrl, Key::N),
        Command::OpenArchive => (ctrl, Key::O),
        Command::CloseArchive => return Some(CLOSE_ARCHIVE),
        Command::Save => (ctrl, Key::S),
        Command::SaveAs => (shift_ctrl, Key::S),
        Command::AddFiles(UpdateMode::AddReplace) => (ctrl, Key::D),
        Command::NewFolder => (shift_ctrl, Key::N),
        Command::OpenSettings => (ctrl, Key::Comma),
        Command::Undo => (ctrl, Key::Z),
        Command::Redo if cfg!(windows) => (ctrl, Key::Y),
        Command::Redo => (shift_ctrl, Key::Z),
        Command::Cut => (ctrl, Key::X),
        Command::Copy => (ctrl, Key::C),
        Command::Paste => (ctrl, Key::V),
        Command::RenameSelected => (Modifiers::NONE, Key::F2),
        Command::DeleteSelected => (Modifiers::NONE, Key::Delete),
        Command::SelectAll => (ctrl, Key::A),
        Command::TestArchive => (ctrl, Key::T),
        Command::ShowActivity => (ctrl, Key::J),
        Command::FindCommand => (shift_ctrl, Key::P),
        Command::QuitApplication if !cfg!(windows) => (ctrl, Key::Q),
        Command::NewWindow => (ctrl | Modifiers::ALT, Key::N),
        Command::RefreshSelectedPlace => (Modifiers::NONE, Key::F5),
        Command::FocusSearch => return Some(SEARCH_ARCHIVE),
        Command::FocusFilesSearch => return Some(SEARCH_FILES),
        Command::FocusPreviousPane => return Some(pane_shortcut(cfg!(target_os = "macos"), false)),
        Command::FocusNextPane => return Some(pane_shortcut(cfg!(target_os = "macos"), true)),
        Command::OpenPreviewWindow => (Modifiers::NONE, Key::Space),
        Command::ToggleFavorites => (ctrl, Key::B),
        Command::ToggleHiddenFiles if !cfg!(any(windows, target_os = "macos")) => (ctrl, Key::H),
        #[cfg(windows)]
        Command::ToggleDocumentFullScreen => (Modifiers::NONE, Key::F11),
        Command::Help(HelpItem::Documentation) => (Modifiers::NONE, Key::F1),
        _ => {
            let (_, _, key, _) = entry_views::VIEWS.iter().find(|view| &view.3 == command)?;
            (ctrl, *key)
        }
    };
    Some(KeyboardShortcut::new(modifiers, key))
}

fn submenu(title: &str, enabled: bool, entries: Vec<MenuEntry>) -> MenuEntry {
    MenuEntry::Submenu {
        title: platform_case(title),
        enabled,
        entries,
    }
}

/// A heading of the drawn menu bar. Tab passes over it, as over a native menu
/// bar; F10, an access key or a screen reader's focus request reaches it (#710).
fn menu_heading(ui: &mut egui::Ui, enabled: bool, button: egui::Button<'_>) -> egui::Response {
    use egui::accesskit::Action;

    let id = ui.next_auto_id();
    let focused = enabled && super::focused_or_requested(ui, id);
    let sense = if focused {
        egui::Sense::click()
    } else {
        egui::Sense::CLICK
    };
    let response = ui.add_enabled(enabled, button.sense(sense));
    if response.enabled() {
        debug_assert_eq!(response.id, id, "the heading takes the next automatic ID");
        ui.ctx()
            .accesskit_node_builder(id, |node| node.add_action(Action::Focus));
    }
    response
}

/// Left and Right move the focus between the headings while no menu is open.
fn arrow_to_heading(ui: &egui::Ui, headings: &[&egui::Response]) {
    let Some(index) = headings.iter().position(|heading| heading.has_focus()) else {
        return;
    };
    let offset = if consume_plain_key(ui, egui::Key::ArrowLeft) {
        headings.len() - 1
    } else if consume_plain_key(ui, egui::Key::ArrowRight) {
        1
    } else {
        return;
    };
    // Otherwise egui also goes to the nearest widget in that direction.
    ui.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
    headings[(index + offset) % headings.len()].request_focus();
}

/// Down on a focused heading opens its menu, as in a native menu bar.
fn opens_focused_heading(ui: &egui::Ui, response: &egui::Response) -> bool {
    let opens =
        response.enabled() && response.has_focus() && consume_plain_key(ui, egui::Key::ArrowDown);
    if opens {
        // Otherwise egui also goes to the nearest widget below the bar.
        ui.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
    }
    opens
}

fn opens_with_access_key(ui: &egui::Ui, key: egui::Key) -> bool {
    use egui::{Event, Modifiers};

    ui.input_mut(|input| {
        let mut matched = false;
        let mut after_access_key = false;
        input.events.retain(|event| {
            // egui-winit appends printable Text directly after the Key event
            // that produced it. Consume that pair so the focused editor does
            // not insert the menu mnemonic.
            if std::mem::take(&mut after_access_key) && matches!(event, Event::Text(_)) {
                return false;
            }
            after_access_key = matches!(event,
                Event::Key { key: pressed_key, modifiers, pressed: true, .. }
                    if *pressed_key == key && modifiers.matches_logically(Modifiers::ALT)
            );
            matched |= after_access_key;
            !after_access_key
        });
        matched
    })
}

fn heading_access_key(title: &str) -> egui::Key {
    use egui::Key;
    match title {
        "File" => Key::F,
        "Edit" => Key::E,
        "View" => Key::V,
        "Go" => Key::G,
        "Archive" => Key::A,
        "Settings" => Key::S,
        _ => Key::H,
    }
}

fn consume_plain_key(ui: &egui::Ui, target: egui::Key) -> bool {
    consume_single_press(ui, KeyboardShortcut::new(Modifiers::NONE, target))
}

fn consume_single_press(ui: &egui::Ui, shortcut: KeyboardShortcut) -> bool {
    ui.input_mut(|input| {
        let mut pressed = false;
        input.events.retain(|event| {
            if let egui::Event::Key {
                key,
                modifiers,
                pressed: true,
                repeat,
                ..
            } = event
                && *key == shortcut.logical_key
                && modifiers.matches_exact(shortcut.modifiers)
            {
                pressed |= !repeat;
                return false;
            }
            true
        });
        pressed
    })
}

/// Remove the key press that chose a menu item. The menu gives the keyboard
/// back in the same frame, and the control that gets it would also take the
/// key (#724).
fn consume_choosing_key(context: &egui::Context) {
    use egui::{Event, Key};

    context.input_mut(|input| {
        input.events.retain(|event| match event {
            Event::Key {
                key: Key::Enter | Key::Space,
                pressed: true,
                ..
            } => false,
            Event::Text(text) => text != " ",
            _ => true,
        });
    });
}

#[derive(Clone, Copy, Default)]
pub(super) struct MenuReturnFocus {
    id: Option<egui::Id>,
    cursor: Option<egui::text::CCursorRange>,
}

impl MenuReturnFocus {
    pub(super) fn focused(context: &egui::Context) -> Self {
        let id = context.memory(|memory| memory.focused());
        let cursor = id
            .and_then(|id| egui::TextEdit::load_state(context, id))
            .and_then(|state| state.cursor.char_range());
        Self { id, cursor }
    }

    #[cfg(windows)]
    pub(super) fn restore_editor(self, context: &egui::Context) {
        if let Some(editor) = self.id
            && egui::TextEdit::load_state(context, editor).is_some()
        {
            context.memory_mut(|memory| memory.request_focus(editor));
            self.restore_cursor(context, editor);
            context.request_repaint();
        }
    }

    fn restore_cursor(self, context: &egui::Context, id: egui::Id) {
        if let Some(cursor) = self.cursor
            && let Some(mut state) = egui::TextEdit::load_state(context, id)
        {
            // egui collapses the selection when a menu owns focus. Its
            // text history compares the cursor range as well as the text.
            state.cursor.set_char_range(Some(cursor));
            egui::TextEdit::store_state(context, id, state);
        }
    }
}

pub(super) struct PendingTextHistory {
    focus: MenuReturnFocus,
    generation: u64,
    frame: u64,
    redo: bool,
}

fn menu_return_focus_id(context: &egui::Context) -> egui::Id {
    egui::Id::unique((context.viewport_id(), "desktop-menu-return-focus"))
}

pub(super) fn restore_menu_keyboard_focus(context: &egui::Context) {
    let id = menu_return_focus_id(context);
    let previous = context.data_mut(|data| {
        let previous = data.get_temp::<MenuReturnFocus>(id);
        data.remove::<MenuReturnFocus>(id);
        previous
    });
    if let Some(previous) = previous {
        if let Some(editor) = previous.id {
            previous.restore_cursor(context, editor);
            if context.input(|input| input.pointer.any_click()) {
                context.data_mut(|data| data.insert_temp(id.with("after-layout"), previous));
            }
        }
        context.memory_mut(|memory| {
            if let Some(id) = previous.id {
                memory.request_focus(id);
            } else if let Some(current) = memory.focused() {
                memory.surrender_focus(current);
            }
        });
    }
}

pub(super) fn finish_menu_keyboard_focus(context: &egui::Context) {
    let id = menu_return_focus_id(context).with("after-layout");
    if let Some(previous) = context.data_mut(|data| data.remove_temp::<MenuReturnFocus>(id))
        && let Some(editor) = previous.id
    {
        // A widget rendered after the menu can surrender focus on the same
        // outside click. Restore it after layout if the command left no focus.
        let focus = context.memory(|memory| memory.focused());
        if focus.is_none() {
            context.memory_mut(|memory| memory.request_focus(editor));
            previous.restore_cursor(context, editor);
        }
    }
}

pub(super) fn menu_retains_editor(context: &egui::Context, editor: egui::Id) -> bool {
    let id = menu_return_focus_id(context);
    context.data(|data| {
        data.get_temp::<MenuReturnFocus>(id)
            .and_then(|focus| focus.id)
            == Some(editor)
            || data
                .get_temp::<MenuReturnFocus>(id.with("after-layout"))
                .and_then(|focus| focus.id)
                == Some(editor)
    })
}

fn remember_menu_focus(context: &egui::Context) {
    let id = menu_return_focus_id(context);
    let previous = MenuReturnFocus::focused(context);
    context.data_mut(|data| {
        if data.get_temp::<MenuReturnFocus>(id).is_none() {
            data.insert_temp(id, previous);
        }
    });
}

#[cfg(any(windows, test))]
pub(super) fn take_caption_menu_focus(context: &egui::Context) -> Option<egui::Id> {
    let id = menu_return_focus_id(context);
    let saved = context.data_mut(|data| {
        let saved = data.get_temp::<MenuReturnFocus>(id);
        data.remove::<MenuReturnFocus>(id);
        saved
    });
    saved
        .map_or_else(
            || context.memory(|memory| memory.focused()),
            |focus| focus.id,
        )
        .filter(|id| {
            *id == super::pane_focus::Pane::Archive.id()
                || egui::TextEdit::load_state(context, *id).is_some()
        })
}

// A caption menu can hand focus back to the list or to an editor.
// Only the latter should enable text Undo and Redo.
#[cfg(any(windows, test))]
pub(super) fn caption_edits_text(focus: Option<egui::Id>) -> bool {
    focus.is_some_and(|id| id != super::pane_focus::Pane::Archive.id())
}

struct DesktopHeading<'a> {
    title: &'a str,
    access_key: egui::Key,
    response: egui::Response,
    entries: &'a [MenuEntry],
}

/// egui gives its menu bar and every open menu the menu role and no name, so
/// AT-SPI could not tell the bar from a menu or say which menu opened (#689).
/// `role` and `name` go to the menu `ui` belongs to.
fn describe_enclosing_menu(ui: &egui::Ui, role: Option<egui::accesskit::Role>, name: Option<&str>) {
    let Some(menu) = ui
        .stack()
        .iter()
        .find(|frame| frame.kind() == Some(egui::UiKind::Menu))
    else {
        return;
    };
    ui.ctx().accesskit_node_builder(menu.unique_id, |node| {
        if let Some(role) = role {
            node.set_role(role);
        }
        if let Some(name) = name {
            node.set_label(name);
        }
    });
}

/// A menu title that opens a menu: a menu item with a pop-up menu, expanded
/// while the menu is open, as GTK and Qt menu bars present theirs.
fn describe_menu_opener(response: &egui::Response, open: bool) {
    use egui::accesskit::{HasPopup, Role};

    response.ctx.accesskit_node_builder(response.id, |node| {
        node.set_role(Role::MenuItem);
        node.set_has_popup(HasPopup::Menu);
        node.set_expanded(open);
    });
}

impl DesktopHeading<'_> {
    fn popup_id(&self) -> egui::Id {
        egui::Popup::default_response_id(&self.response)
    }

    fn open(&self, context: &egui::Context) {
        let popup = self.popup_id();
        if !egui::Popup::is_id_open(context, popup) {
            context.data_mut(|data| data.insert_temp(popup.with("opening"), ()));
        }
        self.response.request_focus();
        egui::Popup::open_id(context, popup);
        context.request_repaint();
    }
}

#[derive(Default, PartialEq, Eq)]
enum MenuItemFocus {
    #[default]
    None,
    Action,
    Submenu,
}

fn menu_item_content(
    title: &str,
    mark_column: bool,
    checked: Option<bool>,
    radio: bool,
) -> egui::Atoms<'_> {
    if !mark_column {
        return egui::Atoms::new(title);
    }
    let mark = egui::Atom::paint(egui::vec2(12.0, 10.0), move |ui, args| {
        if checked == Some(true) {
            super::row_menu::paint_menu_mark(
                ui.painter(),
                args.rect.center(),
                radio,
                args.fallback_text_color,
            );
        }
    });
    egui::Atoms::new((mark, title))
}

impl ArchiveWorkspace {
    pub(super) fn desktop_window_shortcuts(&mut self, ui: &mut egui::Ui) {
        #[cfg(windows)]
        if !self.forms_block_workspace(ui.ctx())
            && !self.preview_window_focused(ui.ctx())
            && !egui::Popup::is_any_open(ui.ctx())
            && consume_single_press(ui, KeyboardShortcut::new(Modifiers::NONE, Key::F11))
        {
            self.dispatch_command(Command::ToggleDocumentFullScreen, ui.ctx());
        }
        if !ui.ctx().os().is_mac()
            && self.document.is_some()
            && !self.show_open_path
            && !self.extraction.open
            && !self.forms_block_workspace(ui.ctx())
            && !self.preview_window_focused(ui.ctx())
            && !egui::Popup::is_any_open(ui.ctx())
            && consume_single_press(ui, CLOSE_ARCHIVE)
        {
            self.dispatch_command(Command::CloseArchive, ui.ctx());
        }
    }

    /// Win32 observed a press and release of Alt without a chord.
    #[cfg(any(windows, test))]
    pub fn toggle_windows_menu_focus(&mut self) {
        self.caption.toggle = true;
    }

    #[cfg(any(windows, test))]
    pub(super) fn show_windows_title_bar(
        &mut self,
        ui: &mut egui::Ui,
        height: f32,
        caption_buttons: f32,
    ) -> f32 {
        use egui::{Align, Button, Key, Layout, RichText, pos2, vec2};

        let entries = self.desktop_menus_for_input(ui.ctx());
        self.caption_search = None;
        let mut title = self.portable_window_title();
        if self.windows_workspace && title.ends_with(" - ArcForge") {
            title.truncate(title.len() - " - ArcForge".len());
            title.push_str(" – ArcForge");
        }
        let scale = height / 48.0;
        // The native caption buttons set a fixed physical height. Keep the
        // title and menu inside it and move a taller search to the client.
        let mut font = super::typography::regular(13.0 * scale);
        let line = ui.fonts_mut(|fonts| fonts.row_height(&font));
        let room = height - 8.0 * scale;
        if line > room {
            font.size *= room / line;
        }
        let search_fits = ui.text_style_height(&egui::TextStyle::Body) + 10.0 <= height;
        let settings = self.windows_workspace && self.form_window_open(super::FormWindow::Settings);
        let enabled = !settings && !self.inline_filename_review();
        let focused = ui.input(|input| input.focused);
        let alt =
            std::mem::take(&mut self.caption.toggle) && focused && self.caption.active.is_none();
        if !focused || ui.input(|input| input.key_pressed(Key::Escape)) {
            self.dismiss_pending_desktop_menu();
        }
        let caption_text = super::appearance::system_contrast(ui.ctx()).map(|colors| {
            if focused {
                colors.caption_text
            } else {
                colors.inactive_caption_text
            }
        });
        egui::Panel::top("windows_title_bar")
            .show_separator_line(!self.windows_workspace)
            .exact_size(height)
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let band = egui::Rect::from_min_size(
                    ui.max_rect().min,
                    vec2(ui.available_width(), height),
                );
                let menu_width = (band.width() - caption_buttons).max(0.0);
                if self.windows_workspace {
                    // Skip the native rectangle only while DWM paints it.
                    // Full-height controls share the document background.
                    let native = if self.windows_caption_buttons.is_some() {
                        egui::Vec2::ZERO
                    } else {
                        vec2(
                            caption_buttons,
                            self.windows_title_bar.map_or(height, |metrics| metrics[2]),
                        )
                    };
                    super::windows_workspace::caption_surface(ui, band, native);
                    if let Some(state) = self.windows_caption_buttons {
                        let group = egui::Rect::from_min_max(
                            pos2(band.left() + menu_width, band.top()),
                            band.max,
                        );
                        super::windows_workspace::caption_buttons(ui, group, state);
                    }
                }
                let compact = menu_width < 206.0 * scale;
                // Give Alt/F10 and the native popup tracker the complete heading
                // row. The same hierarchy remains available in More at rest.
                let menu_keys = ui.input(|input| {
                    input.key_pressed(Key::F10)
                        || input.events.iter().any(|event| {
                            matches!(event, egui::Event::Key {
                        modifiers, pressed: true, .. } if modifiers.alt)
                        })
                });
                let menu_visible = !self.windows_workspace
                    || alt
                    || menu_keys
                    || self.caption.active.is_some()
                    || !self.show_desktop_toolbar
                    || ui.memory(|m| {
                        m.focused()
                            .is_some_and(|id| self.menu_headings.contains(&id))
                    });
                let mut popup = None;
                let mut menu_right = band.left();
                let mut menu_point = band.left_bottom();
                let mut headings = Vec::new();
                ui.allocate_ui_with_layout(
                    vec2(menu_width, height),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        if !menu_visible {
                            return;
                        }
                        if let Some(color) = caption_text {
                            // Unframed headings sit on the DWM caption color.
                            // Active and hovered buttons keep their Highlight pair.
                            ui.visuals_mut().widgets.inactive.fg_stroke.color = color;
                            ui.visuals_mut().widgets.noninteractive.fg_stroke.color = color;
                        }
                        ui.spacing_mut().item_spacing.x = 2.0 * scale;
                        ui.add_space(6.0 * scale);
                        let selection = ui.visuals().selection;
                        let inactive = ui.visuals().widgets.inactive.fg_stroke.color;
                        let tracking = self.caption.active.is_some();
                        let button = |label: &str, active: bool| {
                            let mut text = RichText::new(label).font(font.clone());
                            if active {
                                text = text.color(selection.stroke.color);
                            } else if tracking {
                                text = text.color(inactive);
                            }
                            let button = Button::new(text)
                                .min_size(vec2(38.0 * scale, height - 8.0 * scale))
                                .frame_when_inactive(active);
                            if active {
                                button.fill(selection.bg_fill)
                            } else if tracking {
                                // The native menu has the pointer. The last
                                // egui hover can still be on the old heading.
                                button
                                    .fill(egui::Color32::TRANSPARENT)
                                    .stroke(egui::Stroke::NONE)
                            } else {
                                button
                            }
                        };
                        if compact {
                            let response = menu_heading(
                                ui,
                                enabled,
                                button("Menu", self.caption.active.is_some()),
                            );
                            menu_point.x = response.rect.left();
                            menu_right = response.rect.right();
                            if response.clicked() || opens_focused_heading(ui, &response) {
                                popup = Some((DesktopMenuTarget::All, menu_point));
                            }
                            headings.push(response);
                        } else {
                            for (index, entry) in entries.iter().enumerate() {
                                let MenuEntry::Submenu { title, .. } = entry else {
                                    continue;
                                };
                                let response = menu_heading(
                                    ui,
                                    enabled,
                                    button(title.as_str(), self.caption.active == Some(index)),
                                );
                                menu_right = response.rect.right();
                                let key =
                                    enabled && opens_with_access_key(ui, heading_access_key(title));
                                if response.clicked() || key || opens_focused_heading(ui, &response)
                                {
                                    popup = Some((
                                        DesktopMenuTarget::Heading(index),
                                        pos2(response.rect.left(), band.bottom()),
                                    ));
                                }
                                headings.push(response);
                            }
                        }
                    },
                );
                self.menu_headings = headings.iter().map(|heading| heading.id).collect();
                self.caption.headings.clear();
                for (index, heading) in headings.iter().enumerate() {
                    let mut bounds = heading.rect;
                    bounds.set_bottom(band.bottom());
                    self.caption.headings.push(bounds);
                    let open = self.caption.active == Some(index);
                    ui.ctx().accesskit_node_builder(heading.id, |node| {
                        node.set_has_popup(egui::accesskit::HasPopup::Menu);
                        node.set_expanded(open);
                    });
                }
                if enabled && let Some(first) = headings.first() {
                    if consume_plain_key(ui, Key::F10) || alt {
                        if let Some(current) = headings.iter().find(|heading| heading.has_focus()) {
                            current.surrender_focus();
                            restore_menu_keyboard_focus(ui.ctx());
                        } else {
                            remember_menu_focus(ui.ctx());
                            first.request_focus();
                        }
                    } else if let Some(current) =
                        headings.iter().find(|heading| heading.has_focus())
                        && ui.input(|input| input.key_pressed(Key::Escape))
                    {
                        current.surrender_focus();
                        restore_menu_keyboard_focus(ui.ctx());
                    } else {
                        arrow_to_heading(ui, &headings.iter().collect::<Vec<_>>());
                    }
                }
                if compact && enabled {
                    for (index, entry) in entries.iter().enumerate() {
                        if let MenuEntry::Submenu { title, .. } = entry
                            && opens_with_access_key(ui, heading_access_key(title))
                        {
                            popup = Some((DesktopMenuTarget::Heading(index), menu_point));
                        }
                    }
                }
                if headings
                    .iter()
                    .any(|heading| heading.is_pointer_button_down_on())
                {
                    remember_menu_focus(ui.ctx());
                }
                if let Some((target, anchor)) = popup {
                    self.open_desktop_menu(target, anchor, ui.ctx());
                } else if ui.input(|input| input.pointer.any_released()) {
                    let id = menu_return_focus_id(ui.ctx());
                    ui.ctx().data_mut(|data| data.remove::<MenuReturnFocus>(id));
                }

                let mut left = menu_right + 13.0 * scale;
                let mut right = band.right() - caption_buttons - 8.0 * scale;
                if !menu_visible
                    && right - left > 64.0 * scale
                    && let Some(icon) = super::arcforge_page::icon(ui.ctx())
                {
                    let side = 26.0 * scale;
                    ui.painter().image(
                        icon,
                        egui::Rect::from_center_size(
                            pos2(left + side * 0.5, band.center().y + scale),
                            vec2(side, side),
                        ),
                        egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                        egui::Color32::WHITE,
                    );
                    left += side + 7.0 * scale;
                }
                if self.windows_workspace
                    && !settings
                    && search_fits
                    && right - left >= 350.0 * scale
                {
                    let width = (band.width() * 0.33)
                        .clamp(170.0 * scale, 420.0 * scale)
                        .min(right - left - 140.0 * scale);
                    let x = (band.center().x - width / 2.0)
                        .clamp(left + 90.0 * scale, right - width - 48.0 * scale);
                    // Keep the search centred below the one-DIP frame edge,
                    // rounded to a whole physical pixel at fractional scales.
                    let pixels = ui.ctx().pixels_per_point();
                    let inset = pixels.round() / pixels;
                    let bounds = egui::Rect::from_min_size(
                        pos2(x, band.top() + inset),
                        vec2(width, height - inset),
                    );
                    self.caption_search = Some(bounds);
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(bounds)
                            .layout(Layout::left_to_right(Align::Center)),
                        |ui| {
                            ui.set_clip_rect(bounds);
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let clear = !self.query.is_empty();
                            self.archive_search_field(
                                ui,
                                self.workspace_idle(),
                                (width - if clear { 34.0 } else { 0.0 }).max(20.0),
                            );
                            if !clear {
                                let icon = egui::Rect::from_center_size(
                                    pos2(bounds.right() - 18.75 * scale, bounds.center().y),
                                    vec2(13.0, 13.0) * scale,
                                );
                                super::paint_icon(
                                    ui.painter(),
                                    icon,
                                    super::LineIcon::Search,
                                    super::quiet_color(ui),
                                );
                            }
                            if clear {
                                let response = ui.add_enabled(
                                    self.toolbar_state().can_search,
                                    Button::new("×").min_size(vec2(24.0, 22.0)),
                                );
                                response.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::Role::Button,
                                        response.enabled(),
                                        "Clear search",
                                    )
                                });
                                if response.on_hover_text("Clear search").clicked() {
                                    self.dispatch_command(
                                        Command::SearchQuery(String::new()),
                                        ui.ctx(),
                                    );
                                    self.dispatch_command(Command::FocusSearch, ui.ctx());
                                }
                            }
                        },
                    );
                    right = x - 12.0 * scale;
                }
                if right - left > 36.0 * scale {
                    let color = caption_text.unwrap_or_else(|| {
                        if self.windows_workspace && focused && !ui.visuals().dark_mode {
                            egui::Color32::from_rgb(48, 52, 58)
                        } else if focused {
                            ui.visuals().text_color()
                        } else {
                            ui.visuals().weak_text_color()
                        }
                    });
                    let mut layout =
                        egui::text::LayoutJob::simple_singleline(title, font.clone(), color);
                    layout.wrap.max_width = right - left;
                    layout.wrap.max_rows = 1;
                    layout.wrap.break_anywhere = true;
                    let title = ui.painter().layout_job(layout);
                    let half = title.size().x / 2.0;
                    let x = if self.windows_workspace {
                        left + half
                    } else {
                        band.center()
                            .x
                            .clamp(left + half, (right - half).max(left + half))
                    };
                    ui.painter().galley(
                        pos2(x - half, band.center().y - title.size().y / 2.0),
                        title,
                        color,
                    );
                }
                (menu_right + 5.0 * scale).min(band.right() - caption_buttons)
            })
            .inner
    }

    /// The current menu-bar commands and checked states for the native shell.
    pub fn desktop_menus(&self) -> Vec<MenuEntry> {
        self.desktop_menus_with_text_history(false)
    }

    /// Menu state for a window with live keyboard focus.
    pub fn desktop_menus_for_input(&self, context: &egui::Context) -> Vec<MenuEntry> {
        let id = menu_return_focus_id(context);
        let return_focus = context.data(|data| data.get_temp::<MenuReturnFocus>(id));
        let edits_text = if let Some(previous) = return_focus {
            previous
                .id
                .is_some_and(|id| egui::TextEdit::load_state(context, id).is_some())
        } else {
            context.text_edit_focused()
        };
        self.desktop_menus_with_text_history(edits_text)
    }

    pub(super) fn desktop_menus_with_text_history(&self, edits_text: bool) -> Vec<MenuEntry> {
        self.menus_for_session(edits_text, SettingsMenu::current())
    }

    pub(super) fn menus_for_session(
        &self,
        edits_text: bool,
        settings: SettingsMenu,
    ) -> Vec<MenuEntry> {
        let state = self.toolbar_state();
        let mut view = view(&state);
        view.extend([
            MenuEntry::Separator,
            action(
                "Focus Previous Pane",
                state.can_cycle_panes,
                Command::FocusPreviousPane,
            ),
            action(
                "Focus Next Pane",
                state.can_cycle_panes,
                Command::FocusNextPane,
            ),
        ]);
        view.push(action(
            if self.show_desktop_toolbar {
                "Hide Toolbar"
            } else {
                "Show Toolbar"
            },
            true,
            Command::ToggleDesktopToolbar,
        ));
        view.extend([
            MenuEntry::Separator,
            action("Activity", true, Command::ShowActivity),
        ]);
        #[cfg(windows)]
        view.push(action(
            if self.windows_full_screen {
                "Exit Full Screen"
            } else {
                "Enter Full Screen"
            },
            self.workspace_idle(),
            Command::ToggleDocumentFullScreen,
        ));
        let mut edit = self.desktop_edit_menu(&state, edits_text);
        if settings == SettingsMenu::Edit {
            edit.extend([MenuEntry::Separator, settings.item(&state)]);
        }
        let mut menus = vec![
            submenu("File", true, self.file_menu(&state, settings)),
            submenu("Edit", true, edit),
            submenu("View", true, view),
            submenu(
                "Go",
                true,
                GO_ITEMS
                    .into_iter()
                    .zip([
                        state.can_go_back,
                        state.can_go_forward,
                        state.can_open_selected_folder,
                        state.can_go_to_enclosing_folder,
                    ])
                    .map(|((title, shortcut, command), enabled)| {
                        super::row_menu::item(
                            title,
                            enabled,
                            Some(shortcut),
                            MenuCommand::Workspace(command),
                        )
                    })
                    .collect(),
            ),
            submenu("Archive", true, archive_menu(&state)),
        ];
        if settings == SettingsMenu::Plasma {
            menus.push(submenu("Settings", true, vec![settings.item(&state)]));
        }
        menus.push(submenu("Help", true, self.desktop_help_menu()));
        super::edition::offered(self.edition(), menus)
    }

    pub(super) fn desktop_go_shortcut(&mut self, ui: &egui::Ui) {
        if ui.ctx().os().is_mac() || !self.history_input_available(ui.ctx()) {
            return;
        }
        let idle = self.workspace_idle();
        let available = [
            idle && self.can_step(true),
            idle && self.can_step(false),
            self.can_open_selected(),
            self.can_go_up(),
        ];
        let another_control_has_focus = !self.archive_receives_navigation(ui.ctx())
            || (ui.ctx().egui_wants_keyboard_input() && !self.focus_archive_pane_anchor(ui.ctx()));
        let command = ui.input_mut(|input| {
            let mut action = None;
            input.events.retain(|event| {
                let egui::Event::Key {
                    key,
                    modifiers,
                    pressed: true,
                    repeat,
                    ..
                } = event
                else {
                    return true;
                };
                // Let Enter activate a focused widget before interpreting it as Open Folder.
                if *key == egui::Key::Enter && another_control_has_focus {
                    return true;
                }
                let Some(((_, _, command), enabled)) =
                    GO_ITEMS
                        .iter()
                        .zip(available)
                        .find(|((_, shortcut, _), _)| {
                            *key == shortcut.logical_key
                                && modifiers.matches_exact(shortcut.modifiers)
                        })
                else {
                    return true;
                };
                // Ignore repeats and unavailable directions, even if they precede a valid press.
                if !repeat && enabled && action.is_none() {
                    action = Some(command.clone());
                }
                false
            });
            action
        });
        if let Some(command) = command {
            self.dispatch_command(command, ui.ctx());
        }
    }

    #[cfg(any(windows, test))]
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
        let menus = self.desktop_menus_for_input(ui.ctx());
        let keyboard_available = self.workspace_idle()
            && self.marquee.is_none()
            && !self.show_open_path
            && !self.extraction.open
            && !self.forms_block_workspace(ui.ctx())
            && !self.preview_window_focused(ui.ctx())
            && !self.drawn_menu_open()
            && ui.input(|input| input.focused);
        // Without its AppKit shell, a macOS window still has a full-size
        // content view: the menu bar starts below the title bar (#664).
        let title_bar = self.title_bar_overlap(ui.ctx()).round().clamp(0.0, 120.0) as i8;
        egui::Panel::top("desktop_menu_bar")
            .frame(
                egui::Frame::NONE
                    .fill(super::chrome_color(ui))
                    .inner_margin(egui::Margin {
                        left: 8,
                        right: 8,
                        top: 2 + title_bar,
                        bottom: 2,
                    }),
            )
            .show(ui, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    describe_enclosing_menu(ui, Some(egui::accesskit::Role::MenuBar), None);
                    let alert_pending = self.modal_archive_alert_pending();
                    if alert_pending {
                        ui.disable();
                    }
                    let headings: Vec<_> = menus
                        .iter()
                        .filter_map(|entry| {
                            let MenuEntry::Submenu {
                                title,
                                entries,
                                enabled,
                            } = entry
                            else {
                                return None;
                            };
                            Some(DesktopHeading {
                                title,
                                access_key: heading_access_key(title),
                                response: menu_heading(ui, *enabled, egui::Button::new(title)),
                                entries,
                            })
                        })
                        .collect();
                    self.menu_headings =
                        headings.iter().map(|heading| heading.response.id).collect();
                    for heading in &headings {
                        let open = egui::Popup::is_id_open(ui.ctx(), heading.popup_id());
                        describe_menu_opener(&heading.response, open);
                    }
                    if alert_pending {
                        for heading in &headings {
                            egui::Popup::close_id(ui.ctx(), heading.popup_id());
                        }
                        restore_menu_keyboard_focus(ui.ctx());
                    } else {
                        self.show_desktop_menu_popups(ui, &headings, keyboard_available);
                    }
                });
            });
    }

    fn show_desktop_menu_popups(
        &mut self,
        ui: &egui::Ui,
        headings: &[DesktopHeading<'_>],
        keyboard_available: bool,
    ) {
        use egui::{Key, Popup};

        let context = ui.ctx();
        let return_focus = menu_return_focus_id(context);
        let mut active = headings
            .iter()
            .position(|heading| Popup::is_id_open(context, heading.popup_id()));
        if active.is_none() {
            let heading_pressed = headings.iter().any(|heading| {
                heading.response.is_pointer_button_down_on() || heading.response.clicked()
            });
            if heading_pressed {
                remember_menu_focus(context);
            } else {
                context.data_mut(|data| data.remove::<MenuReturnFocus>(return_focus));
            }
        }

        let keyboard_target = if !keyboard_available {
            None
        } else if self.inline_rename.is_none() && consume_plain_key(ui, Key::F10) {
            if let Some(active) = active {
                Popup::close_id(context, headings[active].popup_id());
                restore_menu_keyboard_focus(context);
                return;
            }
            Some(0)
        } else {
            headings.iter().position(|heading| {
                heading.response.enabled()
                    && (self.inline_rename.is_none() || heading.title == "Edit")
                    && (opens_with_access_key(ui, heading.access_key)
                        || active.is_none() && opens_focused_heading(ui, &heading.response))
            })
        };

        if let Some(target) = keyboard_target {
            if active.is_none() {
                remember_menu_focus(context);
            }
            headings[target].open(context);
            active = Some(target);
        } else if let Some(target) = headings
            .iter()
            .position(|heading| heading.response.clicked())
        {
            if active == Some(target) {
                Popup::close_id(context, headings[target].popup_id());
                restore_menu_keyboard_focus(context);
                return;
            }
            headings[target].open(context);
            active = Some(target);
        } else if let Some(current) = active
            && ui.input(|input| input.pointer.delta() != egui::Vec2::ZERO)
            && let Some(target) = headings
                .iter()
                .position(|heading| heading.response.hovered())
            && target != current
        {
            headings[target].open(context);
            active = Some(target);
        }

        #[cfg(target_os = "linux")]
        self.archive_folders
            .menu(active.is_some_and(|i| headings[i].title == "File"), context);
        let Some(current) = active else {
            if keyboard_available {
                let responses: Vec<_> = headings.iter().map(|heading| &heading.response).collect();
                arrow_to_heading(ui, &responses);
            }
            return;
        };
        let heading = &headings[current];
        let menu_height = context.content_rect().bottom() - heading.response.rect.bottom();
        let opening = context.data_mut(|data| {
            data.remove_temp::<()>(heading.popup_id().with("opening"))
                .is_some()
        });
        let next = Popup::menu(&heading.response)
            .open_memory(None)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                describe_enclosing_menu(ui, None, Some(heading.title));
                let item = self.desktop_menu_lines(ui, heading.entries, menu_height, opening);
                if !keyboard_available
                    || (!heading.response.has_focus() && item == MenuItemFocus::None)
                {
                    return None;
                }
                let offset = if consume_plain_key(ui, Key::ArrowLeft) {
                    headings.len() - 1
                } else if item != MenuItemFocus::Submenu && consume_plain_key(ui, Key::ArrowRight) {
                    1
                } else {
                    return None;
                };
                // Prevent the popup from moving focus back to its own anchor.
                ui.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
                Some((current + offset) % headings.len())
            });
        if let Some(target) = next.and_then(|popup| popup.inner) {
            headings[target].open(context);
        } else if !Popup::is_id_open(context, heading.popup_id()) {
            if context.input(|input| input.key_pressed(Key::Escape)) {
                restore_menu_keyboard_focus(context);
            } else if context.input(|input| input.pointer.any_click())
                && context.data(|data| {
                    data.get_temp::<MenuReturnFocus>(return_focus)
                        .and_then(|focus| focus.id)
                }) == Some(super::rename::editor_id())
            {
                // Choosing outside the menu follows the same rename policy
                // as clicking outside the editor with no menu open.
                self.end_inline_rename_elsewhere(context);
            }
        }
    }

    fn desktop_menu_lines(
        &mut self,
        ui: &mut egui::Ui,
        entries: &[MenuEntry],
        menu_height: f32,
        opening: bool,
    ) -> MenuItemFocus {
        use egui::scroll_area::{ScrollSource, State};

        let frame_height = egui::Frame::popup(ui.style()).total_margin().sum().y;
        let scroll_height = (menu_height - frame_height).max(0.0);
        // An egui popup starts with an estimated area size. Use the actual
        // height below the heading so that first estimate cannot clip the rows.
        ui.set_max_height(scroll_height);
        let scroll_id = "application-menu-scroll";
        let id = ui.make_persistent_id(egui::IdSalt::new(scroll_id));
        if opening {
            // Start the reopened popup without the previous scroll motion.
            State::default().store(ui.ctx(), id);
        }
        let wheel_id = id.with("wheel-input");
        let new_wheel_input = ui.input(|input| {
            input.events.iter().any(|event| {
                matches!(event, egui::Event::MouseWheel { delta, source, .. }
                    if *delta != egui::Vec2::ZERO && *source != egui::MouseWheelSource::Momentum)
            })
        });
        // The input layer can still hold wheel motion from the previous popup.
        // Accept it only after this popup receives a live wheel input.
        let wheel_enabled = ui.data_mut(|data| {
            let enabled = new_wheel_input || (!opening && data.get_temp(wheel_id).unwrap_or(false));
            data.insert_temp(wheel_id, enabled);
            enabled
        });
        super::row_menu::show_menu_scroll_bar(ui);
        let scroll = egui::ScrollArea::vertical()
            .id_salt(scroll_id)
            .max_height(scroll_height)
            .min_scrolled_height(0.0)
            .scroll_source(ScrollSource {
                mouse_wheel: wheel_enabled,
                ..ScrollSource::SCROLL_BAR
            })
            .animated(false)
            .show(ui, |ui| self.desktop_menu_rows(ui, entries, menu_height));
        crate::appearance::name_scroll_bars(ui.ctx(), scroll.id);
        scroll.inner
    }

    fn desktop_menu_rows(
        &mut self,
        ui: &mut egui::Ui,
        entries: &[MenuEntry],
        menu_height: f32,
    ) -> MenuItemFocus {
        let mut focus = MenuItemFocus::None;
        // egui's dark colors for a focused row and an open submenu are those
        // of the menu itself. Every chosen row looks like a hovered one.
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.active.weak_bg_fill = widgets.hovered.weak_bg_fill;
        widgets.open.weak_bg_fill = widgets.hovered.weak_bg_fill;
        // A row never wraps. With a scroll bar the menu gets wider instead.
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        // AT-SPI does not expose keyboard_shortcut yet. Read the OS here
        // because widget_info can call its closure with the context locked.
        let shortcut_in_accessible_name = ui.ctx().os() == egui::os::OperatingSystem::Nix;
        let mark_column = entries.iter().any(|entry| {
            matches!(
                entry,
                MenuEntry::Item {
                    checked: Some(_),
                    ..
                }
            )
        });
        for entry in entries {
            let (response, item) = match entry {
                MenuEntry::Item {
                    title,
                    enabled,
                    checked,
                    radio,
                    shortcut,
                    command,
                } => {
                    let mut button =
                        egui::Button::new(menu_item_content(title, mark_column, *checked, *radio));
                    let shortcut = shortcut.map(|key| crate::keys::shortcut_text(ui.ctx(), &key));
                    if let Some(text) = &shortcut {
                        button = button.shortcut_text(text.as_str());
                    }
                    let response = ui.add_enabled(*enabled, button);
                    response.widget_info(|| {
                        let accessible_name = match &shortcut {
                            Some(key) if shortcut_in_accessible_name => format!("{title} {key}"),
                            _ => title.clone(),
                        };
                        super::row_menu::menu_item_info(
                            &accessible_name,
                            *enabled,
                            *checked,
                            *radio,
                        )
                    });
                    if let Some(shortcut) = shortcut {
                        ui.ctx().accesskit_node_builder(response.id, |node| {
                            node.set_keyboard_shortcut(shortcut);
                        });
                    }
                    if response.clicked() {
                        consume_choosing_key(ui.ctx());
                        restore_menu_keyboard_focus(ui.ctx());
                        self.run_menu_command(command.clone(), ui.ctx());
                        ui.close();
                    }
                    (response, MenuItemFocus::Action)
                }
                MenuEntry::Submenu {
                    title,
                    enabled,
                    entries,
                } => {
                    use egui::containers::menu::{MenuState, SubMenu, SubMenuButton};
                    let id = SubMenu::id_from_widget_id(ui.next_auto_id());
                    let open = MenuState::from_ui(ui, |state, _| state.open_item == Some(id));
                    let inactive = ui.visuals().widgets.inactive;
                    if open {
                        ui.visuals_mut().widgets.inactive = ui.visuals().widgets.open;
                    }
                    let button =
                        egui::Button::new(menu_item_content(title, mark_column, None, false))
                            .right_text(SubMenuButton::arrow_atom(None));
                    let response = ui.add_enabled(*enabled, button);
                    ui.visuals_mut().widgets.inactive = inactive;
                    describe_menu_opener(&response, open);
                    if response.interact_rect.is_positive() {
                        // Keep the focusable row, but anchor its child to the portion inside the
                        // scroll viewport so a clipped row cannot open an offscreen submenu.
                        let mut anchor = response.clone();
                        anchor.rect = response.interact_rect;
                        SubMenu::new().show(ui, &anchor, |ui| {
                            describe_enclosing_menu(ui, None, Some(title));
                            self.desktop_menu_lines(ui, entries, menu_height, !open);
                        });
                    } else if open {
                        MenuState::from_ui(ui, |state, _| state.open_item = None);
                    }
                    (response, MenuItemFocus::Submenu)
                }
                MenuEntry::Separator => {
                    ui.separator();
                    continue;
                }
            };
            if response.has_focus() {
                focus = item;
                if response.gained_focus() && !ui.clip_rect().contains_rect(response.rect) {
                    response.scroll_to_me(None);
                }
            }
        }
        focus
    }

    /// The names of the open folders for a menu, in their order.
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    pub fn archive_folder_titles(&self) -> Vec<String> {
        let mounts = &self.archive_folders.mounts;
        // Filenames are data. Preserve their case on every desktop.
        // Case variants need not be adjacent in the sorted list.
        let mut counts = std::collections::BTreeMap::new();
        let mut paths = std::collections::BTreeMap::new();
        for mount in mounts {
            let key = arcforge_core::archive::escape_display(&mount.label).to_lowercase();
            *counts.entry(key).or_insert(0_usize) += 1;
            let path = mount.origin.as_ref().map(|origin| &origin.path);
            *paths.entry(path).or_insert(0_usize) += 1;
        }
        let title = |mount: &arcforge_platform_fs::archive_folders::MountedArchive| {
            let mut label = arcforge_core::archive::escape_display(&mount.label);
            let duplicate = counts.get(&label.to_lowercase()).is_some_and(|&n| n > 1);
            // The recent archives look the same.
            if duplicate
                && let Some(origin) = &mount.origin
                && paths.get(&Some(&origin.path)) == Some(&1)
            {
                return super::native_path::bounded(&origin.path);
            }
            let shortened = label.chars().count() > 44;
            if shortened {
                let end: String = label.chars().rev().take(15).collect();
                label = label
                    .chars()
                    .take(28)
                    .chain(['…'])
                    .chain(end.chars().rev())
                    .collect();
            }
            if (shortened || duplicate)
                && let Some(name) = mount.key.path.file_name()
            {
                label.push_str(" — ");
                label.push_str(&arcforge_core::archive::escape_display(
                    &name.to_string_lossy(),
                ));
            }
            label
        };
        mounts.iter().map(title).collect()
    }

    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    fn mounted_archives_menu(&self) -> MenuEntry {
        let mounts = &self.archive_folders.mounts;
        let enabled = !mounts.is_empty() && self.workspace_idle() && !self.blocks_selection;
        let entries = mounts
            .iter()
            .zip(self.archive_folder_titles())
            .map(|(mount, title)| MenuEntry::Submenu {
                title,
                enabled,
                entries: vec![
                    action(
                        if cfg!(target_os = "macos") {
                            "Show in Finder"
                        } else {
                            "Open Folder"
                        },
                        enabled,
                        Command::OpenMountedFolder(mount.key.clone()),
                    ),
                    action(
                        if cfg!(windows) {
                            "Close Folder"
                        } else if cfg!(target_os = "macos") {
                            "Eject"
                        } else {
                            "Unmount"
                        },
                        enabled,
                        Command::UnmountArchive(mount.key.clone()),
                    ),
                ],
            })
            .collect();
        let title = if cfg!(target_os = "linux") {
            "Mounted Archives"
        } else {
            "Archive Folders"
        };
        submenu(title, enabled, entries)
    }

    pub(super) fn recent_menu(&self, state: &ToolbarState) -> Vec<MenuEntry> {
        let mut recent: Vec<_> = self
            .recent_archives
            .iter()
            .map(|path| {
                super::row_menu::named_item(
                    &self.recent_archive_name(path),
                    state.can_open,
                    None,
                    MenuCommand::Files(FilesAction::OpenArchive(path.clone())),
                )
            })
            .collect();
        if !recent.is_empty() {
            let removals = self
                .recent_archives
                .iter()
                .map(|path| {
                    super::row_menu::named_item(
                        &self.recent_archive_name(path),
                        true,
                        None,
                        MenuCommand::RecentArchive(super::RecentArchiveChange::Removed(
                            path.clone(),
                        )),
                    )
                })
                .collect();
            recent.extend([
                MenuEntry::Separator,
                submenu("Remove from Recents", true, removals),
                super::row_menu::item(
                    "Clear Recent Archives",
                    true,
                    None,
                    MenuCommand::RecentArchive(super::RecentArchiveChange::Cleared),
                ),
            ]);
        }
        recent
    }

    fn file_menu(&self, state: &ToolbarState, settings: SettingsMenu) -> Vec<MenuEntry> {
        let recent = self.recent_menu(state);
        let mut menu = vec![
            action("New Archive…", state.can_open, Command::NewArchive),
            preset_menu(
                "New Archive with Preset",
                &state.create_presets,
                state.can_open,
                Command::NewArchiveWith,
            ),
            action("Open Archive…", state.can_open, Command::OpenArchive),
            submenu(
                "Open Recent",
                state.can_open && !self.recent_archives.is_empty(),
                recent,
            ),
            action("Open by Path…", state.can_open_by_path, Command::OpenByPath),
            action("Open As…", state.can_open_as, Command::OpenAs),
        ];
        #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
        if !Command::OpenAsFolder.offered_in(self.edition()) {
            // Unpacker says nothing about folders.
        } else if self.archive_folders.installed() {
            menu.push(action(
                if cfg!(target_os = "macos") {
                    "Open as Folder in Finder"
                } else {
                    "Open as Folder"
                },
                self.can_open_as_folder(),
                Command::OpenAsFolder,
            ));
            menu.push(self.mounted_archives_menu());
        } else if let Some(reason) = self.archive_folders.restriction() {
            use arcforge_platform_fs::archive_folders::MountRestriction;
            let title = match reason {
                MountRestriction::Flatpak => "Open as Folder (no mount access in Flatpak)",
                MountRestriction::OldMacOs => "Open as Folder in Finder (needs macOS 13)",
                MountRestriction::AppStore => "Open as Folder in Finder (not in this edition)",
                MountRestriction::Snap => "",
            };
            if !title.is_empty() {
                menu.push(action(title, false, Command::OpenAsFolder));
            }
        }
        if self.managed_windows {
            menu.insert(1, action("New Window", true, Command::NewWindow));
        }
        menu.extend([
            MenuEntry::Separator,
            action("Close Archive", state.can_close, Command::CloseArchive),
            action("Save", state.can_save || state.can_save_as, Command::Save),
            action("Save As…", state.can_save_as, Command::SaveAs),
            action("Revert to Saved", state.can_reopen, Command::ReopenArchive),
            action(
                "Rename Archive…",
                state.can_move_archive,
                Command::MoveArchive(MoveTarget::Rename),
            ),
            submenu("Move Archive To", true, self.move_menu()),
            marked(
                "Direct Mode",
                state.can_toggle_direct_mode,
                state.direct_mode,
                false,
                Command::ToggleDirectMode,
            ),
            MenuEntry::Separator,
            marked(
                "Collect Copied Files",
                state.can_toggle_collect,
                state.collecting,
                false,
                Command::ToggleCollectMode,
            ),
            action(
                "New Archive from Collection…",
                state.can_create_from_collection,
                Command::NewArchiveFromCollection,
            ),
            action(
                "Clear Collection",
                state.can_clear_collection,
                Command::ClearCollection,
            ),
        ]);
        if settings == SettingsMenu::File {
            menu.extend([MenuEntry::Separator, settings.item(state)]);
        }
        menu.extend([
            MenuEntry::Separator,
            action(
                "Cancel Operation",
                state.can_cancel,
                Command::CancelOperation,
            ),
            MenuEntry::Separator,
            // Alt+F4 belongs to the system, so Windows applications do not
            // list it.
            action(
                if cfg!(windows) { "Exit" } else { "Quit" },
                true,
                Command::QuitApplication,
            ),
        ]);
        menu
    }

    pub(super) fn desktop_search_shortcut(&mut self, ui: &egui::Ui) {
        if consume_single_press(ui, SEARCH_FILES) {
            self.dispatch_command(Command::FocusFilesSearch, ui.ctx());
        } else if self.document.is_some()
            && !self.source_changed
            && self.workspace_idle()
            && consume_single_press(ui, SEARCH_ARCHIVE)
        {
            self.dispatch_command(Command::FocusSearch, ui.ctx());
        }
    }

    pub(super) fn desktop_pane_focus_shortcut(&mut self, ui: &egui::Ui) {
        let macos = ui.ctx().os().is_mac();
        for (command, forward) in [
            (Command::FocusPreviousPane, false),
            (Command::FocusNextPane, true),
        ] {
            if consume_single_press(ui, pane_shortcut(macos, forward)) {
                self.dispatch_command(command, ui.ctx());
            }
        }
    }

    fn desktop_edit_menu(&self, state: &ToolbarState, edits_text: bool) -> Vec<MenuEntry> {
        vec![
            action("Undo", edits_text || state.can_undo, Command::Undo),
            action("Redo", edits_text || state.can_redo, Command::Redo),
            MenuEntry::Separator,
            action(
                "Cut",
                state.can_move && self.selection_count() != 0,
                Command::Cut,
            ),
            action("Copy", self.can_copy_selection(), Command::Copy),
            action("Paste", self.can_paste(), Command::Paste),
            action("Rename…", state.can_rename, Command::RenameSelected),
            action("Delete", state.can_delete, Command::DeleteSelected),
            MenuEntry::Separator,
            action("Select All", state.can_select_all, Command::SelectAll),
            action(
                "Select None",
                state.can_clear_selection,
                Command::ClearSelection,
            ),
            action(
                "Select by Filter…",
                state.can_select_by_filter,
                Command::SelectByFilter(FilterStart::Last),
            ),
            action("Search Archive", state.can_search, Command::FocusSearch),
            // Files is the pane's name and keeps its case, as in Files pane.
            super::row_menu::named_item(
                "Search in Files",
                state.can_search_files,
                shortcut(&Command::FocusFilesSearch),
                MenuCommand::Workspace(Command::FocusFilesSearch),
            ),
        ]
    }

    pub(super) fn queue_text_history(&mut self, context: &egui::Context, redo: bool) {
        let focus = MenuReturnFocus::focused(context);
        if focus.id.is_some() {
            self.pending_text_history = Some(PendingTextHistory {
                focus,
                generation: self.generation,
                frame: context.cumulative_frame_nr(),
                redo,
            });
            context.request_repaint();
        }
    }

    pub(super) fn apply_pending_text_history(&mut self, context: &egui::Context) {
        if self
            .pending_text_history
            .as_ref()
            .is_none_or(|pending| pending.frame == context.cumulative_frame_nr())
        {
            return;
        }
        let Some(pending) = self.pending_text_history.take() else {
            return;
        };
        let Some(editor) = pending.focus.id else {
            return;
        };
        // The click in Edit is outside the text field. Let the menu return
        // focus before delivering the history command, and drop it if the
        // editor or its document has gone away in the meantime.
        if pending.generation != self.generation
            || !context.memory(|memory| memory.has_focus(editor))
            || self.pane_focus_requested.is_some()
            || context.input(|input| {
                !input.focused
                    || input.events.iter().any(|event| {
                        matches!(
                            event,
                            egui::Event::Key { pressed: true, .. }
                                | egui::Event::PointerButton { .. }
                                | egui::Event::AccessKitActionRequest(_)
                        )
                    })
            })
        {
            return;
        }
        pending.focus.restore_cursor(context, editor);
        context.input_mut(|input| {
            input.events.insert(
                0,
                egui::Event::Key {
                    key: egui::Key::Z,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers {
                        shift: pending.redo,
                        ..egui::Modifiers::COMMAND
                    },
                },
            );
        });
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
                    "Find a Command…",
                    self.can_open_settings(),
                    Command::FindCommand,
                ),
                #[cfg(windows)]
                MenuEntry::Separator,
                #[cfg(windows)]
                action(
                    HelpItem::About.title(),
                    self.help_item_enabled(HelpItem::About),
                    Command::Help(HelpItem::About),
                ),
            ])
            .collect()
    }
}

/// The saved presets for one operation, none of them where one is the
/// default, and the page of Settings that edits them (#48).
pub(super) fn preset_menu(
    title: &str,
    presets: &PresetMenu,
    enabled: bool,
    command: fn(PresetChoice) -> Command,
) -> MenuEntry {
    let mut entries: Vec<_> = presets
        .titles
        .iter()
        .enumerate()
        .map(|(index, title)| {
            super::row_menu::named_item(
                title,
                enabled,
                None,
                MenuCommand::Workspace(command(PresetChoice::Listed(index))),
            )
        })
        .collect();
    if presets.has_default {
        entries.push(action(NO_PRESET, enabled, command(PresetChoice::Nothing)));
    }
    if !entries.is_empty() {
        entries.push(MenuEntry::Separator);
    }
    entries.push(action(EDIT_PRESETS, true, Command::OpenPresetSettings));
    submenu(title, true, entries)
}

/// What works on the open archive. With these in File, that menu was taller
/// than a laptop's screen (#966).
fn archive_menu(state: &ToolbarState) -> Vec<MenuEntry> {
    let export = [
        ("Full Archive", ListingScope::Archive),
        ("Current View", ListingScope::CurrentView),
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
    let mut menu = extract(state);
    menu.reverse();
    menu.extend([
        preset_menu(
            "Extract with Preset",
            &state.extract_presets,
            state.can_extract_all,
            Command::ExtractWith,
        ),
        MenuEntry::Separator,
        action("New Folder", state.can_new_folder, Command::NewFolder),
        action(
            "Add Files…",
            state.can_add,
            Command::AddFiles(UpdateMode::AddReplace),
        ),
        action(
            "Add Folder…",
            state.can_add,
            Command::AddFolder(UpdateMode::AddReplace),
        ),
        submenu(
            "Update from Disk",
            state.can_add,
            vec![
                action(
                    "Update Files…",
                    state.can_add,
                    Command::AddFiles(UpdateMode::UpdateNewer),
                ),
                action(
                    "Update Folder…",
                    state.can_add,
                    Command::AddFolder(UpdateMode::UpdateNewer),
                ),
                action(
                    "Freshen Files…",
                    state.can_add,
                    Command::AddFiles(UpdateMode::Freshen),
                ),
                action(
                    "Freshen Folder…",
                    state.can_add,
                    Command::AddFolder(UpdateMode::Freshen),
                ),
                MenuEntry::Separator,
                action(
                    "Synchronize Folder…",
                    state.can_add,
                    Command::AddFolder(UpdateMode::Synchronize),
                ),
            ],
        ),
        MenuEntry::Separator,
        action("Test Archive", state.can_test, Command::TestArchive),
        action("Repair Archive…", state.can_repair, Command::RepairArchive),
        action(
            "Rebuild Volumes…",
            state.can_rebuild_volumes,
            Command::RebuildVolumes,
        ),
        MenuEntry::Separator,
        action(
            "Convert Archive…",
            state.can_convert_archive,
            Command::ConvertArchive,
        ),
        action(
            "Portable Cleanup…",
            state.can_cleanup,
            Command::PortableCleanup,
        ),
        submenu("Export Listing", state.can_export_listing, export.into()),
        action(
            "Export as EML…",
            state.can_export_messages,
            Command::ExportMessages,
        ),
        MenuEntry::Separator,
        action(
            "Set Password…",
            state.can_change_password,
            Command::ArchivePassword,
        ),
    ]);
    // Only where a credential store is installed (#49).
    if state.remembers_passwords {
        menu.extend([
            action(
                "Forget Remembered Password",
                state.can_forget_password,
                Command::ForgetRememberedPassword,
            ),
            action(
                "Forget All Remembered Passwords…",
                state.can_forget_all_passwords,
                Command::ForgetAllRememberedPasswords,
            ),
        ]);
    }
    menu.extend([
        MenuEntry::Separator,
        action(
            "Filename Encoding…",
            state.can_filename_encoding,
            Command::FilenameEncoding,
        ),
        action(
            "Convert Filenames to UTF-8…",
            state.can_convert_filenames,
            Command::ConvertFilenamesToUtf8,
        ),
        action(
            preferences::ZIP_WRITE_LIMITS,
            state.can_choose_write_limits,
            Command::ZipWriteLimits,
        ),
        action(
            &preferences::mac_metadata_command(),
            state.can_choose_mac_metadata,
            Command::MacMetadata,
        ),
    ]);
    menu
}

pub(super) fn extract(state: &ToolbarState) -> Vec<MenuEntry> {
    vec![
        action(
            "Extract Selected…",
            state.can_extract_selected,
            Command::ExtractSelected,
        ),
        action("Extract All…", state.can_extract_all, Command::ExtractAll),
    ]
}

pub(super) fn view(state: &ToolbarState) -> Vec<MenuEntry> {
    let mut entries: Vec<_> = [
        ("Outline", ListView::Outline, Command::ViewOutline),
        ("Full Paths", ListView::List, Command::ViewFlat),
        ("Flat List", ListView::FlatList, Command::ViewFlatList),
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
            "Preview Selected",
            state.can_preview,
            Command::PreviewSelected,
        ),
        action(
            "Open Preview Window",
            state.can_open_preview_window,
            Command::OpenPreviewWindow,
        ),
        action(
            "Browse Images in Full Screen",
            state.can_browse_images,
            Command::BrowseImagesFullScreen,
        ),
        marked(
            "Large List Icons",
            state.can_change_view,
            state.large_list_icons,
            false,
            Command::ToggleLargeListIcons,
        ),
    ]);
    let folders_first = marked(
        "Folders First",
        state.can_change_folder_order,
        state.folders_first,
        false,
        Command::ToggleFoldersFirst,
    );
    let mut sort =
        super::columns::sort_menu(state.sort, state.column_mask, state.can_change_folder_order);
    // Keep room for the Windows document full-screen command on a 1080p
    // display at 125%. Group folder ordering with the other sort options.
    if cfg!(windows) {
        sort.extend([MenuEntry::Separator, folders_first]);
    } else {
        entries.push(folders_first);
    }
    entries.extend([
        submenu("Sort By", true, sort),
        // "Columns" is already the view above. GNOME Files calls this
        // choice Visible Columns. File Explorer has Choose details…, which
        // opens a dialog; a submenu of check marks is not one (#708).
        submenu(
            "Visible Columns",
            true,
            super::columns::visibility_menu(state.column_mask, state.auto_size_columns),
        ),
        marked(
            "Only Staged Changes",
            state.can_show_changes,
            state.showing_changes,
            false,
            Command::ToggleStagedChanges,
        ),
        marked(
            "Files Pane",
            true,
            state.favorites_visible,
            false,
            Command::ToggleFavorites,
        ),
        marked(
            "Info and Preview",
            true,
            state.inspector_visible,
            false,
            Command::ToggleInspector,
        ),
        // The keyboard reaches each page without Tab, and a hidden Inspector
        // opens on the chosen page (#705).
        submenu(
            "Inspector Tab",
            state.inspector_has_archive,
            [
                (0, if cfg!(windows) { "Preview" } else { "File" }),
                (1, "Info"),
                (2, "Hex"),
            ]
            .map(|(tab, title)| {
                marked(
                    title,
                    state.inspector_has_archive,
                    state.inspector_tab == tab,
                    true,
                    Command::SelectInspectorTab(tab),
                )
            })
            .into(),
        ),
        marked(
            "Hidden Items",
            true,
            state.hidden_files_visible,
            false,
            Command::ToggleHiddenFiles,
        ),
        super::row_menu::named_item(
            if cfg!(windows) {
                "Refresh Files pane"
            } else {
                "Refresh Files Pane"
            },
            state.can_refresh_files,
            shortcut(&Command::RefreshSelectedPlace),
            MenuCommand::Workspace(Command::RefreshSelectedPlace),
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
    if !cfg!(target_os = "macos") {
        entries.push(MenuEntry::Separator);
        entries.push(action(
            "Customize Toolbar…",
            state.can_open_settings,
            Command::OpenToolbarSettings,
        ));
    }
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use arcforge_core::archive::credentials::{MemoryStore, RememberedPasswords, StoreKind};
    use egui::accesskit::{Role, Toggled};

    #[test]
    fn a_pointer_release_inside_the_workspace_clears_the_windows_caption_menu_focus() {
        let context = egui::Context::default();
        let mut workspace = ArchiveWorkspace::default();
        let editor = egui::Id::unique("comment-editor");
        let focus = menu_return_focus_id(&context);
        context.data_mut(|data| {
            data.insert_temp(
                focus,
                MenuReturnFocus {
                    id: Some(editor),
                    cursor: None,
                },
            );
        });
        let position = egui::pos2(600.0, 130.0);
        for pressed in [true, false] {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 600.0),
                    )),
                    focused: true,
                    events: vec![
                        egui::Event::PointerMoved(position),
                        egui::Event::PointerButton {
                            pos: position,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |ui| {
                    workspace.show_windows_title_bar(ui, 32.0, 140.0);
                },
            );
            output.textures_delta.clear();
        }
        assert!(!menu_retains_editor(&context, editor));
        assert_eq!(
            workspace.desktop_menus_for_input(&context),
            workspace.desktop_menus()
        );
    }

    /// #689: the bar is a menu bar, each title a menu item with a pop-up,
    /// and the open menu carries its title.
    #[test]
    fn the_menu_bar_and_its_open_menu_have_roles_and_names() {
        use egui::accesskit::HasPopup;

        let context = egui::Context::default();
        context.enable_accesskit();
        let mut workspace = ArchiveWorkspace::default();
        let frame = |workspace: &mut ArchiveWorkspace, events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 600.0),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| workspace.show_desktop_menu_bar(ui),
            );
            output.textures_delta.clear();
            output.platform_output.accesskit_update.unwrap()
        };
        let f10 = egui::Event::Key {
            key: egui::Key::F10,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut workspace, Vec::new());
        frame(&mut workspace, vec![f10]);
        let update = frame(&mut workspace, Vec::new());
        let find = |role: Role, label: Option<&str>| {
            update
                .nodes
                .iter()
                .find(|(_, node)| node.role() == role && node.label() == label)
                .map(|(_, node)| node.clone())
        };
        assert!(find(Role::MenuBar, None).is_some(), "a menu bar");
        let file = find(Role::MenuItem, Some("File")).expect("File opens a menu");
        assert_eq!(file.has_popup(), Some(HasPopup::Menu));
        assert_eq!(file.is_expanded(), Some(true));
        let edit = find(Role::MenuItem, Some("Edit")).expect("Edit opens a menu");
        assert_eq!(edit.is_expanded(), Some(false));
        assert!(
            find(Role::Menu, Some("File")).is_some(),
            "the open menu is named"
        );
        assert!(
            !update
                .nodes
                .iter()
                .any(|(_, node)| node.role() == Role::Menu && node.label().is_none()),
            "no unnamed menu"
        );
    }

    /// The keyboard's row has the color of a hovered one, which differs from
    /// the menu's in both appearances.
    #[test]
    fn the_row_with_the_keyboard_stands_out_in_light_and_dark() {
        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            let context = egui::Context::default();
            crate::configure_style(&context);
            context.set_theme(theme);
            let mut workspace = ArchiveWorkspace::default();
            // Whole seconds, so that the menu has faded in.
            let mut seconds = 0.0;
            let mut frame = |key: Option<Key>| {
                seconds += 1.0;
                let events = key
                    .into_iter()
                    .flat_map(|key| {
                        [true, false].map(|pressed| egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers: Modifiers::NONE,
                        })
                    })
                    .collect();
                let mut output = context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(900.0, 900.0),
                        )),
                        time: Some(seconds),
                        focused: true,
                        events,
                        ..Default::default()
                    },
                    |ui| workspace.show_desktop_menu_bar(ui),
                );
                output.textures_delta.clear();
                output.shapes
            };
            frame(None);
            frame(Some(Key::F10));
            frame(None);
            frame(Some(Key::ArrowDown));
            frame(None);
            let shapes = frame(None);
            let style = context.style_of(theme);
            let (chosen, menu) = (
                style.visuals.widgets.hovered.weak_bg_fill,
                style.visuals.window_fill,
            );
            let rows = shapes
                .iter()
                .filter(|clipped| {
                    matches!(&clipped.shape, egui::Shape::Rect(rect)
                        if rect.fill == chosen && rect.rect.top() > 24.0)
                })
                .count();
            assert_eq!(rows, 1, "{theme:?}");
            assert!(
                menu.r().abs_diff(chosen.r()) >= 16,
                "{theme:?}: {chosen:?} on {menu:?}"
            );
        }
    }

    /// #772: the scroll bar took its width from the longest row, which then
    /// wrapped to two lines. No system menu wraps a row.
    #[test]
    fn a_menu_with_a_scroll_bar_keeps_every_row_on_one_line() {
        fn texts(shape: &egui::Shape, output: &mut Vec<(String, usize, egui::Rect)>) {
            match shape {
                egui::Shape::Text(text) => output.push((
                    text.galley.job.text.clone(),
                    text.galley.rows.len(),
                    text.galley.rect.translate(text.pos.to_vec2()),
                )),
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| texts(shape, output)),
                _ => {}
            }
        }
        let context = egui::Context::default();
        crate::configure_style(&context);
        let mut workspace = ArchiveWorkspace::default();
        // The longest row is there only with a store for passwords.
        workspace.set_credential_store(RememberedPasswords::new(std::sync::Arc::new(
            MemoryStore::new(StoreKind::SecretService),
        )));
        let mut seconds = 0.0;
        let mut frame = |events| {
            seconds += 1.0;
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 400.0),
                    )),
                    time: Some(seconds),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| workspace.show_desktop_menu_bar(ui),
            );
            output.textures_delta.clear();
            output.shapes
        };
        frame(vec![]);
        frame(
            [true, false]
                .map(|pressed| egui::Event::Key {
                    key: Key::A,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::ALT,
                })
                .to_vec(),
        );
        frame(vec![]);
        // The longest command can be below the fold. Reach it the same
        // way a user does, without assuming how many commands precede it.
        frame(vec![
            egui::Event::PointerMoved(egui::pos2(260.0, 200.0)),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -1_000.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Trackpad,
                modifiers: Modifiers::NONE,
            },
        ]);
        let shapes = frame(vec![]);
        let mut rows = Vec::new();
        for clipped in &shapes {
            let before = rows.len();
            texts(&clipped.shape, &mut rows);
            for (title, _, rect) in &rows[before..] {
                assert!(
                    rect.right() <= clipped.clip_rect.right(),
                    "{title} is cut at the scroll bar"
                );
            }
        }
        assert!(
            rows.iter()
                .any(|(title, ..)| title.starts_with(&platform_case("Forget All"))),
            "{rows:?}"
        );
        let wrapped: Vec<_> = rows.iter().filter(|(_, lines, _)| *lines > 1).collect();
        assert!(wrapped.is_empty(), "{wrapped:?}");
    }

    /// #966: a Windows menu row takes 32 pixels at most, a separator less.
    /// A laptop with 1080 lines at 125% shows 816 above the taskbar.
    #[test]
    fn each_menu_fits_a_laptop_screen() {
        let mut workspace = ArchiveWorkspace::default();
        workspace.set_managed_windows();
        workspace.set_credential_store(RememberedPasswords::new(std::sync::Arc::new(
            MemoryStore::new(StoreKind::SecretService),
        )));
        for menu in workspace.desktop_menus() {
            let MenuEntry::Submenu { title, entries, .. } = menu else {
                panic!("a menu bar has menus only");
            };
            let separators = entries
                .iter()
                .filter(|entry| matches!(entry, MenuEntry::Separator))
                .count();
            let height = (entries.len() - separators) * 32 + separators * 9;
            assert!(height <= 816, "{title}: {height} pixels");
        }
    }

    #[test]
    fn a_menu_taller_than_the_window_names_its_scroll_bar() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut workspace = ArchiveWorkspace::default();
        let mut frame = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900.0, 240.0),
                    )),
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| workspace.show_desktop_menu_bar(ui),
            );
            output.textures_delta.clear();
            output.platform_output.accesskit_update.unwrap()
        };
        frame(Vec::new());
        frame(vec![egui::Event::Key {
            key: egui::Key::F10,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        frame(Vec::new());
        let update = frame(Vec::new());
        let bars: Vec<_> = update
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::ScrollBar)
            .map(|(_, node)| node.label().map(str::to_owned))
            .collect();
        assert_eq!(bars, [Some("Vertical scroll bar".to_owned())]);
    }

    #[test]
    fn view_menu_announces_on_and_off_toggles_and_a_radio_choice() {
        let context = egui::Context::default();
        context.enable_accesskit();
        context.set_os(egui::os::OperatingSystem::Nix);
        let mut workspace = ArchiveWorkspace {
            show_sidebar: true,
            show_inspector: false,
            ..Default::default()
        };
        let entries = view(&workspace.toolbar_state());
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            workspace.desktop_menu_rows(ui, &entries, 400.0);
        });
        output.textures_delta.clear();
        let update = output.platform_output.accesskit_update.unwrap();
        let state = |title: &str| {
            let (_, node) = update
                .nodes
                .iter()
                .find(|(_, node)| node.label().is_some_and(|label| label.starts_with(title)))
                .unwrap_or_else(|| panic!("missing View item {title}"));
            (node.role(), node.toggled())
        };
        assert_eq!(
            state(&platform_case("Files Pane")),
            (Role::MenuItemCheckBox, Some(Toggled::True))
        );
        assert_eq!(
            state(&platform_case("Info and Preview")),
            (Role::MenuItemCheckBox, Some(Toggled::False))
        );
        assert_eq!(state("Outline"), (Role::MenuItemRadio, Some(Toggled::True)));
        let preview_title = platform_case("Open Preview Window");
        assert_eq!(state(&preview_title), (Role::MenuItem, None));
        let shortcut = context.format_shortcut(&shortcut(&Command::ViewOutline).unwrap());
        assert!(update.nodes.iter().any(|(_, node)| {
            node.label() == Some(format!("Outline {shortcut}").as_str())
                && node.keyboard_shortcut() == Some(shortcut.as_str())
        }));
    }
}
