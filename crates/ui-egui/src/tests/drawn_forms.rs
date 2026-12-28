//! The keyboard in the windows the workspace draws on Linux.

use egui::{Event, Key, Modifiers};

use super::*;
use crate::new_archive::tests::UsesPages;
use crate::new_archive::{Step, page_key as key, platform_case};
use crate::{FormHost, FormWindow};

thread_local! {
    static WINDOW: std::cell::Cell<egui::Vec2> = const { std::cell::Cell::new(egui::Vec2::ZERO) };
    static EVENTS: std::cell::RefCell<Vec<Event>> = const { std::cell::RefCell::new(Vec::new()) };
    static TREE: std::cell::RefCell<Option<egui::accesskit::TreeUpdate>> =
        const { std::cell::RefCell::new(None) };
}

struct Drawn {
    context: egui::Context,
    workspace: ArchiveWorkspace,
}

impl Drawn {
    fn open(command: WorkspaceCommand) -> Self {
        let context = egui::Context::default();
        context.set_os(egui::os::OperatingSystem::Nix);
        context.enable_accesskit();
        configure_style(&context);
        let mut workspace = ArchiveWorkspace::default();
        workspace.set_form_host(FormHost::Drawn);
        workspace.dispatch_command(command, &context);
        let mut drawn = Self { context, workspace };
        for _ in 0..3 {
            drawn.frame(Vec::new());
        }
        drawn
    }

    fn frame(&mut self, events: Vec<Event>) -> egui::accesskit::TreeUpdate {
        let mut output = self.context.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200.0, 800.0),
                )),
                events,
                ..Default::default()
            },
            |ui| self.workspace.show_form_windows(ui.ctx()),
        );
        output.textures_delta.clear();
        output.platform_output.accesskit_update.unwrap()
    }

    /// Show each form in a window of the system of this size, as the app does.
    fn give_windows(&self, size: egui::Vec2) {
        WINDOW.set(size);
        egui::Context::set_immediate_viewport_renderer(|context, mut viewport| {
            let mut input = egui::RawInput {
                viewport_id: viewport.ids.this,
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, WINDOW.get())),
                events: EVENTS.take(),
                ..Default::default()
            };
            input
                .viewports
                .insert(viewport.ids.this, Default::default());
            let mut output = context.run_ui(input, |ui| (viewport.viewport_ui_cb)(ui));
            output.textures_delta.clear();
            TREE.set(output.platform_output.accesskit_update);
        });
        self.context.set_embed_viewports(false);
    }

    /// A frame of the form in its own window.
    fn window_frame(&mut self, events: Vec<Event>) -> egui::accesskit::TreeUpdate {
        EVENTS.set(events);
        self.frame(Vec::new());
        TREE.take().expect("the window is drawn")
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
        self.frame(Vec::new());
    }

    /// The name of the element with the keyboard, or of the row it reports.
    fn focus(&mut self) -> String {
        let tree = self.frame(Vec::new());
        let node = |id| tree.nodes.iter().find(|(node, _)| *node == id);
        let (_, focused) = node(tree.focus).expect("the focused element");
        focused
            .active_descendant()
            .and_then(node)
            .map_or(focused, |(_, row)| row)
            .label()
            .unwrap_or_default()
            .to_owned()
    }

    /// The keyboard goes to the element named `label`, as a screen reader
    /// asks for it.
    fn focus_on(&mut self, label: &str) {
        let tree = self.frame(Vec::new());
        let (target_node, _) = tree
            .nodes
            .iter()
            .find(|(_, node)| {
                node.label() == Some(label) && node.supports_action(egui::accesskit::Action::Focus)
            })
            .unwrap_or_else(|| panic!("nothing named {label} takes the keyboard"));
        self.frame(vec![Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Focus,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: *target_node,
                data: None,
            },
        )]);
    }

    fn page(&mut self) -> String {
        let form = self
            .workspace
            .form(FormWindow::Settings, &self.context)
            .unwrap();
        form.pages[form.page].title.clone()
    }
}

#[test]
fn the_arrow_keys_change_the_page_of_settings() {
    // AppKit has its own sheet for the toolbar.
    let second = if cfg!(target_os = "macos") {
        "Columns"
    } else {
        "Toolbar"
    };
    let search = if cfg!(windows) {
        "Find a setting"
    } else {
        "Search"
    };
    let mut drawn = Drawn::open(WorkspaceCommand::OpenSettings);
    assert_eq!(drawn.focus(), search);
    drawn.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(drawn.focus(), "General", "Down leaves the search field");
    drawn.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(drawn.page(), second);
    assert_eq!(drawn.focus(), second);
    drawn.press(Key::End, Modifiers::NONE);
    assert_eq!(drawn.page(), "Advanced");
    drawn.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(drawn.page(), "Advanced", "the last page stays");
    drawn.press(Key::ArrowUp, Modifiers::NONE);
    // Without a password store there is no Passwords page between them.
    assert_eq!(drawn.page(), "Presets");

    // The pages are one Tab stop, so the next one is on the page.
    drawn.press(Key::Home, Modifiers::NONE);
    drawn.press(Key::Tab, Modifiers::NONE);
    assert!(drawn.focus().starts_with("Appearance"), "{}", drawn.focus());
    drawn.press(Key::Tab, Modifiers::SHIFT);
    assert_eq!(drawn.focus(), "General");
    drawn.press(Key::F, Modifiers::COMMAND | Modifiers::CTRL);
    assert_eq!(drawn.focus(), search);
}

