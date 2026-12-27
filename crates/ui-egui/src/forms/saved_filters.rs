//! The Filters page of Settings (#47): the saved filters by name. Their rules
//! are changed in Select by Filter, beside the entries they take.

use arcforge_core::archive::{FilterRules, escape_display};
use arcforge_core::settings::saved::{Saved, SavedError, SavedList};
use arcforge_form::{Control, Row, Table, TableRow};

use super::filter::FilterStart;
use super::settings::{column, row, table_button};
use super::{FormHost, FormWindow, table_key};
use crate::filter_rules::Editor;
use crate::new_archive::platform_case;
use crate::preferences::{Change, FilterChange};
use crate::row_menu::MenuCommand;
use crate::{ArchiveWorkspace, WorkspaceCommand};

pub(super) const LIST: u16 = 90;
pub(super) const NAME: u16 = 91;

const NEW: u16 = 1;
const EDIT: u16 = 2;
const DUPLICATE: u16 = 3;
const REMOVE: u16 = 4;
const COPY: u16 = 5;

#[derive(Default)]
pub(super) struct State {
    selected: Option<u32>,
    /// A name that was refused, and why.
    refused: Option<(String, SavedError)>,
}

impl State {
    pub(super) fn select(&mut self, item: Option<u32>) {
        if self.selected != item {
            self.selected = item;
            self.refused = None;
        }
    }
}

fn key(item: &Saved<FilterRules>) -> u32 {
    table_key(item.id.bytes())
}

fn selected<'a>(
    list: &'a SavedList<FilterRules>,
    state: &State,
) -> Option<(usize, &'a Saved<FilterRules>)> {
    list.items()
        .iter()
        .enumerate()
        .find(|(_, item)| Some(key(item)) == state.selected)
}

impl ArchiveWorkspace {
    /// The saved filters that can be used, by name.
    pub(crate) fn saved_filter_values(&self) -> Vec<(String, FilterRules)> {
        self.saved_filters
            .items()
            .iter()
            .filter_map(|item| Some((escape_display(&item.name), item.value.clone().ok()?)))
            .collect()
    }

    pub(super) fn saved_filter_rows(&self, state: &State) -> Vec<Row> {
        let list = &self.saved_filters;
        let selected = selected(list, state);
        let usable = selected.is_some_and(|(_, item)| item.value.is_ok());
        vec![
            Row {
                keywords: &["rules", "pattern", "glob", "wildcard", "select", "exclude"],
                ..row(
                    LIST,
                    "Saved filters",
                    platform_case("Select by Filter")
                        + " uses them. A search in the archive window never changes one.",
                    Control::Table(Table {
                        columns: vec![column("Name", 35), column("Takes", 65)],
                        rows: list
                            .items()
                            .iter()
                            .map(|item| {
                                let takes = match &item.value {
                                    Ok(rules) => Editor::of(rules).summary(),
                                    Err(reason) => format!("Cannot be used: {reason}"),
                                };
                                TableRow {
                                    key: key(item),
                                    cells: vec![escape_display(&item.name), takes],
                                    enabled: item.value.is_ok(),
                                    ..TableRow::default()
                                }
                            })
                            .collect(),
                        selected: selected.map(|(at, _)| at),
                        buttons: vec![
                            table_button(NEW, "New…", true),
                            table_button(EDIT, "Edit…", usable),
                            table_button(DUPLICATE, "Duplicate", selected.is_some()),
                            table_button(REMOVE, "Remove", selected.is_some()),
                            table_button(COPY, "Copy as JSON", usable),
                        ],
                        empty: "You have no saved filter.".into(),
                        ..Table::default()
                    }),
                )
            },
            Row {
                enabled: selected.is_some(),
                keywords: &["rename"],
                ..row(
                    NAME,
                    "Filter name",
                    state.refused.as_ref().map_or_else(
                        || "Names the selected filter.".to_owned(),
                        |(_, error)| error.to_string(),
                    ),
                    Control::Text {
                        value: match (&state.refused, selected) {
                            (Some((name, _)), _) => name.clone(),
                            (None, Some((_, item))) => item.name.clone(),
                            _ => String::new(),
                        },
                        hint: String::new(),
                        live: false,
                    },
                )
            },
        ]
    }

    pub(super) fn rename_saved_filter(&mut self, name: &str, context: &egui::Context) {
        let mut list = self.saved_filters.clone();
        let Some(state) = &mut self.forms.settings else {
            return;
        };
        let state = &mut state.filters;
        let Some((_, item)) = selected(&list, state) else {
            return;
        };
        let id = item.id.clone();
        match list.rename(&id, name) {
            Ok(()) => {
                state.refused = None;
                self.keep_filter(list, &id, context);
            }
            Err(error) => state.refused = Some((name.to_owned(), error)),
        }
    }

    pub(super) fn press_saved_filter(&mut self, pressed: u16, context: &egui::Context) {
        if pressed == NEW {
            return self.open_filter_from_settings(FilterStart::New, context);
        }
        let mut list = self.saved_filters.clone();
        let Some(state) = &mut self.forms.settings else {
            return;
        };
        let state = &mut state.filters;
        let Some((at, item)) = selected(&list, state) else {
            return;
        };
        let item = item.clone();
        let id = item.id.clone();
        match pressed {
            EDIT => self.open_filter_from_settings(FilterStart::Saved(id), context),
            DUPLICATE => match list.duplicate(&id) {
                Ok(copy) => {
                    state.select(list.get(&copy).map(key));
                    self.keep_filter(list, &copy, context);
                }
                Err(error) => state.refused = Some((item.name, error)),
            },
            REMOVE => {
                list.remove(&id);
                let next = list.items().get(at).or(list.items().last());
                state.select(next.map(key));
                self.saved_filters = list;
                self.forget_unsaved_filter(&id);
                self.save_setting(Change::Filter(FilterChange::Remove(id)), context);
            }
            COPY => {
                if let Ok(rules) = &item.value {
                    context.copy_text(rules.to_json());
                    self.status =
                        "Copied the filter. afc reads it from a file after --filter.".into();
                }
            }
            _ => {}
        }
    }

    /// Where Settings holds the archive window it closes first, as for any
    /// other window it leads to.
    fn open_filter_from_settings(&mut self, start: FilterStart, context: &egui::Context) {
        let command = WorkspaceCommand::SelectByFilter(start);
        if self.forms.host == FormHost::Modeless {
            self.dispatch_command(command, context);
        } else {
            let command = MenuCommand::Workspace(command);
            self.close_form_for(FormWindow::Settings, command, context);
        }
    }
}
