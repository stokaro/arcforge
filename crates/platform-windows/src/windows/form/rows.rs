//! The rows of the page on screen as system controls.

use std::cell::RefCell;

use arcforge_form::{Column, Control as Value, Page, Row, Table, TableButton};
use windows_sys::Win32::UI::Controls::EM_SETCUEBANNER;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BS_AUTOCHECKBOX, BS_MULTILINE, CB_GETDROPPEDSTATE, CBS_DROPDOWNLIST, ES_AUTOHSCROLL, GA_ROOT,
    GetAncestor, WS_EX_CLIENTEDGE, WS_GROUP, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use super::controls::{BUTTON, Builder, COMBO, Control, EDIT, Ruler, STATIC};
use super::icon_previews::Previews;
use super::table::{TableControls, widest};
use super::{SS_EDITCONTROL, SS_NOPREFIX};
use crate::form_sync::Echo;
use crate::{MenuItem, menu_texts};

/// What cannot change without new controls.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct Shape {
    key: u16,
    kind: std::mem::Discriminant<Value>,
    has_label: bool,
    has_previews: bool,
    table: Option<TableShape>,
}

#[derive(Debug, Eq, PartialEq)]
struct TableShape {
    columns: Vec<Column>,
    sortable: bool,
    has_search: bool,
    has_filter: bool,
    checkable: bool,
    buttons: Vec<u16>,
    shows_detail: bool,
}

pub(super) fn shape(page: &Page, accept: Option<u16>) -> Vec<Shape> {
    page.rows
        .iter()
        .map(|row| Shape {
            key: row.key,
            kind: std::mem::discriminant(&row.control),
            has_label: !row.label.is_empty(),
            has_previews: row.icon_choices.is_some(),
            table: match &row.control {
                Value::Table(table) => Some(TableShape {
                    columns: table.columns.clone(),
                    sortable: table.sortable,
                    has_search: table.search.is_some(),
                    has_filter: !table.filters.is_empty(),
                    checkable: table.checkable,
                    buttons: shown_buttons(table, accept)
                        .map(|button| button.key)
                        .collect(),
                    shows_detail: table.shows_detail,
                }),
                _ => None,
            },
        })
        .collect()
}

/// The buttons under the list. The one that the window's default button
/// stands for is not there twice.
pub(super) fn shown_buttons(
    table: &Table,
    accept: Option<u16>,
) -> impl Iterator<Item = &TableButton> {
    table
        .buttons
        .iter()
        .filter(move |button| Some(button.key) != accept)
}

/// The texts of a row's controls, with the marks of their access keys.
#[derive(Default)]
pub(super) struct RowTexts {
    label: String,
    button: String,
    pub(super) buttons: Vec<String>,
}

/// Give each control of the page an access key, as Windows dialogs do.
pub(super) fn texts(page: &Page, accept: Option<u16>) -> Vec<RowTexts> {
    let mut items = Vec::new();
    for row in &page.rows {
        match &row.control {
            Value::Heading => {}
            Value::Button { title } => items.push(keyed(title)),
            Value::Table(table) => {
                items.push(keyed(title_and_count(&row.label).0));
                items.extend(shown_buttons(table, accept).map(|button| keyed(&button.title)));
            }
            _ => items.push(keyed(&row.label)),
        }
    }
    let mut marked = menu_texts(&items)
        .into_iter()
        .map(Option::unwrap_or_default);
    let mut next = || marked.next().unwrap_or_default();
    page.rows
        .iter()
        .map(|row| match &row.control {
            Value::Heading => RowTexts {
                label: row.label.clone(),
                ..RowTexts::default()
            },
            Value::Button { .. } => RowTexts {
                label: row.label.replace('&', "&&"),
                button: next(),
                ..RowTexts::default()
            },
            Value::Table(table) => RowTexts {
                label: next() + &title_and_count(&row.label).1.replace('&', "&&"),
                buttons: shown_buttons(table, accept).map(|_| next()).collect(),
                ..RowTexts::default()
            },
            _ => RowTexts {
                label: next(),
                ..RowTexts::default()
            },
        })
        .collect()
}

/// A list's label without its count, as in "Affected entries: 8 files", and
/// the rest. The count changes while the user works, so the access key must
/// not be in it.
fn title_and_count(label: &str) -> (&str, &str) {
    label.split_at(label.find(": ").unwrap_or(label.len()))
}

