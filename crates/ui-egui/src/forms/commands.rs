//! Find a Command (#146): the menu bar's commands in one list with a search
//! field, for Windows and Linux. macOS has the same search at the top of
//! its Help menu.
//!
//! The list is made from the menus themselves, so a command cannot be in
//! one and not in the other, and it is enabled in both or in neither.

use arcforge_form::{Accept, Control, Form, FormEvent, Page, Row, Table, TableRow};

use super::settings::{column, table_button};
use super::{FormWindow, table_key};
use crate::ArchiveWorkspace;
use crate::row_menu::{MenuCommand, MenuEntry};

const RUN: u16 = 1;

#[derive(Default)]
pub(super) struct State {
    selected: Option<u32>,
}

pub(crate) struct Found {
    /// Made from the command's place in the menus, so it names the same
    /// command after the menus changed.
    pub key: u32,
    pub title: String,
    /// The menus that lead to the command, as "View › Appearance".
    pub menu: String,
    pub shortcut: Option<egui::KeyboardShortcut>,
    pub enabled: bool,
    pub checked: Option<bool>,
    pub command: MenuCommand,
}

/// Other words for a command, by a word of its title.
const SYNONYMS: &[(&str, &str)] = &[
    ("extract", "unzip unpack decompress expand"),
    ("new archive", "create zip compress pack"),
    ("add ", "insert import"),
    ("test", "verify check integrity crc"),
    ("repair", "fix recover damaged"),
    ("delete", "remove erase"),
    ("rename", "change name"),
    ("appearance", "theme dark light"),
    ("settings", "preferences options configuration"),
    ("preferences", "settings options configuration"),
    ("search", "find filter"),
    ("by filter", "rules pattern glob wildcard exclude matching"),
    ("inspector", "info details preview"),
    ("encoding", "charset codepage names"),
    ("password", "forget keychain keyring"),
    ("set password", "encrypt protect lock aes decrypt"),
    ("files pane", "sidebar favorites tree"),
    ("revert", "reload reopen discard"),
    ("activity", "log history transcript"),
    ("export listing", "csv text report"),
];

fn synonyms(title: &str, menu: &str) -> String {
    let text = format!("{menu} {title}").to_lowercase();
    SYNONYMS
        .iter()
        .filter(|(word, _)| text.contains(word))
        .map(|(_, words)| *words)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Most commands have a unique menu path. A new mount can reuse a previous
/// mount's label, so keep its session identity in the search result too.
fn command_key(menu: &str, title: &str, _command: &MenuCommand) -> u32 {
    let bytes = menu.bytes().chain([0]).chain(title.bytes());
    #[cfg(any(windows, target_os = "linux"))]
    if let MenuCommand::Workspace(
        crate::WorkspaceCommand::OpenMountedFolder(key)
        | crate::WorkspaceCommand::UnmountArchive(key),
    ) = _command
    {
        return table_key(
            bytes
                .chain([0])
                .chain(key.id.to_be_bytes())
                .chain(key.path.as_os_str().as_encoded_bytes().iter().copied()),
        );
    }
    table_key(bytes)
}

/// Every command of `menus` in their order. A file of Open Recent is not a
/// command, so that menu is left out.
pub(crate) fn find_commands(menus: &[MenuEntry]) -> Vec<Found> {
    fn walk(entries: &[MenuEntry], menu: &str, enabled: bool, found: &mut Vec<Found>) {
        for entry in entries {
            match entry {
                MenuEntry::Item {
                    command: MenuCommand::Files(_),
                    ..
                }
                | MenuEntry::Separator => {}
                MenuEntry::Item {
                    title,
                    enabled: available,
                    checked,
                    shortcut,
                    command,
                    ..
                } => found.push(Found {
                    key: command_key(menu, title, command),
                    title: title.clone(),
                    menu: menu.into(),
                    shortcut: *shortcut,
                    enabled: enabled && *available,
                    checked: *checked,
                    command: command.clone(),
                }),
                MenuEntry::Submenu {
                    title,
                    enabled: available,
                    entries,
                } => {
                    let path = if menu.is_empty() {
                        title.clone()
                    } else {
                        format!("{menu} › {title}")
                    };
                    walk(entries, &path, enabled && *available, found);
                }
            }
        }
    }
    let mut found = Vec::new();
    walk(menus, "", true, &mut found);
    found
}

impl ArchiveWorkspace {
    /// The menus as they are once this window is closed. It can hold the
    /// archive window, whose commands are all unavailable then.
    fn commands_behind_the_window(&mut self) -> Option<Vec<Found>> {
        let state = self.forms.commands.take()?;
        let commands = find_commands(&self.desktop_menus());
        self.forms.commands = Some(state);
        Some(commands)
    }

    pub(super) fn commands_form(&mut self, context: &egui::Context) -> Option<Form> {
        let commands = self.commands_behind_the_window()?;
        let selected = self.forms.commands.as_ref()?.selected;
        let rows: Vec<TableRow> = commands
            .iter()
            .map(|found| TableRow {
                key: found.key,
                cells: vec![
                    if found.checked == Some(true) {
                        format!("{} (on)", found.title)
                    } else {
                        found.title.clone()
                    },
                    found.menu.clone(),
                    found
                        .shortcut
                        .map(|shortcut| crate::keys::shortcut_text(context, &shortcut))
                        .unwrap_or_default(),
                ],
                keywords: synonyms(&found.title, &found.menu),
                enabled: found.enabled,
                ..TableRow::default()
            })
            .collect();
        let selected = selected.and_then(|key| rows.iter().position(|row| row.key == key));
        let runs = selected.is_some_and(|index| rows[index].enabled);
        Some(Form {
            title: "Find a Command".into(),
            pages: vec![Page {
                title: "Commands".into(),
                symbol: "command",
                rows: vec![Row {
                    key: 1,
                    label: "Commands".into(),
                    detail: String::new(),
                    keywords: &[],
                    icon_choices: None,
                    enabled: true,
                    control: Control::Table(Table {
                        columns: vec![
                            column("Command", 46),
                            column("Menu", 34),
                            column("Shortcut", 20),
                        ],
                        rows,
                        selected,
                        buttons: vec![table_button(RUN, "Run", runs)],
                        empty: "No command matches.".into(),
                        ..Table::default()
                    }),
                }],
                ..Page::default()
            }],
            page: 0,
            search_hint: "Type what you want to do".into(),
            accept: Some(Accept {
                title: "Run".into(),
                button: RUN,
            }),
            ..Form::default()
        })
    }

    pub(super) fn apply_commands_event(&mut self, event: FormEvent, context: &egui::Context) {
        let Some(state) = &mut self.forms.commands else {
            return;
        };
        match event {
            FormEvent::Select { item, .. } => state.selected = item,
            FormEvent::TableButton {
                button: RUN, item, ..
            } => {
                let command = self
                    .commands_behind_the_window()
                    .into_iter()
                    .flatten()
                    .find(|found| Some(found.key) == item && found.enabled)
                    .map(|found| found.command);
                if let Some(command) = command {
                    self.close_form_for(FormWindow::Commands, command, context);
                }
            }
            _ => {}
        }
    }
}
