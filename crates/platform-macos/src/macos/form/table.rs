//! A table of a form: its list, the filter and the search field over it,
//! and the selected row's text and the buttons under it.
//!
//! A click on a column title sorts the rows. AppKit keeps the order as sort
//! descriptors, draws its mark and tells VoiceOver. `arcforge_form` compares
//! the rows.

use std::cell::{Cell, RefCell};

use arcforge_form::{Accept, Column, Control, FormEvent, Order, Row, Table, TableRow};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadOnly, Message, sel};
use objc2_app_kit::{
    NSAccessibility, NSButton, NSColor, NSControlStateValueOff, NSControlStateValueOn,
    NSScrollView, NSSearchField, NSTableCellView, NSTableColumn,
    NSTableViewColumnAutoresizingStyle, NSTableViewStyle, NSTextAlignment, NSTextField, NSTextView,
    NSView,
};
use objc2_foundation::{
    NSArray, NSIndexSet, NSMutableIndexSet, NSPoint, NSRange, NSRect, NSSortDescriptor,
};

use super::host::FormHost;
use super::page::{INSET, Labels, place, text_size};
use super::parts::{
    Filter, FormTable, ROW_HEIGHT, apply_filter, bordered, detail_view, lay_out_text, new_cell,
    new_filter, text_cell, whole_lines,
};
use super::{rect, select_row, tag_of, text};

const GAP: f64 = 10.0;
/// The widest search field beside the filters, and the least one. A narrower
/// page gives it a line of its own.
const SEARCH_WIDTH: f64 = 220.0;
const SEARCH_LEAST: f64 = 120.0;
/// The column of the check boxes.
const CHECK: &str = "check";
const CHECK_WIDTH: f64 = 20.0;
/// The selected row's text: its share of the space, and its limits.
const DETAIL_SHARE: f64 = 0.34;
const DETAIL_LEAST: f64 = 60.0;
const DETAIL_MOST: f64 = 220.0;

/// The views of one table and what they show.
pub(super) struct TablePane {
    pub(super) key: u16,
    caption: Labels,
    filter: Option<Filter>,
    /// The window's search field, in a window that is this table.
    search: Option<Retained<NSSearchField>>,
    /// The table's own search field, on a page.
    own_search: Option<OwnSearch>,
    scroll: Retained<NSScrollView>,
    pub(super) table: Retained<FormTable>,
    columns: Vec<Column>,
    checkable: bool,
    sortable: bool,
    /// The order of the rows on screen.
    order: Cell<Option<Order>>,
    /// Whether the list has few rows.
    pub(super) short: bool,
    empty: Retained<NSTextField>,
    detail: Option<(Retained<NSScrollView>, Retained<NSTextView>)>,
    buttons: Vec<(u16, Retained<NSButton>)>,
    /// The default button and the table button it stands for.
    accept: Option<(u16, Retained<NSButton>)>,
    /// The rows on screen, in their order.
    rows: RefCell<Vec<TableRow>>,
    /// The key of the selected row, as the workspace knows it.
    selected: Cell<Option<u32>>,
    /// The key of the row whose text is under the list.
    described: Cell<Option<u32>>,
    /// The width the columns were last fitted to.
    fitted: Cell<f64>,
}

/// The search field of a table on a page.
struct OwnSearch {
    field: Retained<NSSearchField>,
    /// The text that the workspace knows, or has been told.
    told: RefCell<String>,
}

/// How the caption, the filters and the table's own search field are laid
/// out on a page.
struct Over {
    /// The filters are under the caption, not beside it.
    stacked: bool,
    /// The search field is over the filters, not beside them.
    apart: bool,
    /// The width of the caption.
    width: f64,
    /// The height of the caption.
    caption: f64,
    height: f64,
}

/// The table of `row`.
pub(super) fn of(row: &Row) -> Option<&Table> {
    match &row.control {
        Control::Table(table) => Some(table),
        _ => None,
    }
}

/// The active filter of the table in `row`.
pub(super) fn filter(row: &Row) -> Option<usize> {
    of(row).map(|table| table.filter)
}

/// Whether two rows with the same key have the same cells.
fn looks_like(old: &TableRow, new: &TableRow) -> bool {
    old.cells == new.cells && old.checked == new.checked && old.enabled == new.enabled
}

/// A table button's tag names the table's row and the button.
fn button_tag(row: u16, button: u16) -> isize {
    (tag_of(row) << 16) | tag_of(button)
}

pub(super) fn button_keys(tag: isize) -> (u16, u16) {
    ((tag >> 16) as u16, tag as u16)
}