/// There is no OK button, so closing the window saves what was typed.
#[test]
fn a_text_that_is_still_being_typed_is_saved_when_the_window_closes() {
    let mut drawn = Drawn::open(WorkspaceCommand::OpenSettings);
    drawn
        .workspace
        .open_settings(Some(crate::SettingsPage::Opening));
    drawn.focus_on("Not archives");
    drawn.frame(vec![Event::Text(", cbz".into())]);
    assert!(!drawn.workspace.not_archives.contains(&"cbz".into()));
    drawn.press(Key::W, Modifiers::COMMAND | Modifiers::CTRL);
    assert!(!drawn.workspace.form_window_open(FormWindow::Settings));
    let saved = drawn.workspace.not_archives.clone();
    assert!(saved.contains(&"cbz".into()), "{saved:?}");
    assert!(saved.len() > 1, "{saved:?}");

    // The field does not keep the old text for the next time.
    drawn.workspace.set_not_archives(Arc::new(Vec::new()));
    drawn
        .workspace
        .open_settings(Some(crate::SettingsPage::Opening));
    drawn.frame(Vec::new());
    drawn.focus_on("Not archives");
    drawn.press(Key::W, Modifiers::COMMAND | Modifiers::CTRL);
    assert!(drawn.workspace.not_archives.is_empty());
}

/// A screen reader selects a row and takes the keyboard from the field in
/// one frame. The text is still for the folder it was typed for.
#[test]
fn a_new_name_goes_to_the_folder_it_was_typed_for() {
    let mut drawn = Drawn::open(WorkspaceCommand::OpenSettings);
    drawn.workspace.favorite_places = ["first", "second"]
        .map(|name| arcforge_core::settings::FavoritePlace {
            path: Path::new("/folders").join(name),
            label: name.into(),
        })
        .into();
    drawn
        .workspace
        .open_settings(Some(crate::SettingsPage::Places));
    drawn.frame(Vec::new());
    let row = |drawn: &mut Drawn, name: &str| {
        let tree = drawn.frame(Vec::new());
        tree.nodes
            .iter()
            .filter_map(|(_, node)| node.label())
            .find(|label| label.starts_with(name))
            .unwrap_or_else(|| panic!("no row {name}"))
            .to_owned()
    };
    let first = row(&mut drawn, "first");
    let second = row(&mut drawn, "second");
    drawn.focus_on(&first);
    drawn.focus_on("Name in Files");
    drawn.frame(vec![Event::Text("X".into())]);
    drawn.focus_on(&second);
    drawn.frame(Vec::new());
    let names: Vec<&str> = drawn
        .workspace
        .favorite_places
        .iter()
        .map(|place| place.label.as_str())
        .collect();
    assert_eq!(names, ["firstX", "second"]);
}

/// A screen reader says the note of a setting with its control (#766).
#[test]
fn a_setting_has_its_note_as_description() {
    let mut drawn = Drawn::open(WorkspaceCommand::OpenSettings);
    let form = drawn
        .workspace
        .form(FormWindow::Settings, &drawn.context)
        .unwrap();
    let general = &form.pages[0];
    let tree = drawn.frame(Vec::new());
    for row in &general.rows {
        assert!(
            tree.nodes.iter().any(|(_, node)| {
                node.label()
                    .is_some_and(|label| label.starts_with(&row.label))
                    && node.description() == Some(row.detail.as_str())
            }),
            "{}",
            row.label
        );
    }
}

#[test]
fn the_archive_window_has_its_title_as_accessible_name() {
    let fixture = Fixture::new(b"unused.txt");
    let context = egui::Context::default();
    let mut workspace = opened_workspace(&fixture, &context);
    let title = workspace.portable_window_title();
    assert!(title.ends_with("ArcForge") && title != "ArcForge");
    for (os, name) in [
        (egui::os::OperatingSystem::Nix, Some(title.as_str())),
        // These name the window from its title bar.
        (egui::os::OperatingSystem::Mac, None),
        (egui::os::OperatingSystem::Windows, None),
    ] {
        context.set_os(os);
        context.enable_accesskit();
        let mut output = context.run_ui(egui::RawInput::default(), |ui| workspace.show(ui));
        output.textures_delta.clear();
        let tree = output.platform_output.accesskit_update.unwrap();
        let root = egui::accesskit_root_id().accesskit_id();
        let (_, node) = tree.nodes.iter().find(|(id, _)| *id == root).unwrap();
        assert_eq!(node.label(), name, "{os:?}");
    }
}

#[test]
fn a_page_chosen_during_a_search_ends_the_search() {
    let mut drawn = Drawn::open(WorkspaceCommand::OpenSettings);
    drawn.frame(vec![Event::Text("quarantine".into())]);
    let tree = drawn.frame(Vec::new());
    let shown = |tree: &egui::accesskit::TreeUpdate, label: &str| {
        tree.nodes
            .iter()
            .any(|(_, node)| node.label().is_some_and(|name| name.contains(label)))
    };
    assert!(shown(&tree, "Leave out the download mark"));
    assert!(!shown(&tree, "Appearance"));
    drawn.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(drawn.focus(), "Pages");
    drawn.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(drawn.focus(), "General");
    assert!(shown(&drawn.frame(Vec::new()), "Appearance"));
}

#[test]
fn the_arrow_keys_move_from_the_search_field_into_the_activity_list() {
    let mut drawn = Drawn::open(WorkspaceCommand::ShowActivity);
    assert_eq!(drawn.focus(), "Search");
    drawn.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(drawn.focus(), "Activity");
}

#[test]
fn escape_ends_the_search_and_then_closes_the_window() {
    let mut drawn = Drawn::open(WorkspaceCommand::OpenSettings);
    assert!(drawn.workspace.form_window_open(FormWindow::Settings));
    drawn.frame(vec![Event::Text("size".into())]);
    drawn.press(Key::Escape, Modifiers::NONE);
    assert!(
        drawn.workspace.form_window_open(FormWindow::Settings),
        "Escape ends the search first"
    );
    drawn.press(Key::Escape, Modifiers::NONE);
    assert!(!drawn.workspace.form_window_open(FormWindow::Settings));
}

