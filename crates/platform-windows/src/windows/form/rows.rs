//! The rows of the page on screen as system controls.

use std::cell::RefCell;
use std::ptr::null_mut;

use arcforge_form::{Assistant, Column, Control as Value, Page, Row, Table, TableButton};
use windows_sys::Win32::UI::Controls::{
    BST_CHECKED, BST_UNCHECKED, CB_SETCUEBANNER, EM_SETCUEBANNER, LIM_SMALL, LoadIconMetric,
    TBM_SETPOS, TBM_SETRANGEMAX, TBS_AUTOTICKS, TBS_HORZ,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_SETCHECK, BS_AUTOCHECKBOX, BS_AUTORADIOBUTTON, BS_MULTILINE, BS_PUSHLIKE,
    CB_GETDROPPEDSTATE, CBS_DROPDOWNLIST, DestroyIcon, ES_AUTOHSCROLL, GA_ROOT, GetAncestor, HICON,
    IDI_INFORMATION, IDI_WARNING, STM_SETICON, WM_USER, WS_EX_CLIENTEDGE, WS_GROUP, WS_TABSTOP,
    WS_VISIBLE, WS_VSCROLL,
};

use super::controls::{BUTTON, Builder, COMBO, Control, EDIT, Ruler, SLIDER, STATIC};
use super::icon_previews::Previews;
use super::password::PasswordControls;
use super::table::{TableControls, widest};
use super::{SS_CENTERIMAGE, SS_EDITCONTROL, SS_NOPREFIX, SS_RIGHT};
use crate::form_sync::Echo;
use crate::{MenuItem, menu_texts};

/// What cannot change without new controls.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct Shape {
    key: u16,
    kind: std::mem::Discriminant<Value>,
    has_label: bool,
    has_previews: bool,
    /// The radio buttons, or whether a note has a button and warns.
    parts: usize,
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
            parts: match &row.control {
                Value::Radio { options, .. } => options.len(),
                Value::Note { warning, button } => {
                    usize::from(*warning) * 2 + usize::from(button.is_some())
                }
                _ => 0,
            },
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

fn around(assistant: &Assistant, detail: Option<&str>) -> [MenuItem; 3] {
    [
        detail.unwrap_or(&assistant.back),
        &assistant.forward,
        &assistant.finish,
    ]
    .map(keyed)
}

/// Back, Next and Create with their access keys. They have them before the
/// page, so they are the same on every page.
pub(super) fn button_texts(assistant: &Assistant, detail: Option<&str>) -> [String; 3] {
    let mut texts = menu_texts(&around(assistant, detail)).into_iter();
    std::array::from_fn(|_| texts.next().flatten().unwrap_or_default())
}

