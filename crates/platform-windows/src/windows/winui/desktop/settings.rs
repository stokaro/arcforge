//! Render shared settings as a page of the active NavigationView.
//! Only fixed templates are parsed as XAML. Paths, labels, user-entered
//! strings and option names are assigned directly to the controls.

use std::rc::Rc;
use std::sync::Arc;

use arcforge_form::{Control, Form, FormEvent, Row, Table};
use xaml_collections::IVector;
use xaml_core::{EventRevoker, IInspectable, Interface, Result};

use super::super::{Local, bindings::*, string};
use super::{Action, Input, part};

macro_rules! element {
    ($tag:literal) => {
        XamlReader::Load(concat!(
            "<",
            $tag,
            " xmlns=\"http://schemas.microsoft.com/winfx/2006/xaml/presentation\"/>"
        ))?
        .cast::<UIElement>()?
    };
}

#[derive(Default)]
pub(super) struct Settings {
    form: Option<Arc<Form>>,
    query: String,
    events: Vec<EventRevoker>,
    focus: Option<(u16, UIElement)>,
}

impl Settings {
    pub(super) fn listen(
        shell: &IFrameworkElement,
        input: &Rc<Input>,
        events: &mut Vec<EventRevoker>,
    ) -> Result<()> {
        let local = Local::new(Rc::clone(input));
        events.push(part::<IButtonBase>(shell, "Done")?.Click(move |_, _| {
            if let Some(input) = local.get() {
                input.send(Action::Settings(FormEvent::Closed));
            }
        })?);
        let local = Local::new(Rc::clone(input));
        let category = part::<ISelector>(shell, "Category")?;
        events.push(category.SelectionChanged(move |sender, _| {
            if let Some(input) = local.get()
                && !input.syncing.get()
                && let Some(index) = sender.as_ref().and_then(selected)
            {
                input.send(Action::Settings(FormEvent::Page(index)));
            }
        })?);
        Ok(())
    }

    pub(super) fn update(
        &mut self,
        shell: &IFrameworkElement,
        input: &Rc<Input>,
        form: Option<Arc<Form>>,
    ) -> Result<()> {
        let Some(form) = form else {
            if self.form.is_some() {
                self.events.clear();
                self.focus = None;
                part::<IPanel>(shell, "Choices")?.Children()?.Clear()?;
                part::<IAutoSuggestBox>(shell, "FindSetting")?.SetText("")?;
                self.form = None;
                self.query.clear();
            }
            return Ok(());
        };
        let find = part::<IAutoSuggestBox>(shell, "FindSetting")?;
        let initial = self.form.is_none();
        let change_page = self.form.as_ref().is_some_and(|old| old.page != form.page);
        if change_page {
            find.SetText("")?;
        }
        let query = find.Text()?;
        if self.query == query
            && self
                .form
                .as_ref()
                .is_some_and(|old| Arc::ptr_eq(old, &form))
        {
            return Ok(());
        }
        let category: ISelector = part(shell, "Category")?;
        if initial
            || self.form.as_ref().is_some_and(|old| {
                old.pages
                    .iter()
                    .map(|p| &p.title)
                    .ne(form.pages.iter().map(|p| &p.title))
            })
        {
            let items = category
                .cast::<IItemsControl>()?
                .Items()?
                .cast::<IVector<IInspectable>>()?;
            items.Clear()?;
            for page in &form.pages {
                items.Append(&string(&page.title)?)?;
            }
        }
        let current = if query.trim().is_empty() {
            form.page as i32
        } else {
            -1
        };
        if category.SelectedIndex()? != current {
            category.SetSelectedIndex(current)?;
        }
        let results;
        let page = if query.trim().is_empty() {
            form.pages.get(form.page)
        } else {
            results = form.results(&query);
            Some(&results)
        };
        let body = part::<IPanel>(shell, "Choices")?.Children()?;
        self.events.clear();
        self.focus = None;
        body.Clear()?;
        let restore = input.restore.take();
        if let Some(page) = page {
            if page.rows.is_empty() {
                label(&body, "No matching settings.", false)?;
            }
            for row in &page.rows {
                let panel = element!(
                    "StackPanel Spacing=\"6\" Padding=\"14,10\" CornerRadius=\"8\" Background=\"{ThemeResource CardBackgroundFillColorDefaultBrush}\""
                );
                let cells = panel.cast::<IPanel>()?.Children()?;
                let mut editor = Editor {
                    cells,
                    input,
                    events: &mut self.events,
                    key: row.key,
                    title: &row.label,
                    enabled: row.enabled,
                    focus: &mut self.focus,
                    restore,
                };
                editor.row(row)?;
                body.Append(&panel)?;
            }
        }
        self.form = Some(form);
        self.query = query;
        if initial {
            category
                .cast::<IUIElement>()?
                .Focus(FocusState::Programmatic)?;
        } else if let Some((_, control)) = &self.focus {
            let _ = control.Focus(FocusState::Programmatic);
        }
        Ok(())
    }
}