/// Select by Filter has no search field and no list of pages. All of its
/// page fits, and a text that is still being typed counts when the window
/// closes (#47).
#[test]
fn the_filter_window_fits_and_its_buttons_work() {
    use egui::accesskit::{Action, ActionRequest, TreeId};

    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"docs/guide.txt", b"guide"), (b"readme.txt", b"readme")]),
    )
    .unwrap();
    let mut drawn = Drawn::open(WorkspaceCommand::OpenSettings);
    drawn.press(Key::Escape, Modifiers::NONE);
    drawn.workspace.open(fixture.path.clone(), &drawn.context);
    finish_job(&mut drawn.workspace);
    let open = WorkspaceCommand::SelectByFilter(crate::FilterStart::Last);
    drawn
        .workspace
        .dispatch_command(open.clone(), &drawn.context);
    drawn.frame(Vec::new());

    drawn.focus_on("Value");
    drawn.frame(vec![Event::Text("guide".into())]);
    drawn.press(Key::W, Modifiers::COMMAND | Modifiers::CTRL);
    assert!(!drawn.workspace.form_window_open(FormWindow::Filter));
    drawn.workspace.dispatch_command(open, &drawn.context);
    for _ in 0..3 {
        drawn.workspace.finish_filter(&drawn.context.clone());
        drawn.frame(Vec::new());
    }

    let tree = drawn.frame(Vec::new());
    let named = |label: &str| {
        tree.nodes
            .iter()
            .find(|(_, node)| node.label() == Some(label) || node.value() == Some(label))
            .unwrap_or_else(|| panic!("nothing named {label}"))
    };
    assert!(
        tree.nodes
            .iter()
            .all(|(_, node)| !matches!(node.label(), Some("Pages" | "Search")))
    );
    named("Affected entries: 1 file, 5 B");
    let [rules, remove, select] = ["    Name contains “guide”", "Remove", "Select"].map(named);
    let place = |(_, node): &(egui::accesskit::NodeId, egui::accesskit::Node)| {
        node.bounds().expect("the place of a control")
    };
    assert!(place(rules).y1 < place(remove).y0);
    assert!(place(remove).y1 < place(select).y0);
    assert!(place(select).y1 < 800.0, "{:?}", place(select));
    let press = Event::AccessKitActionRequest(ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: select.0,
        data: None,
    });
    drawn.frame(vec![press]);
    assert!(!drawn.workspace.form_window_open(FormWindow::Filter));
    finish_job(&mut drawn.workspace);
    let context = drawn.context.clone();
    drawn.workspace.finish_filter_selection(&context);
    assert_eq!(drawn.workspace.selected_entries, BTreeSet::from([0]));
}

/// A value counts while it is typed, and typing goes on undisturbed (#788).
#[test]
fn a_filter_value_counts_while_the_field_has_the_keyboard() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[(b"docs/guide.txt", b"guide"), (b"readme.txt", b"readme")]),
    )
    .unwrap();
    let mut drawn = Drawn::open(WorkspaceCommand::OpenSettings);
    drawn.press(Key::Escape, Modifiers::NONE);
    drawn.workspace.open(fixture.path.clone(), &drawn.context);
    finish_job(&mut drawn.workspace);
    drawn.workspace.dispatch_command(
        WorkspaceCommand::SelectByFilter(crate::FilterStart::New),
        &drawn.context,
    );
    drawn.frame(Vec::new());
    // The text of the field, and what the workspace was told.
    let value = |drawn: &mut Drawn| {
        let context = drawn.context.clone();
        let form = drawn.workspace.form(FormWindow::Filter, &context).unwrap();
        let rows = &form.pages[0].rows;
        let row = rows.iter().find(|row| row.label == "Value").unwrap();
        let arcforge_form::Control::Text { value, .. } = &row.control else {
            panic!("the value is a text")
        };
        (value.clone(), form.edits)
    };
    let shown = |drawn: &mut Drawn| {
        let tree = drawn.frame(Vec::new());
        let mut nodes = tree.nodes.iter();
        let (_, field) = nodes
            .find(|(_, node)| node.label() == Some("Value"))
            .expect("the field");
        field.value().unwrap_or_default().to_owned()
    };

    drawn.focus_on("Value");
    for (letter, text) in [("g", "g"), ("u", "gu"), ("d", "gud"), ("e", "gude")] {
        drawn.frame(vec![Event::Text(letter.into())]);
        assert_eq!(value(&mut drawn).0, text);
    }
    // The caret stays where the user puts it, also between frames.
    drawn.press(Key::ArrowLeft, Modifiers::NONE);
    drawn.press(Key::ArrowLeft, Modifiers::NONE);
    drawn.frame(vec![Event::Text("i".into())]);
    drawn.frame(Vec::new());
    assert_eq!(value(&mut drawn), ("guide".into(), 5));
    assert_eq!(shown(&mut drawn), "guide");

    // The list is there while the field still has the keyboard.
    drawn.workspace.finish_filter(&drawn.context.clone());
    let tree = drawn.frame(Vec::new());
    let says = |tree: &egui::accesskit::TreeUpdate, text: &str| {
        let mut nodes = tree.nodes.iter();
        nodes.any(|(_, node)| node.label() == Some(text) || node.value() == Some(text))
    };
    assert!(says(&tree, "Affected entries: 1 file, 5 B"));
    assert_eq!(drawn.focus(), "Value");

    // An input method changes its text in place until the user confirms it.
    drawn.press(Key::End, Modifiers::NONE);
    let compose = |text: &str| {
        Event::Ime(egui::ImeEvent::Preedit {
            text: text.into(),
            active_range_chars: None,
        })
    };
    for text in ["ｇ", "が", "がい"] {
        drawn.frame(vec![compose(text)]);
        drawn.frame(Vec::new());
        assert_eq!(shown(&mut drawn), format!("guide{text}"));
    }
    drawn.frame(vec![Event::Ime(egui::ImeEvent::Commit("ガイ".into()))]);
    assert_eq!(shown(&mut drawn), "guideガイ");
    assert_eq!(value(&mut drawn).0, "guideガイ");

    // Return and leaving the field report nothing that is known already.
    let (_, edits) = value(&mut drawn);
    drawn.press(Key::Enter, Modifiers::NONE);
    drawn.focus_on("Value");
    drawn.press(Key::Tab, Modifiers::NONE);
    assert_eq!(value(&mut drawn), ("guideガイ".into(), edits));

    // A name for a saved filter counts when it is complete.
    drawn.focus_on("Save as");
    drawn.frame(vec![Event::Text("Gu".into())]);
    drawn.frame(vec![Event::Text("ides".into())]);
    assert_eq!(value(&mut drawn).1, edits);
    assert!(drawn.workspace.saved_filters.named("Gu").is_none());
    drawn.press(Key::Enter, Modifiers::NONE);
    assert_eq!(value(&mut drawn).1, edits + 1);
    assert!(drawn.workspace.saved_filters.named("Guides").is_some());
}