/// Give each control of the page an access key, as Windows dialogs do.
pub(super) fn texts(
    page: &Page,
    accept: Option<u16>,
    assistant: Option<&Assistant>,
    detail: Option<&str>,
) -> Vec<RowTexts> {
    let mut items: Vec<_> = assistant
        .into_iter()
        .flat_map(|it| around(it, detail))
        .collect();
    let taken = items.len();
    for row in &page.rows {
        match &row.control {
            Value::Heading | Value::Note { button: None, .. } => {}
            Value::Button { title }
            | Value::Note {
                button: Some(title),
                ..
            } => items.push(keyed(title)),
            Value::Radio { options, .. } => {
                items.extend(options.iter().map(|option| keyed(&option.title)));
            }
            Value::NewPassword(form) => {
                let names = [&form.field, &form.repeat, &form.reveal, &form.suggest];
                items.extend(names.into_iter().map(|name| keyed(name)));
            }
            Value::Table(table) => {
                items.push(keyed(title_and_count(&row.label).0));
                items.extend(shown_buttons(table, accept).map(|button| keyed(&button.title)));
            }
            _ => items.push(keyed(&row.label)),
        }
    }
    let mut marked = menu_texts(&items)
        .into_iter()
        .skip(taken)
        .map(Option::unwrap_or_default);
    let mut next = || marked.next().unwrap_or_default();
    page.rows
        .iter()
        .map(|row| match &row.control {
            Value::Heading | Value::Note { button: None, .. } => RowTexts {
                label: row.label.clone(),
                ..RowTexts::default()
            },
            Value::Note { .. } => RowTexts {
                label: row.label.clone(),
                button: next(),
                ..RowTexts::default()
            },
            Value::Radio { options, .. } => RowTexts {
                buttons: options.iter().map(|_| next()).collect(),
                ..RowTexts::default()
            },
            Value::NewPassword(_) => RowTexts {
                label: row.label.clone(),
                buttons: (0..4).map(|_| next()).collect(),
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
    /// The radio buttons with the line under each.
    Radio {
        options: Vec<(Control, Control)>,
        selected: RefCell<Echo<Option<usize>>>,
    },
    /// The name of the stop beside the label, and what the ends mean. The
    /// slider is the row's control.
    Scale {
        value: Control,
        ends: [Control; 2],
        stops: RefCell<Vec<String>>,
        selected: RefCell<Echo<usize>>,
    },
    /// A button that stays down while the rows after it are shown.
    Disclosure(RefCell<Echo<bool>>),
    /// The row's label is the text. The way out is the row's control.
    Note {
        symbol: Option<Symbol>,
    },
    Password(Box<PasswordControls>),
}

/// The small picture before a note, from the system.
pub(super) struct Symbol {
    pub(super) view: Control,
    icon: HICON,
}

impl Symbol {
    fn build(pane: &mut Builder, warning: bool) -> Option<Self> {
        let name = if warning {
            IDI_WARNING
        } else {
            IDI_INFORMATION
        };
        let mut icon: HICON = null_mut();
        // SAFETY: Names an icon of the system and receives a handle that
        // this value owns.
        if unsafe { LoadIconMetric(null_mut(), name, LIM_SMALL, &raw mut icon) } < 0 {
            return None;
        }
        let style = WS_VISIBLE | WS_GROUP | SS_ICON | SS_CENTERIMAGE;
        let view = pane.add(STATIC, "", style, 0);
        view.send(STM_SETICON, icon as usize, 0);
        Some(Self { view, icon })
    }
}

impl Drop for Symbol {
    fn drop(&mut self) {
        // SAFETY: The label that showed the icon is gone or goes with it.
        unsafe { DestroyIcon(self.icon) };
    }
}

const SS_ICON: u32 = 3;
/// The first message of a slider, from commctrl.h.
const TBM_GETPOS: u32 = WM_USER;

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
            Value::Radio { options, selected } => {
                let first = field | (BS_AUTORADIOBUTTON | BS_MULTILINE) as u32;
                let options = options
                    .iter()
                    .enumerate()
                    .map(|(at, option)| {
                        // One group, which Tab enters once and the arrow keys
                        // move in.
                        let style = if at == 0 {
                            first
                        } else {
                            first & !(WS_GROUP | WS_TABSTOP)
                        };
                        let title = texts.buttons.get(at).map_or("", String::as_str);
                        let button = pane.add(BUTTON, title, style, 0);
                        let style = WS_VISIBLE | SS_NOPREFIX | SS_EDITCONTROL;
                        (button, pane.add(STATIC, &option.detail, style, 0))
                    })
                    .collect();
                Kind::Radio {
                    options,
                    selected: RefCell::new(Echo::new(*selected)),
                }
            }
            Value::Scale { selected, .. } => {
                add_label(pane, SS_EDITCONTROL);
                control = pane.add(SLIDER, "", field | TBS_HORZ | TBS_AUTOTICKS, 0);
                let small = WS_VISIBLE | WS_GROUP | SS_NOPREFIX;
                Kind::Scale {
                    value: pane.add(STATIC, "", small | SS_RIGHT, 0),
                    ends: [
                        pane.add(STATIC, "", small, 0),
                        pane.add(STATIC, "", small | SS_RIGHT, 0),
                    ],
                    stops: RefCell::default(),
                    selected: RefCell::new(Echo::new(*selected)),
                }
            }
            Value::Disclosure(open) => {
                let style = field | (BS_AUTOCHECKBOX | BS_PUSHLIKE) as u32;
                control = pane.add(BUTTON, &texts.label, style, 0);
                Kind::Disclosure(RefCell::new(Echo::new(*open)))
            }
            Value::Note { warning, button } => {
                let shows = *warning || button.is_some();
                let symbol = shows.then(|| Symbol::build(pane, *warning)).flatten();
                add_label(pane, SS_NOPREFIX | SS_EDITCONTROL);
                if button.is_some() {
                    let style = field | BS_MULTILINE as u32;
                    control = pane.add(BUTTON, &texts.button, style, 0);
                }
                Kind::Note { symbol }
            }
            Value::NewPassword(form) => {
                let password = PasswordControls::build(pane, form, &texts.buttons);
                control = password.fields[0];
                Kind::Password(Box::new(password))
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
                    // A picker with only a browse action starts without a
                    // selection. Keep the action visible and selectable.
                    let cue = match new.as_slice() {
                        [only] if *at == usize::MAX => only.as_str(),
                        _ => "",
                    };
                    self.control.send_text(CB_SETCUEBANNER, 0, cue);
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
            (
                Kind::Radio { options, selected },
                Value::Radio {
                    options: new,
                    selected: at,
                },
            ) => {
                selected.borrow_mut().receive(*at);
                let chosen = *selected.borrow().latest();
                for (index, ((button, detail), option)) in options.iter().zip(new).enumerate() {
                    let title = texts.buttons.get(index).map_or("", String::as_str);
                    moves |= button.set_text(title);
                    moves |= detail.set_text(&option.detail);
                    let on = if chosen == Some(index) {
                        BST_CHECKED
                    } else {
                        BST_UNCHECKED
                    };
                    button.send(BM_SETCHECK, on as usize, 0);
                    let enabled = row.enabled && option.enabled;
                    enable(*button, enabled, Control::NONE);
                    enable(*detail, enabled, Control::NONE);
                }
            }
            (
                Kind::Scale {
                    value,
                    ends,
                    stops,
                    selected,
                },
                Value::Scale {
                    stops: new,
                    selected: at,
                    ends: names,
                },
            ) => {
                selected.borrow_mut().receive(*at);
                if *stops.borrow() != *new {
                    selected.replace(Echo::new(*at));
                    stops.replace(new.clone());
                    let last = isize::try_from(new.len().saturating_sub(1)).unwrap_or(0);
                    self.control.send(TBM_SETRANGEMAX, 1, last);
                    moves = true;
                }
                let latest = *selected.borrow().latest();
                if self.position() != Some(latest) {
                    let to = isize::try_from(latest).unwrap_or(0);
                    self.control.send(TBM_SETPOS, 1, to);
                }
                moves |= value.set_text(new.get(latest).map_or("", String::as_str));
                for (end, name) in ends.iter().zip(names) {
                    moves |= end.set_text(name);
                }
            }
            (Kind::Disclosure(echo), Value::Disclosure(open)) => {
                moves |= self.control.set_text(&texts.label);
                echo.borrow_mut().receive(*open);
                self.control.set_checked(*echo.borrow().latest());
            }
            (Kind::Note { .. }, Value::Note { .. }) => {
                if self.control.exists() {
                    moves |= self.control.set_text(&texts.button);
                }
            }
            (Kind::Password(password), Value::NewPassword(form)) => {
                password.sync(form, row.enabled);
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
    /// The control where the keyboard starts in this row. A group of radio
    /// buttons without a choice has none, because the focus would choose.
    pub(super) fn first_field(&self) -> Option<Control> {
        let control = match &self.kind {
            Kind::Radio { options, selected } => {
                let at = (*selected.borrow().latest())?;
                options.get(at)?.0
            }
            Kind::Password(password) => password.fields[0],
            // The way out is not where the user starts.
            Kind::Note { .. } => return None,
            _ => self.control,
        };
        (control.exists() && control.is_enabled()).then_some(control)
    }

    /// The stop that a slider is on.
    pub(super) fn position(&self) -> Option<usize> {
        usize::try_from(self.control.send(TBM_GETPOS, 0, 0)).ok()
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
        } else if let Kind::Radio { options, .. } = &self.kind {
            let options = options.iter().enumerate();
            parts.extend(options.map(|(at, (button, _))| (Part::Option(at), *button)));
        } else if let Kind::Password(password) = &self.kind {
            parts.push((Part::Main, password.fields[0]));
            parts.push((Part::Repeat, password.fields[1]));
            parts.push((Part::Reveal, password.reveal));
            parts.push((Part::Suggest, password.suggest));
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
    /// A radio button, by its position.
    Option(usize),
    /// The second password field, and what belongs to both.
    Repeat,
    Reveal,
    Suggest,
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