impl TablePane {
    pub(super) fn new(
        host: &FormHost,
        row: &Row,
        table: &Table,
        accept: Option<&Accept>,
        search: Option<&NSSearchField>,
    ) -> Self {
        let mtm = host.mtm();
        let tag = tag_of(row.key);
        let name = format!("row.{}", row.key);
        let caption = Labels::new(mtm);
        caption.make_heading();

        let list = FormTable::new(host, rect(0.0, 0.0, 400.0, 200.0));
        list.setTag(tag);
        list.setAccessibilityIdentifier(Some(&text(&name)));
        list.setStyle(NSTableViewStyle::FullWidth);
        list.setRowHeight(ROW_HEIGHT);
        list.setAllowsMultipleSelection(false);
        list.setAllowsColumnReordering(false);
        list.setUsesAlternatingRowBackgroundColors(true);
        list.setColumnAutoresizingStyle(NSTableViewColumnAutoresizingStyle::NoColumnAutoresizing);
        if table.checkable {
            let column = NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &text(CHECK));
            column.setTitle(&text(""));
            column.setWidth(CHECK_WIDTH);
            column.setMinWidth(CHECK_WIDTH);
            column.setMaxWidth(CHECK_WIDTH);
            list.addTableColumn(&column);
        }
        for (index, column) in table.columns.iter().enumerate() {
            let shown = NSTableColumn::initWithIdentifier(
                NSTableColumn::alloc(mtm),
                &text(&index.to_string()),
            );
            shown.setTitle(&text(&column.title));
            shown.setMinWidth(40.0);
            if table.sortable {
                shown.setSortDescriptorPrototype(Some(&descriptor(Order {
                    column: index,
                    descending: false,
                })));
            }
            list.addTableColumn(&shown);
        }
        if table.columns.iter().all(|column| column.title.is_empty()) {
            list.setHeaderView(None);
        }
        // SAFETY: The host implements both protocols for this table and
        // outlives the window's use of it; AppKit holds it weakly. The
        // double action takes the table as its NSControl sender.
        unsafe {
            list.setDataSource(Some(ProtocolObject::from_ref(host)));
            list.setDelegate(Some(ProtocolObject::from_ref(host)));
            list.setTarget(Some(host));
            list.setDoubleAction(Some(sel!(formAccept:)));
        }
        let scroll = bordered(mtm, &list);

        let empty = NSTextField::wrappingLabelWithString(&text(""), mtm);
        empty.setSelectable(false);
        empty.setAlignment(NSTextAlignment::Center);
        empty.setTextColor(Some(&NSColor::secondaryLabelColor()));

        let detail = table.shows_detail.then(|| {
            let (scroll, view) = detail_view(mtm);
            view.setAccessibilityLabel(Some(&text("Details")));
            view.setAccessibilityIdentifier(Some(&text(&format!("{name}.detail"))));
            (scroll, view)
        });

        let filter = (!table.filters.is_empty()).then(|| {
            let filter = new_filter(mtm, &table.filters);
            let view = filter.view();
            view.setTag(tag);
            view.setAccessibilityLabel(Some(&text("Filter")));
            view.setAccessibilityIdentifier(Some(&text(&format!("{name}.filter"))));
            // SAFETY: The host outlives the window's use of the control,
            // which holds it weakly. The action takes an NSControl sender.
            unsafe {
                view.setTarget(Some(host));
                view.setAction(Some(sel!(formFilter:)));
            }
            filter
        });

        let own_search = table.search.as_ref().map(|search| {
            let field = host.search_field(&format!("{name}.search"));
            field.setTag(tag);
            field.setStringValue(&text(&search.text));
            OwnSearch {
                field,
                told: RefCell::new(search.text.clone()),
            }
        });