/// The filter window opens as high as its page, which then has no scroll bar.
/// Only Linux shows the drawn window, so only its fonts count.
#[cfg(target_os = "linux")]
#[test]
fn the_page_of_the_filter_window_does_not_scroll() {
    let fixture = Fixture::new(b"unused.txt");
    let mut drawn = Drawn::open(WorkspaceCommand::OpenSettings);
    drawn.press(Key::Escape, Modifiers::NONE);
    drawn.workspace.open(fixture.path.clone(), &drawn.context);
    finish_job(&mut drawn.workspace);
    drawn.workspace.dispatch_command(
        WorkspaceCommand::SelectByFilter(crate::FilterStart::Last),
        &drawn.context,
    );
    let mut page_bars = |height: f32| {
        drawn.give_windows(egui::vec2(680.0, height));
        for _ in 0..3 {
            drawn.window_frame(Vec::new());
        }
        let tree = drawn.window_frame(Vec::new());
        (tree.nodes.iter())
            .filter(|(_, node)| node.label() == Some("Vertical scroll bar"))
            .filter_map(|(_, node)| node.bounds())
            .filter(|bar| bar.y1 - bar.y0 > f64::from(height) / 2.0)
            .collect::<Vec<_>>()
    };
    assert_eq!(page_bars(780.0), []);
    assert_eq!(page_bars(900.0), []);
    assert_eq!(page_bars(500.0).len(), 1, "a low window scrolls");
}

/// With every rule and every note, and for a saved filter before and after a
/// change, the whole page is in view. No row comes or goes with a letter.
/// Only Linux shows the drawn window, so only its fonts count.
#[cfg(target_os = "linux")]
#[test]
fn the_page_of_the_filter_window_fits_in_every_state() {
    let fixture = Fixture::new(b"unused.txt");
    fs::write(
        &fixture.path,
        stored_zip_entries(&[
            (b"docs/guide.txt", b"guide"),
            (b"docs/plan.txt", b"plan"),
            (b"readme.txt", b"readme"),
        ]),
    )
    .unwrap();
    let mut drawn = Drawn::open(WorkspaceCommand::OpenSettings);
    drawn.press(Key::Escape, Modifiers::NONE);
    drawn.workspace.open(fixture.path.clone(), &drawn.context);
    finish_job(&mut drawn.workspace);
    drawn.workspace.dispatch_command(
        WorkspaceCommand::SelectByFilter(crate::FilterStart::New),
        &drawn.context,
    );
    drawn.give_windows(egui::vec2(680.0, 780.0));
    let context = drawn.context.clone();
    let row = |drawn: &mut Drawn, label: &str| {
        let form = drawn.workspace.form(FormWindow::Filter, &context).unwrap();
        let mut rows = form.pages.into_iter().flat_map(|page| page.rows);
        rows.find(|row| row.label == label)
    };
    let act = |drawn: &mut Drawn, event: arcforge_form::FormEvent| {
        drawn
            .workspace
            .apply_form_event(FormWindow::Filter, event, &context);
        drawn.workspace.finish_filter(&context);
    };
    let type_in = |drawn: &mut Drawn, label: &str, text: &str| {
        let row = row(drawn, label).expect(label).key;
        let text = text.into();
        act(drawn, arcforge_form::FormEvent::Edit { row, text });
    };
    let labels = |drawn: &mut Drawn| {
        let form = drawn.workspace.form(FormWindow::Filter, &context).unwrap();
        let rows = form.pages[0].rows.iter();
        rows.map(|row| row.key).collect::<Vec<_>>()
    };
    let mut scrolls = Vec::new();
    let mut check = |drawn: &mut Drawn, state: String| {
        for _ in 0..3 {
            drawn.window_frame(Vec::new());
        }
        let tree = drawn.window_frame(Vec::new());
        let bars = (tree.nodes.iter())
            .filter(|(_, node)| node.label() == Some("Vertical scroll bar"))
            .filter_map(|(_, node)| node.bounds());
        if bars.into_iter().any(|bar| bar.y1 - bar.y0 > 390.0) {
            scrolls.push(state);
        }
    };

    check(&mut drawn, "new".into());
    type_in(&mut drawn, "Value", "guide");
    type_in(&mut drawn, "Save as", "Guides");
    check(&mut drawn, "saved".into());
    let before = labels(&mut drawn);
    type_in(&mut drawn, "Value", "guides");
    check(&mut drawn, "changed".into());
    assert_eq!(labels(&mut drawn), before, "no row moves the field away");
    type_in(&mut drawn, "Save as", "Guides");
    let refused = row(&mut drawn, "Save as").unwrap();
    assert_eq!(refused.detail, "This name is in use. Choose another one.");
    check(&mut drawn, "refused name".into());

    let rule = row(&mut drawn, "Rule").unwrap();
    let arcforge_form::Control::Choice { options, .. } = rule.control else {
        panic!("the rule is a choice")
    };
    for (option, name) in options.into_iter().enumerate() {
        act(
            &mut drawn,
            arcforge_form::FormEvent::Choose {
                row: rule.key,
                option,
            },
        );
        check(&mut drawn, name.clone());
        for value in ["", "docs", "docs/**", "2020-01-01", "7"] {
            if row(&mut drawn, "Value").is_some() {
                type_in(&mut drawn, "Value", value);
                check(&mut drawn, format!("{name} {value:?}"));
            }
        }
    }
    assert!(scrolls.is_empty(), "{scrolls:#?}");
}