fn selected(sender: &IInspectable) -> Option<usize> {
    sender
        .cast::<ISelector>()
        .ok()?
        .SelectedIndex()
        .ok()?
        .try_into()
        .ok()
}

fn label(panel: &UIElementCollection, text: &str, heading: bool) -> Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    let block = if heading {
        element!("TextBlock TextWrapping=\"Wrap\" FontWeight=\"SemiBold\"")
    } else {
        element!(
            "TextBlock TextWrapping=\"Wrap\" Foreground=\"{ThemeResource TextFillColorSecondaryBrush}\""
        )
    };
    block.cast::<ITextBlock>()?.SetText(text)?;
    panel.Append(&block)
}

struct Editor<'a> {
    cells: UIElementCollection,
    input: &'a Rc<Input>,
    events: &'a mut Vec<EventRevoker>,
    key: u16,
    title: &'a str,
    enabled: bool,
    focus: &'a mut Option<(u16, UIElement)>,
    restore: Option<u16>,
}

impl Editor<'_> {
    fn row(&mut self, item: &Row) -> Result<()> {
        let row = self.key;
        label(&self.cells, &item.label, true)?;
        label(&self.cells, &item.detail, false)?;
        match &item.control {
            Control::Heading => Ok(()),
            Control::Toggle(on) | Control::Disclosure(on) => {
                self.switch(*on, true, move |on| FormEvent::Toggle { row, on })
            }
            Control::Choice { options, selected }
            | Control::Scale {
                stops: options,
                selected,
                ..
            } => self.choices(options, Some(*selected), false, move |option| {
                FormEvent::Choose { row, option }
            }),
            Control::Radio { options, selected } => {
                let titles = options
                    .iter()
                    .map(|option| option.title.clone())
                    .collect::<Vec<_>>();
                self.choices(&titles, *selected, false, move |option| FormEvent::Choose {
                    row,
                    option,
                })
            }
            Control::Button { title }
            | Control::Note {
                button: Some(title),
                ..
            } => self.button(title, true, FormEvent::Press { row }),
            Control::Text { value, hint, .. } => self.edit(value, hint, false),
            Control::Table(table) => self.table(table),
            // Password creation belongs only to the separate archive assistant.
            Control::Note { button: None, .. } | Control::NewPassword(_) => Ok(()),
        }
    }

    fn add(&mut self, element: &UIElement, enabled: bool, label: &str) -> Result<()> {
        element
            .cast::<IControl>()?
            .SetIsEnabled(self.enabled && enabled)?;
        if !label.is_empty() {
            AutomationProperties::SetName(&element.cast::<DependencyObject>()?, label)?;
        }
        if self.restore == Some(self.key) && self.focus.is_none() && enabled {
            *self.focus = Some((self.key, element.clone()));
        }
        self.cells.Append(element)
    }

    fn button(&mut self, title: &str, enabled: bool, event: FormEvent) -> Result<()> {
        let button = element!("Button");
        button
            .cast::<IContentControl>()?
            .SetContent(&string(title)?)?;
        let local = Local::new((Rc::clone(self.input), event));
        let key = self.key;
        self.events
            .push(button.cast::<IButtonBase>()?.Click(move |_, _| {
                if let Some((input, event)) = local.get() {
                    input.setting(key, event.clone());
                }
            })?);
        self.add(&button, enabled, title)
    }

    fn switch(
        &mut self,
        on: bool,
        enabled: bool,
        changed: impl Fn(bool) -> FormEvent + 'static,
    ) -> Result<()> {
        let toggle = element!("ToggleSwitch");
        let control = toggle.cast::<IToggleSwitch>()?;
        control.SetIsOn(on)?;
        let local = Local::new((Rc::clone(self.input), changed));
        let key = self.key;
        self.events.push(control.Toggled(move |sender, _| {
            if let Some((input, changed)) = local.get()
                && let Some(is_on) = sender
                    .as_ref()
                    .and_then(|v| v.cast::<IToggleSwitch>().ok()?.IsOn().ok())
                && is_on != on
            {
                input.setting(key, changed(is_on));
            }
        })?);
        self.add(&toggle, enabled, self.title)
    }

    fn choices(
        &mut self,
        labels: &[String],
        current: Option<usize>,
        list: bool,
        changed: impl Fn(usize) -> FormEvent + 'static,
    ) -> Result<()> {
        let control = if list {
            element!("ListView MaxHeight=\"230\" SelectionMode=\"Single\"")
        } else {
            element!("ComboBox HorizontalAlignment=\"Stretch\"")
        };
        let items = control
            .cast::<IItemsControl>()?
            .Items()?
            .cast::<IVector<IInspectable>>()?;
        for entry in labels {
            items.Append(&string(entry)?)?;
        }
        let picker = control.cast::<ISelector>()?;
        if let Some(index) = current.filter(|i| *i < labels.len()) {
            picker.SetSelectedIndex(index as i32)?;
        }
        let local = Local::new((Rc::clone(self.input), changed));
        let key = self.key;
        self.events.push(picker.SelectionChanged(move |sender, _| {
            if let Some((input, changed)) = local.get()
                && let Some(index) = sender.as_ref().and_then(selected)
                && Some(index) != current
            {
                input.setting(key, changed(index));
            }
        })?);
        self.add(&control, !labels.is_empty(), self.title)
    }

    fn edit(&mut self, value: &str, hint: &str, search: bool) -> Result<()> {
        let field = element!("TextBox");
        let text = field.cast::<ITextBox>()?;
        text.SetPlaceholderText(hint)?;
        text.SetText(value)?;
        let row = self.key;
        let local = Local::new((
            Rc::clone(self.input),
            text,
            std::cell::RefCell::new(value.to_owned()),
        ));
        let commit = Rc::new(move |restore: bool| {
            if let Some((input, text, last)) = local.get()
                && let Ok(value) = text.Text()
                && !input.syncing.get()
                && *last.borrow() != value
            {
                last.replace(value.clone());
                let event = if search {
                    FormEvent::Search { row, text: value }
                } else {
                    FormEvent::Edit { row, text: value }
                };
                if restore {
                    input.setting(row, event);
                } else {
                    input.send(Action::Settings(event));
                }
            }
        });
        let blur = Local::new(Rc::clone(&commit));
        self.events.push(field.LostFocus(move |_, _| {
            if let Some(save) = blur.get() {
                save(false);
            }
        })?);
        let enter = Local::new(commit);
        self.events.push(field.KeyDown(move |_, args| {
            if let Some(args) = args.as_ref()
                && args.Key() == Ok(VirtualKey::Enter)
                && let Some(save) = enter.get()
            {
                let _ = args.SetHandled(true);
                save(true);
            }
        })?);
        self.add(&field, true, if search { hint } else { self.title })
    }

    fn table(&mut self, table: &Table) -> Result<()> {
        let row = self.key;
        if let Some(search) = &table.search {
            self.edit(&search.text, &search.hint, true)?;
        }
        if !table.filters.is_empty() {
            self.choices(&table.filters, Some(table.filter), false, move |filter| {
                FormEvent::Filter { row, filter }
            })?;
        }
        if table.sortable {
            for (column, field) in table.columns.iter().enumerate() {
                let order = table.order_after_click(column);
                self.button(&field.title, true, FormEvent::Sort { row, order })?;
            }
        }
        let shown = table.matching(
            table
                .search
                .as_ref()
                .map_or("", |search| search.text.as_str()),
        );
        let current = shown.iter().position(|&i| Some(i) == table.selected);
        let selected = current.map(|at| &table.rows[shown[at]]);
        if shown.is_empty() {
            label(&self.cells, &table.empty, false)?;
        } else {
            let names: Vec<_> = shown
                .iter()
                .map(|&i| table.rows[i].cells.join("    "))
                .collect();
            let keys: Vec<_> = shown.iter().map(|&i| table.rows[i].key).collect();
            self.choices(&names, current, true, move |i| FormEvent::Select {
                row,
                item: keys.get(i).copied(),
            })?;
            if let Some(value) = selected {
                if table.shows_detail {
                    label(&self.cells, &value.detail, false)?;
                }
                if table.checkable {
                    let item = value.key;
                    self.switch(value.checked, value.enabled, move |on| FormEvent::Check {
                        row,
                        item,
                        on,
                    })?;
                }
            }
        }
        let item = selected.map(|value| value.key);
        for button in &table.buttons {
            self.button(
                &button.title,
                button.enabled,
                FormEvent::TableButton {
                    row,
                    button: button.key,
                    item,
                },
            )?;
        }
        Ok(())
    }
}

impl Input {
    fn setting(&self, key: u16, event: FormEvent) {
        if !self.syncing.get() {
            self.restore.set(Some(key));
            self.send(Action::Settings(event));
        }
    }
}