        let accept = accept.filter(|accept| {
            table
                .buttons
                .iter()
                .any(|button| button.key == accept.button)
        });
        // SAFETY: As for the filter. The sender is the button itself.
        let buttons = table
            .buttons
            .iter()
            .filter(|button| accept.is_none_or(|accept| accept.button != button.key))
            .map(|button| {
                let view = unsafe {
                    NSButton::buttonWithTitle_target_action(
                        &text(&button.title),
                        Some(host),
                        Some(sel!(formTableButton:)),
                        mtm,
                    )
                };
                view.setTag(button_tag(row.key, button.key));
                let name = format!("{name}.button.{}", button.key);
                view.setAccessibilityIdentifier(Some(&text(&name)));
                (button.key, view)
            })
            .collect();
        let accept = accept.map(|accept| {
            // SAFETY: As above.
            let view = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &text(&accept.title),
                    Some(host),
                    Some(sel!(formAccept:)),
                    mtm,
                )
            };
            view.setTag(tag);
            view.setKeyEquivalent(&text("\r"));
            view.setAccessibilityIdentifier(Some(&text("accept")));
            (accept.button, view)
        });

        Self {
            key: row.key,
            caption,
            filter,
            search: search.map(Message::retain),
            own_search,
            scroll,
            table: list,
            columns: table.columns.clone(),
            checkable: table.checkable,
            sortable: table.sortable,
            order: Cell::new(None),
            short: table.short,
            empty,
            detail,
            buttons,
            accept,
            rows: RefCell::new(Vec::new()),
            selected: Cell::new(None),
            described: Cell::new(None),
            fitted: Cell::new(0.0),
        }
    }

    /// Whether this pane can show `row` with other values in it.
    pub(super) fn fits(&self, row: &Row) -> bool {
        let Some(table) = of(row) else {
            return false;
        };
        let buttons = table.buttons.iter().map(|button| button.key);
        let accept = self.accept.as_ref().map(|(key, _)| *key);
        self.key == row.key
            && self.columns == table.columns
            && self.checkable == table.checkable
            && self.sortable == table.sortable
            && self.own_search.is_some() == table.search.is_some()
            && self.short == table.short
            && self.detail.is_some() == table.shows_detail
            && self.filter_count() == table.filters.len()
            && buttons
                .filter(|key| Some(*key) != accept)
                .eq(self.buttons.iter().map(|(key, _)| *key))
            && accept.is_none_or(|key| table.buttons.iter().any(|button| button.key == key))
    }

    fn filter_count(&self) -> usize {
        let count = match &self.filter {
            Some(Filter::Segments(view)) => view.segmentCount(),
            Some(Filter::PopUp(view)) => view.numberOfItems(),
            None => 0,
        };
        usize::try_from(count).unwrap_or(0)
    }

    /// Put the values of `row` in the views. `query` is the text in the
    /// window's search field, and `answered` is false for a form that is
    /// older than a text the user typed. True when a view now needs another
    /// size.
    pub(super) fn apply(&self, row: &Row, named: bool, query: &str, answered: bool) -> bool {
        let Some(table) = of(row) else {
            return false;
        };
        let title = if named { row.label.as_str() } else { "" };
        let mut moved = self.caption.set(title, &row.detail);
        self.table.setAccessibilityLabel(Some(&text(&row.label)));
        if self.table.isEnabled() != row.enabled {
            self.table.setEnabled(row.enabled);
        }
        if let Some(filter) = &self.filter {
            moved |= apply_filter(filter, &table.filters, table.filter);
            filter.view().setEnabled(row.enabled);
        }
        for (key, view) in &self.buttons {
            if let Some(button) = table.buttons.iter().find(|button| button.key == *key) {
                if view.title().to_string() != button.title {
                    view.setTitle(&text(&button.title));
                    moved = true;
                }
                view.setEnabled(row.enabled && button.enabled);
            }
        }
        self.show_search(row, table, answered);
        self.show_order(table);
        let own = self.own_query();
        let query = own.as_deref().unwrap_or(query);
        self.show_rows(table, query, table.selection().map(|row| row.key));
        self.update_accept(row);
        moved
    }

    /// The hint and the text of the table's own search field. A text that
    /// the form does not know yet stays.
    fn show_search(&self, row: &Row, table: &Table, answered: bool) {
        let (Some(own), Some(search)) = (&self.own_search, &table.search) else {
            return;
        };
        let field = &own.field;
        if field
            .placeholderString()
            .is_none_or(|hint| hint.to_string() != search.hint)
        {
            let hint = text(&search.hint);
            field.setPlaceholderString(Some(&hint));
            field.setAccessibilityLabel(Some(&hint));
        }
        field.setEnabled(row.enabled);
        if answered && *own.told.borrow() != search.text {
            field.setStringValue(&text(&search.text));
            own.told.replace(search.text.clone());
        }
    }

    /// The table's own search field.
    pub(super) fn own_field(&self) -> Option<&NSSearchField> {
        self.own_search.as_ref().map(|own| &*own.field)
    }

    /// The text in it.
    pub(super) fn own_query(&self) -> Option<String> {
        let field = self.own_field()?;
        Some(field.stringValue().to_string())
    }

    /// Give a new search field the text that the user had in the one before
    /// it. `told` is what the workspace has heard of.
    pub(super) fn restore_query(&self, told: &str, typed: &str) {
        if let Some(own) = &self.own_search {
            own.told.replace(told.to_owned());
            own.field.setStringValue(&text(typed));
        }
    }

    /// The user changed the text of the table's own search field: show the
    /// rows that it finds, and tell the workspace.
    pub(super) fn typed(&self, row: &Row) -> Option<FormEvent> {
        let table = of(row)?;
        let query = self.own_query()?;
        // The field reports a change twice, as its delegate and its action.
        if self.own_search.as_ref()?.told.replace(query.clone()) == query {
            return None;
        }
        // A row that the search hid is selected again when it comes back.
        let selected = self
            .selected
            .get()
            .or_else(|| table.selection().map(|row| row.key));
        self.show_rows(table, &query, selected);
        Some(FormEvent::Search {
            row: self.key,
            text: query,
        })
    }

    /// Show the order of the form in the column titles.
    fn show_order(&self, table: &Table) {
        if self.sortable && self.asked_order() != table.order {
            let wanted: Vec<_> = table.order.map(descriptor).into_iter().collect();
            self.table
                .setSortDescriptors(&NSArray::from_retained_slice(&wanted));
        }
    }

    /// The order that the column titles show.
    fn asked_order(&self) -> Option<Order> {
        // AppKit keeps the columns before this one as well.
        let first = self.table.sortDescriptors().firstObject()?;
        Some(Order {
            column: first.key()?.to_string().parse().ok()?,
            descending: !first.ascending(),
        })
    }

    /// The user clicked a column title: its event.
    pub(super) fn sorted(&self) -> Option<FormEvent> {
        let order = self.asked_order()?;
        Some(FormEvent::Sort {
            row: self.key,
            order,
        })
    }

    fn update_accept(&self, row: &Row) {
        if let Some((key, view)) = &self.accept {
            let enabled = row.enabled
                && of(row).is_some_and(|table| {
                    table
                        .buttons
                        .iter()
                        .any(|button| button.key == *key && button.enabled)
                });
            view.setEnabled(enabled && self.selected.get().is_some());
        }
    }

    /// Show the rows that match `query` in the order of the form, changing
    /// only what is different, and select the one with the key `selected`.
    fn show_rows(&self, table: &Table, query: &str, selected: Option<u32>) {
        let rows: Vec<&TableRow> = table
            .matching(query)
            .into_iter()
            .map(|index| &table.rows[index])
            .collect();
        let sorted = self.order.replace(table.order) != table.order;
        // The positions whose cells changed, or None when the rows are
        // others or stand in another order.
        let changed: Option<Vec<usize>> = {
            let old = self.rows.borrow();
            let same = old.len() == rows.len()
                && old.iter().zip(&rows).all(|(old, new)| old.key == new.key);
            same.then(|| {
                (0..rows.len())
                    .filter(|&index| !looks_like(&old[index], rows[index]))
                    .collect()
            })
        };
        match changed {
            Some(changed) if changed.is_empty() => self.keep_details(&rows),
            Some(changed) => {
                let positions = NSMutableIndexSet::new();
                {
                    let mut shown = self.rows.borrow_mut();
                    for index in changed {
                        shown[index] = rows[index].clone();
                        positions.addIndex(index);
                    }
                }
                self.keep_details(&rows);
                let columns = self.table.numberOfColumns().max(0) as usize;
                self.table.reloadDataForRowIndexes_columnIndexes(
                    &positions,
                    &NSIndexSet::indexSetWithIndexesInRange(NSRange::new(0, columns)),
                );
            }
            None => {
                // A new order starts at its top, or at the selected row.
                let reading = if sorted { None } else { self.reading() };
                let all = rows.into_iter().cloned().collect();
                self.rows.replace(all);
                self.table.reloadData();
                if let Some((key, offset)) = reading {
                    self.read_on(key, offset);
                }
            }
        }

        let position = self.position(selected);
        let here = usize::try_from(self.table.selectedRow()).ok();
        if here != position {
            select_row(&self.table, position);
        }
        let selected = position.and(selected);
        let moved = self.selected.replace(selected) != selected;
        if sorted {
            self.table
                .scrollRowToVisible(position.unwrap_or(0) as isize);
        } else if moved && let Some(position) = position {
            self.table.scrollRowToVisible(position as isize);
        }
        self.show_detail(true);

        let none = self.rows.borrow().is_empty();
        self.empty.setHidden(!none);
        // Stripes without rows only make the message harder to read.
        self.table.setUsesAlternatingRowBackgroundColors(!none);
        if none {
            let empty = if table.rows.is_empty() {
                table.empty.clone()
            } else {
                format!("No item matches “{}”.", query.trim())
            };
            if self.empty.stringValue().to_string() != empty {
                self.empty.setStringValue(&text(&empty));
                self.center_empty();
            }
        }
    }

    /// Filter the rows with a new search text. The event when the selected
    /// row went away, or when the window chooses a row and the first match
    /// became the selected one.
    pub(super) fn search(&self, row: &Row, query: &str, chooses: bool) -> Option<FormEvent> {
        let table = of(row)?;
        let before = self.selected.get();
        self.show_rows(table, query, before);
        if chooses && self.selected.get().is_none() {
            let first = self.rows.borrow().first().map(|row| row.key);
            if let Some(first) = first {
                self.show_rows(table, query, Some(first));
            }
        }
        self.update_accept(row);
        let item = self.selected.get();
        (item != before).then_some(FormEvent::Select {
            row: self.key,
            item,
        })
    }

    fn position(&self, key: Option<u32>) -> Option<usize> {
        let key = key?;
        self.rows.borrow().iter().position(|row| row.key == key)
    }

    /// Take the texts of `rows`, which are the rows on screen in their
    /// order. No cell shows them.
    fn keep_details(&self, rows: &[&TableRow]) {
        for (old, new) in self.rows.borrow_mut().iter_mut().zip(rows) {
            if old.detail != new.detail {
                old.detail.clone_from(&new.detail);
            }
        }
    }

    /// The first row on screen and how far it is scrolled past, unless the
    /// list is at its top, where new rows may appear.
    fn reading(&self) -> Option<(u32, f64)> {
        let top = self.scroll.contentView().bounds().origin.y;
        if top <= 0.0 {
            return None;
        }
        let x = self.table.bounds().size.width / 2.0;
        let row = usize::try_from(self.table.rowAtPoint(NSPoint::new(x, top))).ok()?;
        let key = self.rows.borrow().get(row)?.key;
        Some((key, top - self.table.rectOfRow(row as isize).origin.y))
    }

    /// Scroll the row with `key` back to where it was.
    fn read_on(&self, key: u32, offset: f64) {
        let Some(row) = self.position(Some(key)) else {
            return;
        };
        let clip = self.scroll.contentView();
        let mut bounds = clip.bounds();
        bounds.origin.y = self.table.rectOfRow(row as isize).origin.y + offset;
        clip.scrollToPoint(clip.constrainBoundsRect(bounds).origin);
        self.scroll.reflectScrolledClipView(&clip);
    }

    /// The text of the selected row. Only an update (`settled`) knows the
    /// text of a row that was not selected before: until it comes, the old
    /// text stays, so that the field does not flash empty.
    fn show_detail(&self, settled: bool) {
        let Some((scroll, view)) = &self.detail else {
            return;
        };
        let rows = self.rows.borrow();
        let row = self.position(self.selected.get()).map(|index| &rows[index]);
        let detail = row.map_or("", |row| row.detail.as_str());
        if detail.is_empty() && row.is_some() && !settled {
            return;
        }
        let key = row.map(|row| row.key);
        let same = self.described.replace(key) == key;
        if view.string().to_string() == detail {
            return;
        }
        // A report that grows keeps the place the user reads.
        let place = scroll.contentView().bounds().origin;
        let selection = view.selectedRange();
        view.setString(&text(detail));
        if same {
            let end = detail.encode_utf16().count();
            if selection.location + selection.length <= end {
                view.setSelectedRange(selection);
            }
            let clip = scroll.contentView();
            let bounds = NSRect::new(place, clip.bounds().size);
            lay_out_text(view, bounds.origin.y + bounds.size.height);
            clip.scrollToPoint(clip.constrainBoundsRect(bounds).origin);
            scroll.reflectScrolledClipView(&clip);
        } else {
            view.scrollRangeToVisible(NSRange::new(0, 0));
        }
    }

    /// Show the last lines of the full text, for a capture of them.
    #[cfg(feature = "native-capture")]
    pub(super) fn show_detail_end(&self) {
        if let Some((_, view)) = &self.detail {
            view.scrollRangeToVisible(NSRange::new(view.string().length(), 0));
        }
    }

    pub(super) fn row_count(&self) -> usize {
        self.rows.borrow().len()
    }

    /// The key of the row that is selected on screen.
    pub(super) fn selected_item(&self) -> Option<u32> {
        let index = usize::try_from(self.table.selectedRow()).ok()?;
        Some(self.rows.borrow().get(index)?.key)
    }

    /// AppKit reports a new selection: its event.
    pub(super) fn selected(&self) -> Option<FormEvent> {
        let item = self.selected_item();
        if self.selected.replace(item) == item {
            return None;
        }
        self.show_detail(false);
        Some(FormEvent::Select {
            row: self.key,
            item,
        })
    }

    /// Select the row `by` positions further, as an arrow key does.
    pub(super) fn step(&self, by: isize) {
        let last = self.row_count() as isize - 1;
        if last < 0 {
            return;
        }
        let here = self.table.selectedRow();
        let next = if here < 0 {
            0
        } else {
            (here + by).clamp(0, last)
        };
        select_row(&self.table, usize::try_from(next).ok());
        self.table.scrollRowToVisible(next);
    }

    /// The user pressed the check box of a row: its event.
    pub(super) fn checked(&self, sender: &NSButton) -> Option<FormEvent> {
        let index = usize::try_from(self.table.rowForView(sender)).ok()?;
        let on = sender.state() == NSControlStateValueOn;
        let mut rows = self.rows.borrow_mut();
        let row = rows.get_mut(index)?;
        // The row is on screen like this. An answer that differs changes it
        // back.
        row.checked = on;
        Some(FormEvent::Check {
            row: self.key,
            item: row.key,
            on,
        })
    }

    /// The check box of the selected row.
    pub(super) fn selected_check(&self) -> Option<Retained<NSButton>> {
        let row = self.table.selectedRow();
        if !self.checkable || row < 0 {
            return None;
        }
        self.table
            .viewAtColumn_row_makeIfNecessary(0, row, true)?
            .subviews()
            .firstObject()?
            .downcast::<NSButton>()
            .ok()
    }

    pub(super) fn type_select(
        &self,
        column: &str,
        row: usize,
    ) -> Option<Retained<objc2_foundation::NSString>> {
        if column != "0" {
            return None;
        }
        Some(text(self.rows.borrow().get(row)?.cells.first()?))
    }

    pub(super) fn cell(
        &self,
        host: &FormHost,
        column: &str,
        row: usize,
    ) -> Option<Retained<NSView>> {
        let rows = self.rows.borrow();
        let row = rows.get(row)?;
        // SAFETY: The owner is only for nibs, which this table has none of.
        let reused = unsafe { self.table.makeViewWithIdentifier_owner(&text(column), None) }
            .and_then(|view| view.downcast::<NSTableCellView>().ok());
        let name = row.cells.first().map_or("", String::as_str);
        if column == CHECK {
            let cell = reused.unwrap_or_else(|| self.check_cell(host));
            if let Some(check) = cell
                .subviews()
                .firstObject()
                .and_then(|view| view.downcast::<NSButton>().ok())
            {
                check.setState(if row.checked {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
                check.setEnabled(row.enabled && self.table.isEnabled());
                check.setAccessibilityLabel(Some(&text(name)));
            }
            return Some(Retained::into_super(cell));
        }
        let cell = reused.unwrap_or_else(|| text_cell(host.mtm(), column));
        // SAFETY: `text_cell` sets the outlet to a subview of the cell.
        if let Some(field) = unsafe { cell.textField() } {
            let value = column
                .parse::<usize>()
                .ok()
                .and_then(|index| row.cells.get(index))
                .map_or("", String::as_str);
            field.setStringValue(&text(value));
            field.setTextColor(Some(&*if row.enabled {
                NSColor::controlTextColor()
            } else {
                NSColor::disabledControlTextColor()
            }));
        }
        Some(Retained::into_super(cell))
    }

    fn check_cell(&self, host: &FormHost) -> Retained<NSTableCellView> {
        let mtm = host.mtm();
        let cell = new_cell(mtm, CHECK, CHECK_WIDTH);
        // SAFETY: The host outlives the window's use of the check box,
        // which holds it weakly. The action takes the button as its sender.
        let check = unsafe {
            NSButton::checkboxWithTitle_target_action(
                &text(""),
                Some(host),
                Some(sel!(formCheck:)),
                mtm,
            )
        };
        check.setTag(tag_of(self.key));
        check.sizeToFit();
        let size = check.frame().size;
        check.setFrame(rect(
            1.0,
            ((ROW_HEIGHT - size.height) / 2.0).round(),
            size.width,
            size.height,
        ));
        cell.addSubview(&check);
        cell
    }

    pub(super) fn views(&self) -> Vec<Retained<NSView>> {
        let mut views = self.caption.views().to_vec();
        views.extend(self.filter.iter().map(|filter| super::view(filter.view())));
        views.extend(self.search.iter().map(|search| super::view(search)));
        views.extend(self.own_field().map(|field| super::view(field)));
        views.push(super::view(&self.scroll));
        views.push(super::view(&self.empty));
        views.extend(self.detail.iter().map(|(scroll, _)| super::view(scroll)));
        views.extend(self.all_buttons().map(|button| super::view(button)));
        views
    }

    /// The views that take the keyboard.
    pub(super) fn stops(&self) -> Vec<Retained<NSView>> {
        let mut stops: Vec<Retained<NSView>> = Vec::new();
        stops.extend(self.filter.iter().map(|filter| super::view(filter.view())));
        stops.extend(self.search.iter().map(|search| super::view(search)));
        stops.extend(self.own_field().map(|field| super::view(field)));
        stops.push(super::view(&self.table));
        stops.extend(self.detail.iter().map(|(_, view)| super::view(view)));
        stops.extend(self.all_buttons().map(|button| super::view(button)));
        stops
    }

    fn all_buttons(&self) -> impl Iterator<Item = &Retained<NSButton>> {
        self.buttons
            .iter()
            .chain(&self.accept)
            .map(|(_, view)| view)
    }

    /// The height of the pane with a list `list` high.
    pub(super) fn height(&self, list: f64, width: f64) -> f64 {
        let over = self.over(width).height;
        let buttons = self.buttons_height();
        let detail = match (&self.detail, self.short) {
            (Some(_), false) => 110.0 + GAP,
            (Some(_), true) => DETAIL_LEAST + GAP,
            (None, _) => 0.0,
        };
        list + detail
            + if over > 0.0 { over + GAP } else { 0.0 }
            + if buttons > 0.0 { buttons + GAP } else { 0.0 }
    }

    /// The row with the filter and the search field.
    fn bar_height(&self) -> f64 {
        let filter = self
            .filter
            .as_ref()
            .map(|filter| filter.view().intrinsicContentSize().height);
        let search = self
            .search
            .as_ref()
            .map(|search| search.intrinsicContentSize().height);
        filter.unwrap_or(0.0).max(search.unwrap_or(0.0))
    }

    fn buttons_height(&self) -> f64 {
        self.all_buttons()
            .map(|button| button.intrinsicContentSize().height)
            .fold(0.0, f64::max)
    }

    /// The place over the list on a page: the caption with the filters at
    /// its right, or under it when they would make it wrap. A search field
    /// takes a bar of its own under the caption, with the filters.
    fn over(&self, width: f64) -> Over {
        let bar = self.bar_height();
        let alone = width - 2.0 * INSET;
        if self.search.is_some() {
            // A standalone table puts its notice below the shared search
            // and filter bar. Both the notice and the bar get the full row.
            let caption = self.caption.height(alone);
            return Over {
                stacked: true,
                apart: false,
                width: alone,
                caption,
                height: bar + if caption > 0.0 { GAP + caption } else { 0.0 },
            };
        }
        if let Some(field) = self.own_field() {
            let caption = self.caption.height(alone);
            let search = field.intrinsicContentSize().height;
            let filter = self
                .filter
                .as_ref()
                .map(|filter| filter.view().intrinsicContentSize().width.ceil() + GAP);
            let apart = filter.is_some_and(|filter| width - filter < SEARCH_LEAST);
            let under = if caption > 0.0 { caption + GAP } else { 0.0 };
            return Over {
                stacked: true,
                apart,
                width: alone,
                caption,
                height: under
                    + if apart {
                        search + GAP + bar
                    } else {
                        search.max(bar)
                    },
            };
        }
        let filter = self
            .filter
            .as_ref()
            .map(|filter| filter.view().intrinsicContentSize().width.ceil() + GAP);
        let beside = filter.map_or(alone, |filter| width - INSET - filter);
        let caption = self.caption.height(alone);
        let stacked = filter.is_some() && self.caption.height(beside) > caption;
        Over {
            stacked,
            apart: false,
            width: if stacked { alone } else { beside },
            caption,
            height: if stacked {
                caption + GAP + bar
            } else {
                caption.max(bar)
            },
        }
    }

    pub(super) fn lay_out(&self, area: NSRect) {
        let (left, width) = (area.origin.x, area.size.width);
        let right = left + width;
        let mut top = area.origin.y;
        let mut bottom = top + area.size.height;

        let bar = self.bar_height();
        let filter = self.filter.as_ref().map(|filter| {
            let size = filter.view().intrinsicContentSize();
            (filter.view(), size.width.ceil().min(width), size.height)
        });
        let filter_width = filter.as_ref().map_or(0.0, |(_, width, _)| width + GAP);
        let over = if let Some(search) = &self.search {
            // The window is the table: filters at the left, search at the
            // right.
            let height = search.intrinsicContentSize().height;
            let wide = if filter.is_some() {
                (width - filter_width).min(SEARCH_WIDTH)
            } else {
                width
            };
            place(
                search,
                rect(
                    right - wide,
                    top + ((bar - height) / 2.0).round(),
                    wide,
                    height,
                ),
            );
            if let Some((view, width, height)) = filter {
                place(
                    view,
                    rect(left, top + ((bar - height) / 2.0).round(), width, height),
                );
            }
            let over = self.over(width);
            if over.caption > 0.0 {
                self.caption
                    .lay_out(left + INSET, top + bar + GAP, over.width);
            }
            over.height
        } else {
            let over = self.over(width);
            let caption = over.caption;
            let text_top = if over.stacked {
                top
            } else {
                top + (over.height - caption).round()
            };
            self.caption.lay_out(left + INSET, text_top, over.width);
            // With a search field the filters and the field share the bar.
            let mut line = bar;
            if let Some(field) = self.own_field() {
                let height = field.intrinsicContentSize().height;
                line = line.max(height);
                let bottom = top + over.height;
                let (wide, center) = if over.apart {
                    (width, bottom - bar - GAP - height / 2.0)
                } else if filter.is_some() {
                    (
                        (width - filter_width).min(SEARCH_WIDTH),
                        bottom - line / 2.0,
                    )
                } else {
                    (width, bottom - line / 2.0)
                };
                let y = (center - height / 2.0).round();
                place(field, rect(right - wide, y, wide, height));
                if over.apart {
                    line = bar;
                }
            }
            if let Some((view, width, height)) = filter {
                let x = if over.stacked { left } else { right - width };
                let y = if self.own_search.is_some() {
                    (top + over.height - (line + height) / 2.0).round()
                } else {
                    top + over.height - height
                };
                place(view, rect(x, y, width, height));
            }
            over.height
        };
        if over > 0.0 {
            top += over + GAP;
        }

        let buttons = self.buttons_height();
        if buttons > 0.0 {
            let row = bottom - buttons;
            let mut x = left;
            for (_, button) in &self.buttons {
                let size = button.intrinsicContentSize();
                place(button, rect(x, row, size.width.ceil(), size.height));
                x += size.width.ceil() + GAP;
            }
            if let Some((_, button)) = &self.accept {
                let size = button.intrinsicContentSize();
                let wide = size.width.ceil().max(80.0);
                place(button, rect(right - wide, row, wide, size.height));
            }
            bottom = row - GAP;
        }

        if let Some((scroll, view)) = &self.detail {
            // A list with few rows has short texts too.
            let most = if self.short {
                DETAIL_LEAST
            } else {
                DETAIL_MOST
            };
            let height = ((bottom - top) * DETAIL_SHARE).clamp(DETAIL_LEAST, most);
            let height = whole_lines(scroll, view, height);
            place(scroll, rect(left, bottom - height, width, height));
            bottom -= height + GAP;
        }
        place(
            &self.scroll,
            rect(left, top, width, (bottom - top).max(0.0)),
        );
        self.scroll.tile();
        self.fit_columns();
        self.center_empty();
    }

    /// Give each column its share of the list's width. Widths that the user
    /// chose keep their proportion.
    fn fit_columns(&self) {
        let width = self.scroll.contentSize().width;
        if width <= 0.0 || self.fitted.replace(width) == width {
            return;
        }
        let spacing = self.table.intercellSpacing().width;
        let columns = self.table.tableColumns();
        let first = usize::from(self.checkable);
        let fixed = if self.checkable {
            CHECK_WIDTH + spacing
        } else {
            0.0
        };
        let count = self.columns.len();
        let shares: f64 = self
            .columns
            .iter()
            .map(|column| f64::from(column.width.max(1)))
            .sum();
        // FullWidth rows keep the same space at both ends as between cells.
        let space = width - fixed - spacing * count as f64;
        for (index, column) in self.columns.iter().enumerate() {
            let share = f64::from(column.width.max(1)) / shares;
            columns
                .objectAtIndex(first + index)
                .setWidth((space * share).floor().max(40.0));
        }
        self.table.sizeLastColumnToFit();
    }

    fn center_empty(&self) {
        let frame = self.scroll.frame();
        let header = self
            .table
            .headerView()
            .map_or(0.0, |header| header.frame().size.height);
        let width = (frame.size.width - 2.0 * MARGIN_EMPTY).max(0.0);
        let height = text_size(&self.empty, width).height;
        let middle = frame.origin.y + header + (frame.size.height - header - height) / 2.0;
        place(
            &self.empty,
            rect(frame.origin.x + MARGIN_EMPTY, middle.round(), width, height),
        );
    }
}

/// The sort descriptor of `order`. Its key is the position of the column.
fn descriptor(order: Order) -> Retained<NSSortDescriptor> {
    let key = text(&order.column.to_string());
    NSSortDescriptor::sortDescriptorWithKey_ascending(Some(&key), !order.descending)
}

const MARGIN_EMPTY: f64 = 24.0;