/// Each window of the workspace is a window of the system in the app, and a
/// button there has its menu over it, not over the archive.
#[test]
fn the_menu_of_a_button_opens_in_the_window_of_the_button() {
    let mut drawn = Drawn::open(WorkspaceCommand::OpenSettings);
    drawn.give_windows(egui::vec2(780.0, 560.0));
    let mut frame = |events: Vec<Event>| drawn.window_frame(events);
    for _ in 0..3 {
        frame(Vec::new());
    }
    let tree = frame(Vec::new());
    let (button, _) = tree
        .nodes
        .iter()
        .find(|(_, node)| {
            node.role() == egui::accesskit::Role::ComboBox
                && node
                    .label()
                    .is_some_and(|label| label.starts_with("Appearance"))
        })
        .expect("the Appearance button");
    frame(vec![Event::AccessKitActionRequest(
        egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Focus,
            target_tree: egui::accesskit::TreeId::ROOT,
            target_node: *button,
            data: None,
        },
    )]);
    let mut press = |key| {
        for pressed in [true, false] {
            frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
        }
        frame(Vec::new())
    };
    let tree = press(Key::Space);
    let shows = |tree: &egui::accesskit::TreeUpdate, label: &str| {
        tree.nodes
            .iter()
            .any(|(_, node)| node.label() == Some(label))
    };
    assert!(shows(&tree, "Dark"), "the menu is in another window");
    press(Key::ArrowDown);
    let tree = press(Key::Enter);
    assert!(!shows(&tree, "Dark"));
    assert_eq!(drawn.workspace.appearance, crate::Appearance::Light);
}

impl Drawn {
    /// The table of the page on screen.
    fn table(&mut self) -> arcforge_form::Table {
        let form = self
            .workspace
            .form(FormWindow::Settings, &self.context)
            .unwrap();
        let rows = &form.pages[form.page].rows;
        let table = rows.iter().find_map(|row| match &row.control {
            arcforge_form::Control::Table(table) => Some(table.clone()),
            _ => None,
        });
        table.expect("the page has a table")
    }

    fn node(&mut self, label: &str) -> Option<egui::accesskit::Node> {
        let tree = self.frame(Vec::new());
        tree.nodes
            .into_iter()
            .map(|(_, node)| node)
            .find(|node| node.label() == Some(label))
    }
}

/// The titles and the search field of the list of formats work from the
/// keyboard, and a screen reader hears the new order (#1055).
#[test]
fn the_list_of_formats_is_sorted_and_searched_from_the_keyboard() {
    use egui::accesskit::{Live, Role, SortDirection};

    let mut drawn = Drawn::open(WorkspaceCommand::OpenSettings);
    drawn
        .workspace
        .open_settings(Some(crate::SettingsPage::Formats));
    drawn.frame(Vec::new());
    let title = drawn.node("Extensions").expect("the title of the column");
    assert_eq!(title.role(), Role::ColumnHeader);
    assert_eq!(title.sort_direction(), None);

    drawn.focus_on("Extensions");
    drawn.press(Key::Space, Modifiers::NONE);
    let order = drawn.table().order.expect("the rows are sorted");
    assert_eq!((order.column, order.descending), (1, false));
    let title = drawn.node("Extensions").unwrap();
    assert_eq!(title.sort_direction(), Some(SortDirection::Ascending));
    let said = drawn.node("sorted by Extensions, ascending").unwrap();
    assert_eq!(said.live(), Some(Live::Polite));
    drawn.press(Key::Enter, Modifiers::NONE);
    assert!(drawn.table().order.unwrap().descending);

    let field = platform_case("Search Formats");
    drawn.focus_on(&field);
    drawn.frame(vec![Event::Text(".xz".into())]);
    let table = drawn.table();
    assert_eq!(table.search.as_ref().unwrap().text, ".xz");
    let shown = table.matching(".xz").len();
    assert!(shown > 0 && shown < table.rows.len());
    let list = drawn.node("Formats").unwrap();
    assert_eq!(list.size_of_set(), Some(shown), "the list shows them");

    // Down goes from the field to the list, and Escape ends the search
    // before it closes the window.
    drawn.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(drawn.focus(), "Formats");
    drawn.press(Key::Escape, Modifiers::NONE);
    assert_eq!(drawn.table().search.unwrap().text, "");
    assert_eq!(drawn.focus(), field);
    assert!(drawn.workspace.form_window_open(FormWindow::Settings));
    drawn.press(Key::Escape, Modifiers::NONE);
    assert!(!drawn.workspace.form_window_open(FormWindow::Settings));
}

/// A new order can move the selected row far away. The list scrolls to it,
/// as the lists of macOS and Windows do.
#[test]
fn a_new_order_keeps_the_selected_row_on_the_screen() {
    let mut drawn = Drawn::open(WorkspaceCommand::OpenSettings);
    drawn
        .workspace
        .open_settings(Some(crate::SettingsPage::Formats));
    drawn.frame(Vec::new());
    // On Linux a tab of the window has the name of the list as well.
    drawn.focus_on(&platform_case("Search Formats"));
    drawn.frame(Vec::new());
    drawn.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(drawn.focus(), "Formats");
    drawn.press(Key::End, Modifiers::NONE);
    let table = drawn.table();
    let chosen = table.selection().expect("End selects a row").cells.clone();
    let title = table.columns[0].title.clone();
    // Only the rows on the screen are in the tree.
    let on_screen = |drawn: &mut Drawn| {
        let tree = drawn.frame(Vec::new());
        tree.nodes.iter().any(|(_, node)| {
            node.role() == egui::accesskit::Role::ListBoxOption
                && node.is_selected() == Some(true)
                && node
                    .label()
                    .is_some_and(|label| label.starts_with(&chosen[0]))
        })
    };
    assert!(on_screen(&mut drawn), "{chosen:?}");
    for _ in 0..2 {
        drawn.focus_on(&title);
        drawn.press(Key::Space, Modifiers::NONE);
        let table = drawn.table();
        let order = table.order.expect("the rows are sorted");
        assert_eq!(table.selection().unwrap().cells, chosen);
        assert!(on_screen(&mut drawn), "{chosen:?} with {order:?}");
    }
}

