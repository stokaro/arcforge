//! What a key or a screen reader's focus request acts on, and what is shown
//! as selected for it.

use egui::accesskit::{Action, ActionRequest, Node, NodeId, TreeId, TreeUpdate};
use egui::{Key, Modifiers};

use super::super::pane_focus::Pane;
use super::*;

const SIZE: egui::Vec2 = egui::vec2(1100.0, 700.0);
/// The other modifier of a shortcut, as each platform reports Control.
const CONTROL: Modifiers = if cfg!(target_os = "macos") {
    Modifiers::CTRL
} else {
    Modifiers {
        ctrl: true,
        command: true,
        ..Modifiers::NONE
    }
};

struct Window {
    context: egui::Context,
    workspace: ArchiveWorkspace,
    frame: u32,
    _fixture: Fixture,
}

impl Window {
    /// An archive with two files is open, and Files shows its folder between
    /// two others.
    fn new() -> Self {
        let fixture = Fixture::new(b"unused.txt");
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut workspace = workspace_with_three_panes(&fixture, &context);
        let home = fixture.path.parent().unwrap();
        let folder = |expanded| FavoritesRowKind::Directory {
            expanded,
            count: None,
        };
        workspace.favorites_rows = vec![
            files_row(&home.join("Desktop"), "Desktop", 0, folder(false)),
            files_row(home, "Home", 0, folder(true)),
            files_row(&home.join("Inner"), "Inner", 1, folder(false)),
            files_row(&fixture.path, "Notes.zip", 1, FavoritesRowKind::Archive),
            files_row(home, "No archives", 1, FavoritesRowKind::Notice),
        ];
        let mut window = Self {
            context,
            workspace,
            frame: 0,
            _fixture: fixture,
        };
        window.draw(vec![]);
        window.draw(vec![]);
        window
    }

    fn home(&self) -> PathBuf {
        self.workspace.favorites_rows[1].path.clone()
    }

    fn draw(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        self.draw_with(events, Modifiers::NONE)
    }

    fn draw_with(&mut self, events: Vec<egui::Event>, modifiers: Modifiers) -> egui::FullOutput {
        self.frame += 1;
        native_workspace_frame_with(
            &self.context,
            &mut self.workspace,
            SIZE,
            self.frame,
            events,
            modifiers,
        )
    }

    /// Presses a key and returns the frame after it.
    fn press(&mut self, key: Key, modifiers: Modifiers) -> egui::FullOutput {
        self.draw_with(archive_key(key, modifiers), modifiers);
        finish_job(&mut self.workspace);
        self.draw(vec![])
    }

    fn focus(&mut self, id: egui::Id) {
        self.context.memory_mut(|memory| memory.request_focus(id));
        self.draw(vec![]);
    }

    fn focused(&self) -> Option<egui::Id> {
        self.context.memory(|memory| memory.focused())
    }

    /// A screen reader's focus request.
    fn reader_focus(&mut self, node: NodeId) {
        self.draw(vec![reader_request(Action::Focus, node)]);
        finish_job(&mut self.workspace);
    }

    /// A screen reader's click.
    #[cfg(target_os = "macos")]
    fn reader_click(&mut self, node: NodeId) {
        self.draw(vec![reader_request(Action::Click, node)]);
        finish_job(&mut self.workspace);
    }
}

fn reader_request(action: Action, node: NodeId) -> egui::Event {
    egui::Event::AccessKitActionRequest(ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: node,
        data: None,
    })
}

fn nodes(output: egui::FullOutput) -> TreeUpdate {
    output.platform_output.accesskit_update.unwrap()
}

fn named<'a>(update: &'a TreeUpdate, name: &str) -> &'a (NodeId, Node) {
    update
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some(name))
        .unwrap_or_else(|| panic!("{name} is not in the tree"))
}

/// The element that a screen reader takes as focused.
fn reader_place(update: &TreeUpdate) -> &Node {
    let node = |id| &update.nodes.iter().find(|(node, _)| *node == id).unwrap().1;
    let focus = node(update.focus);
    focus.active_descendant().map_or(focus, node)
}

/// The names of the Files items that have the selection's fill.
fn highlighted(output: &egui::FullOutput) -> Vec<&'static str> {
    ["Desktop", "Home", "Inner", "Notes.zip"]
        .into_iter()
        .filter(|name| {
            let Some((label, _)) = painted_text_rect(output, name) else {
                return false;
            };
            output.shapes.iter().any(|clipped| match &clipped.shape {
                egui::Shape::Rect(shape) => {
                    shape.fill.a() > 0
                        && shape.rect.contains(label.center())
                        && (shape.rect.height() - METRICS.sidebar_row).abs() < 1.0
                }
                _ => false,
            })
        })
        .collect()
}