fn keyed(title: &str) -> MenuItem {
    MenuItem::Item {
        title: title.into(),
        shortcut: None,
        enabled: true,
        checked: false,
        radio: false,
        default: false,
        icon: None,
        access_key: None,
    }
}

pub(super) struct RowControls {
    pub(super) key: u16,
    /// The label or heading. A check box and a button carry their own text.
    pub(super) label: Control,
    /// The control that the row is about; none for a heading.
    pub(super) control: Control,
    /// The line of explanation. It is hidden while the row has none, as it
    /// may come while the user types in another row.
    pub(super) detail: Control,
    pub(super) kind: Kind,
}

pub(super) enum Kind {
    Heading,
    Toggle(RefCell<Echo<bool>>),
    Choice {
        options: RefCell<Vec<String>>,
        selected: RefCell<Echo<usize>>,
        previews: Option<Box<Previews>>,
    },
    Button,
    /// The text that the workspace knows. The field holds another one while
    /// the user types.
    Text(RefCell<String>),
    Table(Box<TableControls>),
}

impl RowControls {
    /// Make the controls of `row`, without its values. `frame` gets the
    /// filter of a table that fills the window.
    pub(super) fn build(
        pane: &mut Builder,
        frame: Option<&mut Builder>,
        row: &Row,
        texts: &RowTexts,
        accept: Option<u16>,
    ) -> Self {
        let table_window = frame.is_some();
        let field = WS_VISIBLE | WS_TABSTOP | WS_GROUP;
        let mut label = Control::NONE;
        let mut control = Control::NONE;
        // Every label stands before its control, which is how a screen reader
        // finds the control's name. An empty one keeps the text before it
        // from becoming that name.
        let mut add_label = |pane: &mut Builder, style: u32| {
            let shown = !row.label.is_empty() && !table_window;
            let visible = if shown { WS_VISIBLE } else { 0 };
            label = pane.add(STATIC, &texts.label, visible | WS_GROUP | style, 0);
        };
        let kind = match &row.control {
            Value::Heading => {
                add_label(pane, SS_NOPREFIX | SS_EDITCONTROL);
                Kind::Heading
            }
            Value::Toggle(on) => {
                let style = field | (BS_AUTOCHECKBOX | BS_MULTILINE) as u32;
                control = pane.add(BUTTON, &texts.label, style, 0);
                Kind::Toggle(RefCell::new(Echo::new(*on)))
            }
            Value::Choice { selected, .. } => {
                add_label(pane, SS_EDITCONTROL);
                let style = field | WS_VSCROLL | CBS_DROPDOWNLIST as u32;
                control = pane.add(COMBO, "", style, 0);
                Kind::Choice {
                    options: RefCell::default(),
                    selected: RefCell::new(Echo::new(*selected)),
                    previews: row.icon_choices.map(|_| Box::new(Previews::build(pane))),
                }
            }
            Value::Button { .. } => {
                if !row.label.is_empty() {
                    add_label(pane, SS_EDITCONTROL);
                }
                let style = field | BS_MULTILINE as u32;
                control = pane.add(BUTTON, &texts.button, style, 0);
                Kind::Button
            }
            Value::Text { value, hint, .. } => {
                add_label(pane, SS_EDITCONTROL);
                let style = field | ES_AUTOHSCROLL as u32;
                control = pane.add(EDIT, value, style, WS_EX_CLIENTEDGE);
                control.send_text(EM_SETCUEBANNER, 1, hint);
                Kind::Text(RefCell::new(value.clone()))
            }
            Value::Table(table) => {
                add_label(pane, SS_EDITCONTROL);
                let table = TableControls::build(pane, frame, table, &row.label, texts, accept);
                control = table.list;
                Kind::Table(Box::new(table))
            }
        };
        let mut detail = Control::NONE;
        if !matches!(kind, Kind::Heading) {
            let shown = if row.detail.is_empty() { 0 } else { WS_VISIBLE };
            let style = shown | WS_GROUP | SS_NOPREFIX | SS_EDITCONTROL;
            detail = pane.add(STATIC, &row.detail, style, 0);
        }
        Self {
            key: row.key,
            label,
            control,
            detail,
            kind,
        }
    }