impl UsesPages for Drawn {
    fn workspace(&self) -> &ArchiveWorkspace {
        &self.workspace
    }

    fn workspace_mut(&mut self) -> &mut ArchiveWorkspace {
        &mut self.workspace
    }

    fn context(&self) -> egui::Context {
        self.context.clone()
    }
}

impl Drawn {
    /// New Archive with one file, in a window of the system.
    fn new_archive(folder: &std::path::Path) -> Self {
        let file = folder.join("work.txt");
        fs::write(&file, b"work").unwrap();
        let mut drawn = Self::open(WorkspaceCommand::NewArchive);
        drawn.workspace.creation_sources_picked(Some(vec![file]));
        drawn.settle();
        drawn.give_windows(egui::vec2(800.0, 640.0));
        drawn.window_frame(Vec::new());
        drawn
    }

    fn show_page(&mut self, step: Step) {
        self.send(arcforge_form::FormEvent::Page(self.page_of(step)));
        self.window_frame(Vec::new());
    }

    /// Give the keyboard to the field `label` in the window, and type.
    fn type_in(&mut self, label: &str, text: &str) {
        let tree = self.window_frame(Vec::new());
        let field = node_named(&tree, label, egui::accesskit::Role::TextInput);
        self.window_frame(vec![asks(field, egui::accesskit::Action::Focus)]);
        self.window_frame(Vec::new());
        self.window_frame(vec![key_event(Key::A, Modifiers::COMMAND)]);
        self.window_frame(vec![Event::Text(text.into())]);
    }

    /// What the page has in the field with `key`.
    fn value_of(&mut self, step: Step, key: u16) -> String {
        match self.row(step, key).control {
            arcforge_form::Control::Text { value, .. } => value,
            other => panic!("{other:?}"),
        }
    }
}

fn node_named(
    tree: &egui::accesskit::TreeUpdate,
    label: &str,
    role: egui::accesskit::Role,
) -> egui::accesskit::NodeId {
    let found = tree
        .nodes
        .iter()
        .find(|(_, node)| node.role() == role && node.label() == Some(label));
    found
        .unwrap_or_else(|| panic!("no {role:?} named {label}"))
        .0
}

fn asks(target_node: egui::accesskit::NodeId, action: egui::accesskit::Action) -> Event {
    Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
        action,
        target_tree: egui::accesskit::TreeId::ROOT,
        target_node,
        data: None,
    })
}