#[cfg(target_os = "macos")]
#[test]
fn macos_reader_focus_in_files_keeps_selection_until_a_keyboard_action() {
    for prior in [false, true] {
        let mut window = Window::new();
        if prior {
            window.focus(Pane::Files.id());
            window.press(Key::Home, Modifiers::NONE);
        }
        let expected = highlighted(&window.draw(vec![]));
        let folder = window.workspace.selected_place.clone();
        let update = nodes(window.draw(vec![]));
        window.reader_click(named(&update, "first.txt").0);
        window.press(Key::ArrowDown, Modifiers::SHIFT);
        assert_eq!(window.workspace.selection_count(), 2);
        let generation = window.workspace.generation;
        for title in ["Inner", "Notes.zip"] {
            let item = named(&nodes(window.draw(vec![])), title).0;
            window.reader_focus(item);
            let output = window.draw(vec![]);
            assert_eq!(highlighted(&output), expected, "{title} took the selection");
            assert_eq!(reader_place(&nodes(output)).label(), Some(title));
            assert_eq!(window.workspace.selected_place, folder);
            assert_eq!(window.workspace.selection_count(), 2);
            assert_eq!(window.workspace.generation, generation);
        }
        let up = window.press(Key::ArrowUp, Modifiers::NONE);
        assert_eq!(highlighted(&up), ["Inner"]);
        assert_eq!(reader_place(&nodes(up)).label(), Some("Inner"));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_files_reader_losing_a_row_does_not_select_its_replacement() {
    let mut window = Window::new();
    let item = named(&nodes(window.draw(vec![])), "Notes.zip").0;
    window.reader_focus(item);
    window.workspace.favorites_rows.remove(3);
    for _ in 0..3 {
        let output = window.draw(vec![]);
        assert!(highlighted(&output).is_empty());
        assert_eq!(window.workspace.selected_place, None);
    }
    window.press(Key::Home, Modifiers::NONE);
    assert_eq!(window.workspace.files_selected_index(), Some(0));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_files_reader_activation_preserves_the_focused_copy_of_the_path() {
    for (row, key) in [
        (1, Key::ArrowLeft),
        (2, Key::Enter),
        (2, Key::ArrowRight),
        (3, Key::Enter),
    ] {
        let mut window = Window::new();
        let mut alias = window.workspace.favorites_rows[row].clone();
        alias.root_id = egui::Id::unique("alias");
        alias.label = "Alias".into();
        window.workspace.favorites_rows.push(alias);
        let item = named(&nodes(window.draw(vec![])), "Alias").0;
        window.reader_focus(item);
        let output = window.press(key, Modifiers::NONE);
        assert_eq!(window.workspace.files_selected_index(), Some(5));
        assert_eq!(
            reader_place(&nodes(output)).label(),
            Some("Alias"),
            "{key:?} on {row}"
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn macos_files_refresh_runs_for_the_clicked_folder_without_a_watcher() {
    let mut window = Window::new();
    let target = window.workspace.favorites_rows[1].clone();
    let browser = FilesystemBrowser::without_platform_places(window.context.clone()).unwrap();
    window.workspace.filesystem = Some(browser);
    window.workspace.filesystem_startup_expanded = true;
    window.workspace.select_files_item(0);
    let prior = window.workspace.selected_place.clone();
    window.workspace.set_native_context_menus(true);
    window.workspace.open_files_context_menu(
        target.clone(),
        egui::pos2(32., 90.),
        &window.context,
        None,
    );
    let menu = window.workspace.take_context_menu().unwrap();
    let refresh = menu.entries.iter().position(|entry| {
        matches!(entry, MenuEntry::Item {title, enabled: true, ..} if *title == "Refresh Folder")
    }).unwrap();
    assert!(window.workspace.opened_place.is_none());
    window
        .workspace
        .answer_context_menu(Some(refresh), &window.context);
    assert_eq!(window.workspace.opened_place.as_ref(), Some(&target.path));
    assert!(
        window
            .workspace
            .filesystem
            .as_ref()
            .unwrap()
            .pending(&target.path)
    );
    assert_eq!(window.workspace.selected_place, prior);
}

#[test]
fn files_has_one_selected_item_which_is_the_keyboards() {
    let mut window = Window::new();
    let home = window.home();
    let place = |window: &Window| window.workspace.selected_place.clone();
    window.focus(Pane::Files.id());
    window.press(Key::Home, Modifiers::NONE);
    let check = |output: egui::FullOutput, item: &str| {
        assert_eq!(highlighted(&output), [item]);
        let update = nodes(output);
        assert_eq!(reader_place(&update).label(), Some(item));
        if !cfg!(target_os = "macos") {
            let selected = update
                .nodes
                .iter()
                .filter(|(_, node)| node.role() == egui::accesskit::Role::TreeItem)
                .filter(|(_, node)| node.is_selected() == Some(true))
                .map(|(_, node)| node.label().unwrap_or_default())
                .collect::<Vec<_>>();
            assert_eq!(selected, [item]);
        }
        let open = update.nodes.iter().map(|(_, node)| node).find(|node| {
            node.role() == egui::accesskit::Role::TreeItem && node.label() == Some("Notes.zip")
        });
        assert_eq!(
            open.unwrap().description(),
            Some("Open in this window"),
            "the open archive keeps a mark that is not the selection"
        );
    };
    let output = window.press(Key::ArrowDown, Modifiers::NONE);
    check(output, "Home");
    let output = window.press(Key::ArrowDown, Modifiers::NONE);
    check(output, "Inner");
    assert_eq!(place(&window), Some(home.join("Inner")));
    let output = window.press(Key::ArrowDown, Modifiers::NONE);
    check(output, "Notes.zip");
    assert_eq!(
        place(&window).as_ref(),
        Some(&home),
        "Refresh works on the folder that holds the archive"
    );
    let output = window.press(Key::Enter, Modifiers::NONE);
    check(output, "Notes.zip");
    let output = window.press(Key::ArrowUp, Modifiers::NONE);
    check(output, "Inner");

    // The mouse gives the same result.
    let output = window.draw(vec![]);
    let archive = painted_text_rect(&output, "Notes.zip").unwrap().0.center();
    let primary = egui::PointerButton::Primary;
    window.frame += 3;
    let frame = window.frame;
    click_workspace(
        &window.context,
        &mut window.workspace,
        SIZE,
        archive,
        primary,
        frame,
    );
    window.frame += 3;
    let output = window.draw(vec![]);
    check(output, "Notes.zip");
    assert_eq!(place(&window), Some(home));
}

#[test]
fn one_folder_shown_twice_in_files_is_selected_once() {
    let mut window = Window::new();
    let home = window.home();
    let desktop = home.join("Desktop");
    window.workspace.favorites_rows[2].path = desktop.clone();
    window.workspace.select_files_folder(desktop);
    let output = window.draw(vec![]);
    assert_eq!(highlighted(&output), ["Desktop"]);
    window.workspace.select_files_item(2);
    let output = window.draw(vec![]);
    assert_eq!(highlighted(&output), ["Inner"]);
}

/// Unpin, Rename and Move change the selected pinned folder, never the folder
/// around a selected archive (#727).
#[test]
fn pinned_folder_commands_need_a_selected_pinned_folder() {
    const COMMANDS: [&str; 4] = [
        "Unpin Folder",
        "Rename Pinned Folder",
        "Move Location Up",
        "Move Location Down",
    ];
    let mut window = Window::new();
    let home = window.home();
    let pin = |path: PathBuf, label: &str| FavoritePlace {
        path,
        label: label.into(),
    };
    window.workspace.set_native_context_menus(true);
    window.workspace.favorite_places = vec![
        pin(home.join("Desktop"), "Desktop"),
        pin(home.clone(), "Home"),
        pin(home.join("Other"), "Other"),
    ];
    let states = |window: &mut Window| {
        let update = nodes(window.draw(vec![]));
        let buttons = COMMANDS.map(|name| {
            let node = &named(&update, name).1;
            (!node.is_disabled(), node.description().map(str::to_owned))
        });
        window.workspace.open_compact_files_menu(egui::Pos2::ZERO);
        let menu = window.workspace.take_context_menu().unwrap();
        let in_menu = |name: &str| {
            let title = crate::new_archive::platform_case(name);
            menu.entries
                .iter()
                .find_map(|entry| match entry {
                    MenuEntry::Item {
                        title: found,
                        enabled,
                        ..
                    } if *found == title => Some(*enabled),
                    _ => None,
                })
                .unwrap()
        };
        assert_eq!(
            COMMANDS.map(in_menu),
            buttons.clone().map(|button| button.0)
        );
        assert!(in_menu("Refresh Folder"));
        buttons
    };
    window.workspace.select_files_item(1);
    for (enabled, _) in states(&mut window) {
        assert!(enabled, "Home is pinned and between two others");
    }

    window.workspace.select_files_item(3);
    for (enabled, reason) in states(&mut window) {
        assert!(!enabled, "an archive is selected");
        assert_eq!(reason.as_deref(), Some("Select a pinned folder first."));
    }
    let context = window.context.clone();
    window.workspace.remove_selected_favorite(&context);
    window.workspace.move_selected_favorite(1, &context);
    window.workspace.begin_favorite_label_edit();
    let pinned = &window.workspace.favorite_places;
    assert_eq!(pinned.len(), 3);
    assert_eq!(pinned[1].path, home);
    assert!(window.workspace.favorite_label_edit.is_none());

    // A folder that is not pinned.
    window.workspace.select_files_item(2);
    assert!(states(&mut window).iter().all(|(enabled, _)| !enabled));
}

#[test]
fn escape_and_return_in_search_give_the_keyboard_to_the_list() {
    for key in [Key::Escape, Key::Enter] {
        let mut window = Window::new();
        // macOS shows this field only without its AppKit toolbar.
        window.workspace.show_search = true;
        window.workspace.show_desktop_toolbar = true;
        window.draw(vec![]);
        window.focus(egui::Id::unique("archive_search"));
        assert_eq!(window.focused(), Some(egui::Id::unique("archive_search")));
        let update = nodes(window.press(key, Modifiers::NONE));
        assert_eq!(window.focused(), Some(Pane::Archive.id()), "{key:?}");
        assert_eq!(window.workspace.selection_count(), 0);
        assert_eq!(reader_place(&update).label(), Some("Archive contents"));
        window.press(Key::ArrowDown, Modifiers::NONE);
        assert!(window.workspace.row_selected(&RowKey::Entry(0)));
    }
}

#[test]
fn escape_in_search_files_gives_the_keyboard_to_the_tree() {
    let mut window = Window::new();
    let field = egui::Id::unique("files_search");
    window.focus(field);
    assert_eq!(window.focused(), Some(field));
    window.press(Key::Escape, Modifiers::NONE);
    assert_eq!(window.focused(), Some(Pane::Files.id()));
}

#[test]
#[cfg(target_os = "macos")]
fn an_empty_document_claims_the_renderer_after_the_open_panel() {
    let fixture = Fixture::new(b"Field notes.zip");
    let context = egui::Context::default();
    context.enable_accesskit();
    configure_style(&context);
    let mut workspace = ArchiveWorkspace::default();
    workspace.set_native_toolbar_attached(true);
    workspace.set_managed_windows();
    let mut window = Window {
        workspace,
        context,
        frame: 0,
        _fixture: fixture,
    };
    window.draw(vec![]);
    let context = window.context.clone();
    for cancel in [true, false] {
        let workspace = &mut window.workspace;
        let (picker, answer) = controlled_picker(workspace.generation, &context);
        workspace.native_picker = Some(picker);
        answer
            .send((!cancel).then(|| window._fixture.path.clone()))
            .unwrap();
        workspace.poll_native_picker(&context);
        assert!(!workspace.take_render_view_request());
    }
    let path = window.workspace.take_window_open_request().unwrap();
    window.workspace.open_window_request(path, &context);
    finish_job(&mut window.workspace);
    assert!(window.workspace.document.is_some());
    assert!(
        window.workspace.take_render_view_request(),
        "AppKit must route keys to the new list"
    );
    assert!(
        !window.workspace.take_render_view_request(),
        "do not reclaim focus every frame"
    );
    window.draw(vec![]);
    assert_eq!(window.workspace.selection_count(), 0);
    let update = nodes(window.press(Key::ArrowDown, Modifiers::NONE));
    assert_eq!(window.workspace.selection_count(), 1);
    assert_eq!(reader_place(&update).label(), Some("Field notes.zip"));
}

#[test]
#[cfg(target_os = "macos")]
fn arrow_in_the_second_window_uses_the_modifiers_on_the_key_press() {
    let mut window = Window::new();
    window.workspace.set_managed_windows();
    let command = Modifiers {
        command: true,
        mac_cmd: true,
        ..Modifiers::NONE
    };
    for modifier in [command, Modifiers::ALT, CONTROL] {
        window.draw(archive_key(Key::ArrowDown, modifier));
        assert_eq!(window.workspace.selection_count(), 0);
    }
    // The open panel or a native menu can receive the Command release.
    // The renderer still reports Command but Down carries no modifier.
    window.draw_with(archive_key(Key::ArrowDown, Modifiers::NONE), command);
    finish_job(&mut window.workspace);
    assert!(window.workspace.row_selected(&RowKey::Entry(0)));
    window.draw(archive_key(Key::ArrowDown, Modifiers::SHIFT));
    finish_job(&mut window.workspace);
    assert_eq!(window.workspace.selection_count(), 2);
}

#[test]
#[cfg(target_os = "macos")]
fn mac_arrow_key_and_range_modifier_come_from_the_same_press() {
    let mut window = Window::new();
    window.press(Key::ArrowDown, Modifiers::NONE);
    let mut events = archive_key(Key::ArrowDown, Modifiers::NONE);
    events.extend(archive_key(Key::ArrowUp, Modifiers::SHIFT));
    window.draw_with(events, Modifiers::SHIFT);
    finish_job(&mut window.workspace);
    // The first press is Down. It has no Shift even though Shift was
    // held on the next press when the renderer started its frame.
    assert!(window.workspace.row_selected(&RowKey::Entry(1)));
    assert_eq!(window.workspace.selection_count(), 1);
}

#[test]
fn readers_are_on_the_list_after_an_archive_opens() {
    let mut window = Window::new();
    for mode in [ViewMode::Outline, ViewMode::List, ViewMode::Icons] {
        let context = window.context.clone();
        window.workspace.set_view(mode, &context);
        finish_job(&mut window.workspace);
        let update = nodes(window.draw(vec![]));
        assert_eq!(window.focused(), None);
        assert_eq!(window.workspace.selection_count(), 0);
        assert_eq!(reader_place(&update).label(), Some("Archive contents"));
    }
}

#[test]
fn a_key_with_another_modifier_does_not_act_as_the_plain_key() {
    let mut window = Window::new();
    let rename = if cfg!(target_os = "macos") {
        Key::Enter
    } else {
        Key::F2
    };
    window.press(Key::ArrowDown, Modifiers::NONE);
    assert!(window.workspace.row_selected(&RowKey::Entry(0)));
    for modifiers in [Modifiers::ALT, CONTROL, CONTROL | Modifiers::ALT] {
        for key in [rename, Key::Delete, Key::Backspace, Key::Space] {
            window.press(key, modifiers);
            let workspace = &window.workspace;
            assert!(workspace.inline_rename.is_none(), "{modifiers:?} {key:?}");
            assert!(!workspace.has_staged_edits(), "{modifiers:?} {key:?}");
            assert!(workspace.preview_window.is_none(), "{modifiers:?} {key:?}");
            assert!(workspace.row_selected(&RowKey::Entry(0)));
        }
    }
    window.press(rename, Modifiers::NONE);
    assert!(window.workspace.inline_rename.is_some());
}

/// AltGr reaches the window as Control with Alt on some layouts.
#[test]
fn alt_gr_types_a_letter_and_does_not_save() {
    let mut window = Window::new();
    window.press(Key::ArrowDown, Modifiers::NONE);
    window.press(Key::Delete, Modifiers::NONE);
    assert!(window.workspace.has_staged_edits());
    window.workspace.show_search = true;
    window.workspace.show_desktop_toolbar = true;
    window.draw(vec![]);
    let field = egui::Id::unique("archive_search");
    let control = Modifiers::COMMAND | Modifiers::CTRL;
    for (modifiers, typed) in [(control | Modifiers::ALT, "ś"), (Modifiers::NONE, "śś")] {
        window.focus(field);
        let mut events = archive_key(Key::S, modifiers);
        events.insert(1, egui::Event::Text("ś".into()));
        window.draw_with(events, modifiers);
        assert_eq!(window.workspace.query, typed);
        finish_job(&mut window.workspace);
        assert!(window.workspace.has_staged_edits(), "nothing was saved");
    }
    // The same key without Alt still saves.
    window.press(Key::S, Modifiers::COMMAND);
    assert!(!window.workspace.has_staged_edits());
}

/// egui clicks the focused control on Return or Space whatever else is held.
#[test]
fn return_with_alt_does_not_press_the_focused_button() {
    let mut window = Window::new();
    let update = nodes(window.draw(vec![]));
    let pin = named(&update, "Pin Folder to Sidebar").0;
    window.reader_focus(pin);
    let focused = window.focused().map(|id| id.accesskit_id());
    assert_eq!(focused, Some(pin));
    for modifiers in [Modifiers::ALT, CONTROL] {
        for key in [Key::Enter, Key::Space] {
            window.press(key, modifiers);
            assert!(window.workspace.native_picker_request.is_none());
        }
    }
    window.press(Key::Enter, Modifiers::NONE);
    assert!(window.workspace.native_picker_request.is_some());
}

#[test]
fn the_empty_folder_hint_is_for_the_pointer_only() {
    let mut window = Window::new();
    let update = nodes(window.draw(vec![]));
    let notice = update
        .nodes
        .iter()
        .map(|(_, node)| node)
        .find(|node| [node.label(), node.value()].contains(&Some("No archives")))
        .expect("the notice");
    assert_eq!(notice.description(), None);
    assert!(!notice.supports_action(Action::Click));
}

#[cfg(target_os = "macos")]
#[test]
fn increase_contrast_outlines_only_the_keyboard_row_in_the_selected_range() {
    let mut window = Window::new();
    let update = nodes(window.draw(vec![]));
    window.reader_click(named(&update, "first.txt").0);
    window.press(Key::ArrowDown, Modifiers::SHIFT);
    for (contrast, editing) in [
        (false, false),
        (true, false),
        (true, true),
        (true, false),
        (false, false),
    ] {
        window.workspace.set_native_text_editing(editing);
        window.workspace.set_increased_contrast(contrast);
        let frame = window.draw(vec![]);
        for name in ["first.txt", "second.txt"] {
            let (label, _) = painted_row_rect(&frame, name).unwrap();
            let outlined = frame.shapes.iter().any(|shape| {
                matches!(
                    &shape.shape, egui::Shape::Rect(row)
                        if row.stroke.width >= 1.0 && row.stroke.color.a() > 0
                            && row.rect.contains(label.center())
                            // Keep a pixel of the fill outside the light stroke.
                            && (row.rect.height() - (METRICS.list_row - 2.0)).abs() < 0.1
                )
            });
            assert_eq!(
                outlined,
                contrast && !editing && name == "second.txt",
                "{name}, contrast={contrast}, editing={editing}"
            );
        }
        let update = nodes(frame);
        for name in ["first.txt", "second.txt"] {
            assert_eq!(named(&update, name).1.is_selected(), Some(true));
        }
        if !editing {
            assert_eq!(reader_place(&update).label(), Some("second.txt"));
        }
    }
}

/// The row gets the keyboard also from an AppKit field, which the host has to
/// end first (#733).
#[test]
fn a_readers_focus_on_a_row_takes_the_keyboard_from_an_appkit_field() {
    for (row, pane) in [("second.txt", Pane::Archive), ("Desktop", Pane::Files)] {
        let mut window = Window::new();
        window.workspace.set_native_text_editing(true);
        window.workspace.set_native_files_search_focused(true);
        let update = nodes(window.draw(vec![]));
        assert!(!window.workspace.take_render_view_request());
        let (row, _) = *named(&update, row);
        window.reader_focus(row);
        assert!(window.workspace.take_render_view_request());
        window.workspace.set_native_text_editing(false);
        window.workspace.set_native_files_search_focused(false);
        let update = nodes(window.draw(vec![]));
        assert_eq!(window.focused(), Some(pane.id()));
        let place = named(&update, reader_place(&update).label().unwrap()).0;
        assert_eq!(place, row);
        assert!(!window.workspace.take_render_view_request());
    }
}

/// VoiceOver selects the row under its cursor with a click. The list then has
/// the keyboard, also when an AppKit field had it, and the next key goes there.
#[cfg(target_os = "macos")]
#[test]
fn a_row_that_voiceover_selects_takes_the_keyboard_from_an_appkit_field() {
    for mode in [ViewMode::Outline, ViewMode::List, ViewMode::Icons] {
        let mut window = Window::new();
        window.workspace.set_view(mode, &window.context);
        finish_job(&mut window.workspace);
        window.workspace.favorites_query = "Notes".to_owned();
        window.workspace.set_native_text_editing(true);
        window.workspace.set_native_files_search_focused(true);
        let update = nodes(window.draw(vec![]));
        assert!(!window.workspace.take_render_view_request());
        window.reader_click(named(&update, "second.txt").0);
        assert!(window.workspace.take_render_view_request(), "{mode:?}");
        // The host ends the field.
        window.workspace.set_native_text_editing(false);
        window.workspace.set_native_files_search_focused(false);
        let update = nodes(window.draw(vec![]));
        assert_eq!(window.focused(), Some(Pane::Archive.id()), "{mode:?}");
        assert_eq!(
            reader_place(&update).label(),
            Some("second.txt"),
            "{mode:?}"
        );
        let key = match mode {
            ViewMode::Icons => Key::ArrowLeft,
            _ => Key::ArrowUp,
        };
        let update = nodes(window.press(key, Modifiers::NONE));
        assert_eq!(reader_place(&update).label(), Some("first.txt"), "{mode:?}");
        assert_eq!(window.workspace.favorites_query, "Notes", "{mode:?}");
    }
}

/// VoiceOver's own keys are Control and Option, and they can be down while it
/// selects one row after another. They do not ask for more rows (#774).
#[test]
fn the_keys_of_a_screen_reader_add_no_row_to_the_selection() {
    let keys = Modifiers {
        ctrl: true,
        alt: true,
        ..Modifiers::NONE
    };
    for mode in [ViewMode::Outline, ViewMode::List, ViewMode::Icons] {
        let mut window = Window::new();
        window.workspace.set_view(mode, &window.context);
        finish_job(&mut window.workspace);
        let update = nodes(window.draw(vec![]));
        for name in ["first.txt", "second.txt", "second.txt"] {
            let row = named(&update, name).0;
            window.draw_with(vec![reader_request(Action::Click, row)], keys);
            finish_job(&mut window.workspace);
        }
        assert_eq!(window.workspace.selected_entries.len(), 1, "{mode:?}");
        let update = nodes(window.draw(vec![]));
        assert_eq!(named(&update, "second.txt").1.is_selected(), Some(true));
    }
}

/// The Inspector had the keyboard for the document that another one replaces,
/// after a click there or on one of its controls (#775).
#[test]
fn another_archive_gives_the_keyboard_to_its_list() {
    for control in [false, true] {
        let mut window = Window::new();
        window.workspace.last_workspace_pane = Some(Pane::Inspector);
        if control {
            window
                .context
                .memory_mut(|memory| memory.request_focus(Pane::Inspector.id()));
        }
        window.draw(vec![]);
        assert!(
            !window
                .workspace
                .archive_receives_navigation(&window.context),
            "the Inspector has the keyboard"
        );

        let path = window._fixture.path.clone();
        window.workspace.open(path, &window.context);
        window.draw(vec![]);
        finish_job(&mut window.workspace);
        window.draw(vec![]);
        // The list has no ring when nothing had one before.
        assert_eq!(window.focused(), control.then(|| Pane::Archive.id()));
        let update = nodes(window.press(Key::ArrowDown, Modifiers::NONE));
        assert_eq!(reader_place(&update).label(), Some("first.txt"));
    }
}

/// VoiceOver asks the list for the focus when its cursor lands on it, also
/// when a row is selected already. The adapter moves the AppKit keyboard.
#[cfg(target_os = "macos")]
#[test]
fn a_list_that_voiceover_focuses_moves_on_from_the_selected_row() {
    let mut window = Window::new();
    let update = nodes(window.draw(vec![]));
    window.reader_click(named(&update, "first.txt").0);
    window.workspace.favorites_query = "Notes".to_owned();
    window.workspace.set_native_text_editing(true);
    window.workspace.set_native_files_search_focused(true);
    window.context.memory_mut(|memory| {
        if let Some(id) = memory.focused() {
            memory.surrender_focus(id);
        }
    });
    window.draw(vec![]);
    assert_eq!(window.focused(), None);

    // The adapter has made the workspace the first responder.
    window.workspace.set_native_text_editing(false);
    window.workspace.set_native_files_search_focused(false);
    window.reader_focus(Pane::Archive.id().accesskit_id());
    assert_eq!(window.focused(), Some(Pane::Archive.id()));
    let update = nodes(window.press(Key::ArrowDown, Modifiers::NONE));
    assert_eq!(reader_place(&update).label(), Some("second.txt"));
    assert_eq!(window.workspace.favorites_query, "Notes");
}

/// A click in the Inspector gives the focus to no widget, but the keyboard is
/// there, and AppKit needs an element that has it.
#[cfg(target_os = "macos")]
#[test]
fn readers_are_in_the_inspector_after_a_click_there() {
    let mut window = Window::new();
    let update = nodes(window.draw(vec![]));
    window.reader_click(named(&update, "first.txt").0);
    let inspector = window.context.read_response(Pane::Inspector.id()).unwrap();
    let empty = inspector.rect.left_bottom() + egui::vec2(20.0, -20.0);
    let primary = egui::PointerButton::Primary;
    window.frame += 3;
    let frame = window.frame;
    click_workspace(
        &window.context,
        &mut window.workspace,
        SIZE,
        empty,
        primary,
        frame,
    );
    window.frame += 3;
    let update = nodes(window.draw(vec![]));
    assert_eq!(window.focused(), None);
    assert_eq!(reader_place(&update).label(), Some("Inspector"));

    // Tab goes on from there, and not from the top of the window.
    window.press(Key::Tab, Modifiers::NONE);
    let next = window.focused().expect("the next control");
    let next = window.context.read_response(next).unwrap();
    assert!(inspector.rect.contains(next.rect.center()), "{next:?}");
}

/// The tile has the name, so its label is no element of its own.
#[test]
fn a_tile_is_in_the_tree_once() {
    let mut window = Window::new();
    window.workspace.set_view(ViewMode::Icons, &window.context);
    finish_job(&mut window.workspace);
    let update = nodes(window.draw(vec![]));
    for name in ["first.txt", "second.txt"] {
        let shown = update
            .nodes
            .iter()
            .filter(|(_, node)| !node.is_hidden())
            .filter(|(_, node)| [node.label(), node.value()].contains(&Some(name)))
            .map(|(_, node)| node.role())
            .collect::<Vec<_>>();
        assert_eq!(shown, [egui::accesskit::Role::ListBoxOption], "{name}");
    }
}

/// In the Outline a folder has a disclosure button. Here VoiceOver has to
/// hear it.
#[cfg(target_os = "macos")]
#[test]
fn a_folder_is_called_one_in_columns_and_icons() {
    let fixture = Fixture::new(b"unused.txt");
    let entries: &[(&[u8], &[u8])] = &[(b"Maps/north.txt", b"one"), (b"Notes.txt", b"two")];
    fs::write(&fixture.path, stored_zip_entries(entries)).unwrap();
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    for mode in [ViewMode::Columns, ViewMode::Icons] {
        workspace.set_view(mode, &context);
        finish_job(&mut workspace);
        let update = nodes(native_workspace_frame(
            &context,
            &mut workspace,
            SIZE,
            1,
            vec![],
        ));
        let kinds = ["Maps", "Notes.txt"].map(|name| named(&update, name).1.role_description());
        assert_eq!(kinds, [Some("folder"), None], "{mode:?}");
    }
}

/// VoiceOver says the name of the file that gets selected, and not what its
/// preview does. A preview that the user asked for is announced.
#[cfg(target_os = "macos")]
#[test]
fn only_a_requested_preview_is_announced() {
    let announced = |update: &TreeUpdate| {
        update
            .nodes
            .iter()
            .map(|(_, node)| node)
            .filter(|node| !node.is_hidden() && node.live().is_some())
            .filter_map(|node| node.label().map(str::to_owned))
            .filter(|label| label.contains("review"))
            .collect::<Vec<_>>()
    };
    let mut window = Window::new();
    let update = nodes(window.draw(vec![]));
    let row = named(&update, "second.txt").0;
    let selecting = nodes(window.draw(vec![reader_request(Action::Click, row)]));
    let loading = nodes(window.draw(vec![]));
    finish_job(&mut window.workspace);
    let loaded = nodes(window.draw(vec![]));
    for update in [&selecting, &loading, &loaded] {
        assert_eq!(announced(update), Vec::<String>::new());
    }
    let status = window.workspace.status.clone();
    assert!(status.starts_with("Previewed "), "{status}");
    assert!(
        loaded
            .nodes
            .iter()
            .any(|(_, node)| node.label() == Some(status.as_str())),
        "the status is still in the tree"
    );

    let context = window.context.clone();
    window.workspace.preview_requested(&context);
    // The worker can be done before this frame, which then has its result.
    let first = announced(&nodes(window.draw(vec![])));
    assert!(
        first == ["Reading and checking preview…"] || first == [status.as_str()],
        "{first:?}"
    );
    finish_job(&mut window.workspace);
    assert_eq!(announced(&nodes(window.draw(vec![]))), [status]);
}

/// With several rows selected, the row a reader chooses gets the keyboard and
/// all rows stay selected (#733).
#[test]
fn a_readers_focus_on_a_selected_row_keeps_the_selection() {
    for mode in [ViewMode::Outline, ViewMode::List, ViewMode::Icons] {
        let mut window = Window::new();
        window.workspace.set_view(mode, &window.context);
        finish_job(&mut window.workspace);
        window.draw(vec![]);
        let select = Modifiers::COMMAND;
        window
            .workspace
            .select_row_for_browsing(0, Modifiers::NONE, &window.context);
        finish_job(&mut window.workspace);
        window
            .workspace
            .select_row_for_browsing(1, select, &window.context);
        finish_job(&mut window.workspace);
        let update = nodes(window.draw(vec![]));
        let (first, _) = *named(&update, "first.txt");
        assert_eq!(
            reader_place(&update).label(),
            Some("second.txt"),
            "{mode:?}"
        );

        window.reader_focus(first);
        let update = nodes(window.draw(vec![]));
        assert_eq!(reader_place(&update).label(), Some("first.txt"), "{mode:?}");
        assert_eq!(window.workspace.selection_count(), 2, "{mode:?}");
        for name in ["first.txt", "second.txt"] {
            let selected = named(&update, name).1.is_selected();
            assert_eq!(selected, Some(true), "{name} in {mode:?}");
        }
        // The arrow keys go on from the chosen row.
        let next = if mode == ViewMode::Icons {
            Key::ArrowRight
        } else {
            Key::ArrowDown
        };
        let update = nodes(window.press(next, Modifiers::NONE));
        assert_eq!(
            reader_place(&update).label(),
            Some("second.txt"),
            "{mode:?}"
        );
        assert_eq!(window.workspace.selection_count(), 1, "{mode:?}");
    }
}

/// VoiceOver says how many items an open folder has. The list has elements
/// for the rows in view only, so the folder has to give the number (#739).
#[test]
fn an_open_folder_counts_the_items_directly_in_it() {
    let names = (0..300)
        .map(|number| format!("Docs/Item {number:03}.txt"))
        .chain((0..3).map(|number| format!("Docs/Inner/Part {number}.txt")))
        .chain(["Other/Guide.txt".to_owned()])
        .collect::<Vec<_>>();
    let entries = names
        .iter()
        .map(|name| (name.as_bytes(), b"text".as_slice()))
        .collect::<Vec<_>>();
    let fixture = Fixture::new(b"unused.txt");
    fs::write(&fixture.path, stored_zip_entries(&entries)).unwrap();
    let context = egui::Context::default();
    context.enable_accesskit();
    let mut workspace = opened_workspace(&fixture, &context);
    workspace.set_view(ViewMode::Outline, &context);
    finish_job(&mut workspace);
    let mut window = Window {
        context,
        workspace,
        frame: 0,
        _fixture: fixture,
    };
    window.draw(vec![]);
    for name in ["Docs", "Inner"] {
        let (folder, _) = *named(&nodes(window.draw(vec![])), name);
        window.draw(vec![egui::Event::AccessKitActionRequest(ActionRequest {
            action: Action::Expand,
            target_tree: TreeId::ROOT,
            target_node: folder,
            data: None,
        })]);
        finish_job(&mut window.workspace);
    }
    let update = nodes(window.draw(vec![]));
    let files = |prefix: &str| {
        let rows = update.nodes.iter().map(|(_, node)| node.label());
        rows.filter(|label| label.is_some_and(|label| label.starts_with(prefix)))
            .count()
    };
    assert_eq!(files("Part "), 3);
    assert!(files("Item ") < 100, "most of the items are out of view");
    let count = |name| {
        let node = &named(&update, name).1;
        (node.is_expanded(), node.size_of_set())
    };
    let on_macos = |count| cfg!(target_os = "macos").then_some(count);
    assert_eq!(count("Docs"), (Some(true), on_macos(301)));
    assert_eq!(count("Inner"), (Some(true), on_macos(3)));
    assert_eq!(count("Part 0.txt"), (None, None));

    // A closed folder has no number, and Files counts folders and archives
    // but not a notice.
    let mut window = Window::new();
    let update = nodes(window.draw(vec![]));
    let home = &named(&update, "Home").1;
    assert_eq!(home.size_of_set(), on_macos(2));
    assert_eq!(named(&update, "Desktop").1.size_of_set(), None);
}