    /// Show the values of `row`, which has the shape these controls were made
    /// for. `answered` is false for a form that is older than a text the user
    /// typed. True when a text changed, which may move the controls.
    pub(super) fn sync(
        &self,
        row: &Row,
        texts: &RowTexts,
        query: &str,
        accept: Option<u16>,
        answered: bool,
        ruler: &Ruler,
    ) -> bool {
        let mut moves = false;
        if self.label.exists() {
            moves |= self.label.set_text(&texts.label);
            enable(self.label, row.enabled, Control::NONE);
        }
        if self.detail.exists() && self.detail.set_text(&row.detail) {
            self.detail.show(!row.detail.is_empty());
            moves = true;
        }
        match (&self.kind, &row.control) {
            (Kind::Toggle(echo), Value::Toggle(on)) => {
                moves |= self.control.set_text(&texts.label);
                echo.borrow_mut().receive(*on);
                self.control.set_checked(*echo.borrow().latest());
            }
            (
                Kind::Choice {
                    options,
                    selected,
                    previews,
                },
                Value::Choice {
                    options: new,
                    selected: at,
                },
            ) => {
                let changed = *options.borrow() != *new;
                selected.borrow_mut().receive(*at);
                if changed {
                    // A choice among the old options means nothing now.
                    selected.replace(Echo::new(*at));
                    options.replace(new.clone());
                    self.control.set_options(new, widest(ruler, new));
                    moves = true;
                }
                // An open list keeps the entry under the pointer. It shows
                // the value again when it closes.
                if changed || self.control.send(CB_GETDROPPEDSTATE, 0, 0) == 0 {
                    self.control.choose(*selected.borrow().latest());
                }
                if let Some(samples) = previews {
                    moves |= samples.sync(self.control, row.icon_choices.unwrap_or_default());
                }
            }
            (Kind::Button, Value::Button { .. }) => {
                moves |= self.control.set_text(&texts.button);
            }
            (Kind::Text(known), Value::Text { value, hint, .. }) => {
                if answered {
                    let unfinished =
                        self.control.has_focus() && self.control.text() != *known.borrow();
                    known.replace(value.clone());
                    if !unfinished && self.control.set_text(value) && self.control.has_focus() {
                        self.control.select([u32::MAX; 2]);
                    }
                }
                self.control.send_text(EM_SETCUEBANNER, 1, hint);
            }
            (Kind::Table(controls), Value::Table(table)) => {
                controls.sync_search(table, row.enabled, answered);
                moves |= controls.sync(table, texts, query, row.enabled, accept, ruler);
            }
            _ => {}
        }
        if !matches!(self.kind, Kind::Heading | Kind::Table(_)) {
            enable(self.control, row.enabled, Control::NONE);
        }
        moves
    }

    /// What the workspace knows of the text in `part`, when the user can type
    /// there.
    pub(super) fn typed(&self, part: Part) -> Option<&RefCell<String>> {
        match &self.kind {
            Kind::Text(known) => Some(known),
            Kind::Table(table) if part == Part::Search && table.search.exists() => {
                Some(&table.searched)
            }
            _ => None,
        }
    }

    /// The controls that can have the keyboard focus, in Tab order.
    pub(super) fn parts(&self) -> Vec<(Part, Control)> {
        let mut parts = Vec::new();
        if let Kind::Table(table) = &self.kind {
            parts.push((Part::Search, table.search));
            parts.push((Part::Filter, table.filter));
            parts.push((Part::Titles, table.titles()));
            parts.push((Part::Main, table.list));
            parts.push((Part::Detail, table.detail));
            let buttons = table.buttons.iter();
            parts.extend(buttons.map(|&(key, control)| (Part::Button(key), control)));
        } else {
            parts.push((Part::Main, self.control));
        }
        parts.retain(|(_, control)| control.exists());
        parts
    }
}

/// Names a control of a row beyond the life of its window.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Part {
    Main,
    /// The table's own search field.
    Search,
    Filter,
    /// The column titles of a list that they sort.
    Titles,
    Detail,
    /// A button of a table, by its key.
    Button(u16),
}

/// Turn a control on or off. The focus of a control that is turned off goes
/// to `next`, or to the dialog when there is no better place.
pub(super) fn enable(control: Control, enabled: bool, next: Control) {
    if control.exists() && control.is_enabled() != enabled {
        // SAFETY: Both controls belong to this thread's dialog. A missing
        // `next` counts as turned off.
        unsafe {
            let dialog = GetAncestor(control.0, GA_ROOT);
            super::super::dialog_focus::enable(dialog, control.0, enabled, next.0);
        }
    }
}