fn key_event(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// A way to leave the page while a field still has a text that was typed.
#[derive(Clone, Copy, Debug)]
enum Leave {
    Key(Modifiers),
    /// A button at the bottom, as a screen reader or a mnemonic presses it.
    Button(&'static str),
    /// A press and its release in one frame on a step at the side.
    Step(&'static str),
}

impl Leave {
    fn events(self, drawn: &mut Drawn) -> Vec<Event> {
        let click = egui::accesskit::Action::Click;
        match self {
            Self::Key(modifiers) => vec![key_event(Key::Enter, modifiers)],
            Self::Button(title) => {
                let tree = drawn.window_frame(Vec::new());
                vec![asks(
                    node_named(&tree, title, egui::accesskit::Role::Button),
                    click,
                )]
            }
            Self::Step(title) => {
                let tree = drawn.window_frame(Vec::new());
                let (_, node) = tree
                    .nodes
                    .iter()
                    .find(|(_, node)| {
                        node.role() == egui::accesskit::Role::Tab
                            && node.label().is_some_and(|label| label.starts_with(title))
                    })
                    .expect("the step");
                let bounds = node.bounds().expect("it is on screen");
                let pos = egui::pos2(
                    (bounds.x0 + bounds.x1) as f32 / 2.0,
                    (bounds.y0 + bounds.y1) as f32 / 2.0,
                );
                let button = |pressed| Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                vec![Event::PointerMoved(pos), button(true), button(false)]
            }
        }
    }
}

/// The page comes before the key in the frame: a text that was typed counts,
/// however the user goes on. Return is taken by the window and not by the
/// field, and a click can come and go within one frame.
#[test]
fn a_typed_text_counts_however_the_user_goes_on() {
    let create = Modifiers::COMMAND;
    for leave in [
        Leave::Key(Modifiers::NONE),
        Leave::Key(create),
        Leave::Button("Create"),
        Leave::Button("Back"),
        Leave::Step("Files"),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let mut drawn = Drawn::new_archive(folder.path());
        drawn.show_page(Step::Save);
        drawn.type_in("Name", "Workshop.zip");
        let events = leave.events(&mut drawn);
        drawn.window_frame(events);
        drawn.window_frame(Vec::new());
        assert_eq!(
            drawn.value_of(Step::Save, key::NAME),
            "Workshop.zip",
            "{leave:?}"
        );
        drawn.settle();
        let creates = matches!(leave, Leave::Key(_) | Leave::Button("Create"));
        let made = folder.path().join("Workshop.zip").exists();
        assert_eq!(made, creates, "{leave:?}");
        assert!(!folder.path().join("work.txt.zip").exists(), "{leave:?}");
    }
    for leave in [
        Leave::Key(Modifiers::NONE),
        Leave::Key(create),
        Leave::Button(if cfg!(target_os = "macos") {
            "Continue"
        } else {
            "Next"
        }),
        Leave::Step("Purpose"),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let mut drawn = Drawn::new_archive(folder.path());
        drawn.choose(Step::Parts, key::PARTS, "Several parts");
        drawn.choose(Step::Parts, key::PART_SIZE, "Another size");
        drawn.type_in("Another size", "100 KB");
        let events = leave.events(&mut drawn);
        drawn.window_frame(events);
        drawn.window_frame(Vec::new());
        let state = drawn.state(Step::Parts);
        assert_eq!(state, "Parts of 100 kB", "{leave:?}");
    }
}

/// Ctrl+Return creates from every page, and not a click on what has the
/// keyboard at the same time.
#[test]
fn control_return_creates_on_every_page() {
    for step in [Step::Files, Step::Purpose, Step::Compression, Step::Parts] {
        let folder = tempfile::tempdir().unwrap();
        let mut drawn = Drawn::new_archive(folder.path());
        drawn.show_page(step);
        drawn.window_frame(vec![key_event(Key::Tab, Modifiers::NONE)]);
        drawn.window_frame(Vec::new());
        let page = drawn.form().page;
        drawn.window_frame(vec![key_event(Key::Enter, Modifiers::COMMAND)]);
        assert!(drawn.form().assistant.unwrap().locked, "{step:?}");
        assert_eq!(drawn.form().page, page, "{step:?}");
        drawn.settle();
        assert!(folder.path().join("work.txt.zip").exists(), "{step:?}");
    }
}

/// A slow frame can hold a click on a step and the Ctrl+Return after it. The
/// key was taken then, and nothing happened.
#[test]
fn control_return_counts_in_the_frame_of_a_click_on_a_step() {
    let folder = tempfile::tempdir().unwrap();
    let mut drawn = Drawn::new_archive(folder.path());
    drawn.show_page(Step::Parts);
    let mut events = Leave::Step("Purpose").events(&mut drawn);
    events.push(key_event(Key::Enter, Modifiers::COMMAND));
    drawn.window_frame(events);
    assert!(drawn.form().assistant.unwrap().locked);
    assert_eq!(drawn.form().page, drawn.page_of(Step::Purpose));
    drawn.settle();
    assert!(folder.path().join("work.txt.zip").exists());
}

/// Return on a button presses it, and does not go on as well.
#[test]
fn return_on_a_button_presses_only_the_button() {
    let folder = tempfile::tempdir().unwrap();
    let mut drawn = Drawn::new_archive(folder.path());
    drawn.show_page(Step::Compression);
    let tree = drawn.window_frame(Vec::new());
    let back = node_named(&tree, "Back", egui::accesskit::Role::Button);
    drawn.window_frame(vec![asks(back, egui::accesskit::Action::Focus)]);
    drawn.window_frame(vec![key_event(Key::Enter, Modifiers::NONE)]);
    drawn.window_frame(Vec::new());
    assert_eq!(drawn.form().page, drawn.page_of(Step::Purpose));
}

/// The archive window waits for New Archive: when it comes to the front, New
/// Archive comes with it, each time. A window manager can miss the request, so
/// it is repeated for a short time.
#[test]
fn new_archive_comes_to_the_front_with_its_archive_window() {
    let folder = tempfile::tempdir().unwrap();
    let mut drawn = Drawn::new_archive(folder.path());
    let new_archive = crate::forms::drawn_viewport(FormWindow::NewArchive);
    let mut now = 100.0;
    let mut frame = |focused, after| {
        now += after;
        let mut input = egui::RawInput {
            time: Some(now),
            ..egui::RawInput::default()
        };
        let own = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        own.focused = Some(focused);
        let mut output = drawn
            .context
            .run_ui(input, |ui| drawn.workspace.show_form_windows(ui.ctx()));
        output.textures_delta.clear();
        let raises = output
            .viewport_output
            .get(&new_archive)
            .is_some_and(|it| it.commands.contains(&egui::ViewportCommand::Focus));
        // A form update often repaints the owner before the next focus
        // attempt. That frame must also schedule the outstanding retry.
        if focused && !raises && after < 0.1 {
            let delay = output.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            assert!(delay <= std::time::Duration::from_millis(200), "{delay:?}");
        }
        raises
    };
    frame(false, 0.01);
    for _ in 0..2 {
        assert!(frame(true, 0.01), "it came to the front");
        for _ in 0..5 {
            assert!(!frame(true, 0.01), "not in each frame");
        }
        let again = (0..50).filter(|_| frame(true, 0.5)).count();
        assert_eq!(again, 9, "until the window manager had its time");
        assert!(!frame(false, 0.01));
    }
}

/// Asked for from the file manager, with no archive window yet: the window
/// is New Archive, and it is the archive window once the archive is made.
#[test]
fn new_archive_from_outside_is_the_only_window() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("work.txt");
    fs::write(&file, b"work").unwrap();
    let start = || {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut workspace = ArchiveWorkspace::default();
        workspace.set_form_host(FormHost::Drawn);
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        workspace.new_archive_from_files(vec![file.clone()], &context);
        workspace.let_new_archive_stand_alone();
        let mut drawn = Drawn { context, workspace };
        drawn.settle();
        drawn
    };
    let show = |drawn: &mut Drawn, events: Vec<Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1050.0, 680.0),
            )),
            events,
            ..Default::default()
        };
        let mut output = drawn.context.run_ui(input, |ui| drawn.workspace.show(ui));
        output.textures_delta.clear();
        output
    };
    let closes = |output: &egui::FullOutput| {
        let own = &output.viewport_output[&egui::ViewportId::ROOT];
        own.commands.contains(&egui::ViewportCommand::Close)
    };

    let mut drawn = start();
    let title = platform_case("New Archive");
    assert_eq!(drawn.workspace.portable_window_title(), title);
    let output = show(&mut drawn, Vec::new());
    assert_eq!(output.viewport_output.len(), 1, "there is no second window");
    let tree = output.platform_output.accesskit_update.unwrap();
    let says = |text: &str| {
        tree.nodes
            .iter()
            .any(|(_, node)| node.label() == Some(text))
    };
    assert!(says("Create") && says("Cancel"));
    // It takes the keys and clicks itself.
    let mut input = egui::RawInput {
        events: vec![key_event(Key::Escape, Modifiers::NONE)],
        ..Default::default()
    };
    drawn.workspace.hold_input_under_a_dialog(&mut input);
    assert_eq!(input.events.len(), 1);

    // Cancel ends it with its window.
    show(&mut drawn, input.events);
    assert!(drawn.workspace.new_archive.is_none());
    assert!(closes(&show(&mut drawn, Vec::new())));

    let mut drawn = start();
    show(&mut drawn, vec![key_event(Key::Enter, Modifiers::COMMAND)]);
    drawn.settle();
    assert!(!closes(&show(&mut drawn, Vec::new())));
    assert!(drawn.workspace.document.is_some());
    assert_ne!(drawn.workspace.portable_window_title(), title);
}

