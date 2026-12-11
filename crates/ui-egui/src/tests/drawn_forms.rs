//! The keyboard in the windows the workspace draws on Linux.

use egui::{Event, Key, Modifiers};

use super::*;
use crate::{FormHost, FormWindow};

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
        "Extracting"
    } else {
        "Toolbar"
    };
    let mut drawn = Drawn::open(WorkspaceCommand::OpenSettings);
    assert_eq!(drawn.focus(), "Search");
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
    assert_eq!(drawn.page(), "Places");

    // The pages are one Tab stop, so the next one is on the page.
    drawn.press(Key::Home, Modifiers::NONE);
    drawn.press(Key::Tab, Modifiers::NONE);
    assert!(drawn.focus().starts_with("Appearance"), "{}", drawn.focus());
    drawn.press(Key::Tab, Modifiers::SHIFT);
    assert_eq!(drawn.focus(), "General");
    drawn.press(Key::F, Modifiers::COMMAND | Modifiers::CTRL);
    assert_eq!(drawn.focus(), "Search");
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