impl Drawn {
    /// The name of the element of the window that has the keyboard.
    fn window_focus(&mut self) -> String {
        let tree = self.window_frame(Vec::new());
        let node = tree.nodes.iter().find(|(id, _)| *id == tree.focus);
        let label = node.and_then(|(_, node)| node.label());
        label.unwrap_or_default().to_owned()
    }

    fn window_key(&mut self, key: Key) -> String {
        self.window_frame(vec![key_event(key, Modifiers::NONE)]);
        self.window_focus()
    }
}

/// Tab reaches the page, then the buttons as they stand, then the steps. The
/// keyboard starts on the page, also on the next one.
#[test]
fn the_keyboard_goes_over_the_page_the_buttons_and_the_steps() {
    let folder = tempfile::tempdir().unwrap();
    let mut drawn = Drawn::new_archive(folder.path());
    assert_eq!(drawn.window_focus(), "Name");
    drawn.send(arcforge_form::FormEvent::Detail(true));
    drawn.window_frame(Vec::new());
    assert_eq!(drawn.window_focus(), "Files");
    let mut order = Vec::new();
    for _ in 0..40 {
        let at = drawn.window_key(Key::Tab);
        if at == "Files" {
            break;
        }
        order.push(at);
    }
    // macOS calls the button Continue.
    let next = if cfg!(target_os = "macos") {
        "Continue"
    } else {
        "Next"
    };
    let fewer = platform_case("Fewer Options");
    let around = ["Cancel", &fewer, next, "Create", "Steps"];
    let at = order.windows(5).position(|names| names == around);
    let at = at.unwrap_or_else(|| panic!("{order:?}"));
    let add = platform_case("Add Files…");
    assert!(order[..at].contains(&add), "{order:?}");
    assert_eq!(order[at + 5], "Chosen", "and the page again: {order:?}");

    // Return in the list goes on. On a radio button it does too, and
    // chooses nothing.
    assert_eq!(drawn.window_key(Key::Enter), "Send it to anyone");
    assert_eq!(drawn.window_key(Key::ArrowDown), "As small as possible");
    assert_eq!(drawn.window_key(Key::Enter), "Compression");
    assert_eq!(drawn.form().page, drawn.page_of(Step::Compression));
    assert_eq!(
        drawn.chosen(Step::Purpose, key::PURPOSE),
        "As small as possible"
    );

    // Back on the page, the keyboard is on what is chosen there.
    drawn.show_page(Step::Purpose);
    assert_eq!(drawn.window_focus(), "As small as possible");

    // Somebody who moves in the steps stays there.
    let tree = drawn.window_frame(Vec::new());
    let steps = node_named(&tree, "Steps", egui::accesskit::Role::TabList);
    drawn.window_frame(vec![asks(steps, egui::accesskit::Action::Focus)]);
    assert_eq!(drawn.window_key(Key::ArrowDown), "Steps");
    assert_eq!(drawn.form().page, drawn.page_of(Step::Compression));
}

/// The window can go while the field Name has the keyboard, for example when
/// the archive window closes. The next New Archive starts with its own name.
#[test]
fn a_new_window_has_no_text_of_the_one_before() {
    let folder = tempfile::tempdir().unwrap();
    let other = folder.path().join("other.txt");
    fs::write(&other, b"other").unwrap();
    for typed in [None, Some("Typed.7z")] {
        let mut drawn = Drawn::new_archive(folder.path());
        drawn.kind("7z");
        drawn.show_page(Step::Save);
        drawn.window_frame(Vec::new());
        assert_eq!(drawn.window_focus(), "Name");
        if let Some(text) = typed {
            drawn.window_frame(vec![key_event(Key::A, Modifiers::COMMAND)]);
            drawn.window_frame(vec![Event::Text(text.into())]);
        }
        drawn.workspace.cancel_new_archive();
        if typed.is_some() {
            // Nobody sees a frame without the window between the two scenes
            // of a capture, but a person does.
            drawn.frame(Vec::new());
        }
        drawn
            .workspace
            .dispatch_command(WorkspaceCommand::NewArchive, &drawn.context.clone());
        drawn
            .workspace
            .creation_sources_picked(Some(vec![other.clone()]));
        drawn.settle();
        drawn.choose(Step::Purpose, key::PURPOSE, "Send it to anyone");
        drawn.show_page(Step::Save);
        for _ in 0..3 {
            drawn.window_frame(Vec::new());
        }
        let create = Leave::Key(Modifiers::NONE).events(&mut drawn);
        drawn.window_frame(create);
        drawn.settle();
        assert!(folder.path().join("other.txt.zip").exists(), "{typed:?}");
        fs::remove_file(folder.path().join("other.txt.zip")).unwrap();
    }
}

/// Return in the name of a preset saves the preset, and makes no archive.
#[test]
fn return_in_the_name_of_a_preset_saves_it() {
    let folder = tempfile::tempdir().unwrap();
    let mut drawn = Drawn::new_archive(folder.path());
    UsesPages::press(&mut drawn, Step::Save, key::SAVE_PRESET);
    drawn.window_frame(Vec::new());
    drawn.type_in("Preset name", "Mail");
    drawn.window_frame(vec![key_event(Key::Enter, Modifiers::NONE)]);
    drawn.settle();
    let presets = drawn.workspace.presets.items();
    assert_eq!(presets.len(), 1);
    assert_eq!(presets[0].name, "Mail");
    assert!(!folder.path().join("work.txt.zip").exists());
    assert!(drawn.find(Step::Save, key::PRESET_NAME).is_none());
}
