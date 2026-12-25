//! A table of a form window: a list view with its search field and filter,
//! the selected row's full text and its buttons.
//!
//! The list view reports a click on a column title and draws the mark of the
//! order in it. `arcforge_form` compares the rows.

use std::cell::{Cell, RefCell};

use arcforge_form::{Order, Table, TableRow};
use windows_sys::Win32::Foundation::{LPARAM, RECT};
use windows_sys::Win32::UI::Accessibility::NotifyWinEvent;
use windows_sys::Win32::UI::Controls::{
    CDDS_ITEMPREPAINT, CDDS_PREPAINT, CDRF_DODEFAULT, CDRF_NOTIFYITEMDRAW, EM_GETFIRSTVISIBLELINE,
    EM_GETLINECOUNT, EM_GETRECT, EM_LINESCROLL, EM_SETCUEBANNER, HDF_SORTDOWN, HDF_SORTUP,
    HDI_FORMAT, HDITEMW, HDM_GETITEMW, HDM_SETITEMW, LVCF_FMT, LVCF_TEXT, LVCFMT_LEFT, LVCOLUMNW,
    LVHITTESTINFO, LVHT_ONITEMSTATEICON, LVIR_BOUNDS, LVIS_FOCUSED, LVIS_SELECTED,
    LVIS_STATEIMAGEMASK, LVITEMW, LVM_DELETEALLITEMS, LVM_DELETEITEM, LVM_ENSUREVISIBLE,
    LVM_GETCOUNTPERPAGE, LVM_GETHEADER, LVM_GETITEMRECT, LVM_GETTOPINDEX, LVM_INSERTCOLUMNW,
    LVM_SCROLL, LVM_SETCOLUMNWIDTH, LVM_SETITEMTEXTW, LVM_SUBITEMHITTEST, LVN_COLUMNCLICK,
    LVN_ITEMCHANGED, LVN_ITEMCHANGING, LVNI_FOCUSED, LVNI_SELECTED, LVS_EX_CHECKBOXES,
    LVS_NOCOLUMNHEADER, LVS_NOSORTHEADER, NM_CUSTOMDRAW, NM_DBLCLK, NMHDR, NMITEMACTIVATE,
    NMLISTVIEW, NMLVCUSTOMDRAW, ShowScrollBar,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BS_MULTILINE, CBS_DROPDOWNLIST, CHILDID_SELF, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE,
    ES_READONLY, EVENT_OBJECT_NAMECHANGE, GetSystemMetrics, OBJID_CLIENT, SB_VERT, SM_CYBORDER,
    WS_CLIPSIBLINGS, WS_EX_CLIENTEDGE, WS_GROUP, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

use super::controls::{BUTTON, Builder, COMBO, Control, EDIT, Ruler, STATIC, wide};
use super::dark;
use super::list::{add_list, index};
use super::rows::{RowTexts, enable, shown_buttons};
use super::{SS_CENTER, SS_CENTERIMAGE, SS_NOPREFIX};
use crate::form_sync::{Echo, Step, steps};
use crate::system_contrast_colors;

/// A row as the list shows it.
struct Item {
    key: u32,
    cells: Vec<String>,
    checked: bool,
    enabled: bool,
}

impl Item {
    fn shows(&self, row: &TableRow) -> bool {
        self.key == row.key
            && self.checked == row.checked
            && self.enabled == row.enabled
            && self.cells == row.cells
    }
}

pub(super) struct TableControls {
    /// The table's own search field, if it has one.
    pub(super) search: Control,
    /// The text in it that the workspace knows, or has been told.
    pub(super) searched: RefCell<String>,
    /// The drop-down list of filters, if the table has filters.
    pub(super) filter: Control,
    /// What an empty list says, over the list.
    pub(super) empty: Control,
    pub(super) list: Control,
    /// The selected row's full text, if the table shows it.
    pub(super) detail: Control,
    pub(super) buttons: Vec<(u16, Control)>,
    /// The key of the selected row.
    pub(super) selection: RefCell<Echo<Option<u32>>>,
    pub(super) filter_choice: RefCell<Echo<usize>>,
    /// The user moved the selection, and the workspace does not know yet.
    pub(super) selection_due: Cell<bool>,
    filters: RefCell<Vec<String>>,
    items: RefCell<Vec<Item>>,
    /// The shares of the columns, and the width they were last fitted to.
    shares: Vec<u8>,
    fitted: Cell<i32>,
    checkable: bool,
    sortable: bool,
    /// The order of the rows, and those that the user has asked for since.
    pub(super) order: RefCell<Echo<Option<Order>>>,
    /// The order that the column titles show.
    marked: Cell<Option<Order>>,
    /// What a screen reader calls the list, without its order.
    name: String,
    /// The row whose text `detail` shows.
    detail_of: Cell<Option<u32>>,
}

/// What a message of the list means.
pub(super) enum Notice {
    Nothing,
    /// The answer that the list asked for.
    Reply(isize),
    Selected,
    Checked {
        item: u32,
        on: bool,
    },
    /// A double click on a row.
    Opened,
    /// A click on the title of a column.
    Titled(usize),
}

impl TableControls {
    /// `frame` gets the filter in place of the pane, to stand beside the
    /// window's search field.
    pub(super) fn build(
        pane: &mut Builder,
        frame: Option<&mut Builder>,
        table: &Table,
        name: &str,
        texts: &RowTexts,
        accept: Option<u16>,
    ) -> Self {
        let mut search = Control::NONE;
        if let Some(own) = &table.search {
            // A screen reader names the field after the label before it.
            pane.add(STATIC, &own.hint, SS_NOPREFIX, 0);
            let style = WS_VISIBLE | WS_TABSTOP | WS_GROUP | ES_AUTOHSCROLL as u32;
            search = pane.add(EDIT, &own.text, style, WS_EX_CLIENTEDGE);
            search.send_text(EM_SETCUEBANNER, 1, &own.hint);
        }
        let mut filter = Control::NONE;
        if !table.filters.is_empty() {
            let parent = match frame {
                Some(frame) => frame,
                None => &mut *pane,
            };
            // The label is for screen readers. The list shows what it means.
            parent.add(STATIC, "Filter", 0, 0);
            filter = parent.add(
                COMBO,
                "",
                WS_VISIBLE | WS_TABSTOP | WS_GROUP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
                0,
            );
        }
        let empty = pane.add(STATIC, "", SS_NOPREFIX | SS_CENTER, 0);
        // A screen reader names the list after the label before it.
        pane.add(STATIC, name, SS_NOPREFIX, 0);
        let untitled = matches!(table.columns.as_slice(), [only] if only.title.is_empty());
        let header = if untitled { LVS_NOCOLUMNHEADER } else { 0 };
        let plain = if table.sortable { 0 } else { LVS_NOSORTHEADER };
        let style = WS_VISIBLE | WS_CLIPSIBLINGS | plain | header;
        let boxes = if table.checkable {
            LVS_EX_CHECKBOXES
        } else {
            0
        };
        let list = add_list(pane, name, style, boxes);
        for (index, column) in table.columns.iter().enumerate() {
            let mut title = wide(&column.title);
            let mut column = LVCOLUMNW {
                mask: LVCF_TEXT | LVCF_FMT,
                fmt: LVCFMT_LEFT,
                pszText: title.as_mut_ptr(),
                ..LVCOLUMNW::default()
            };
            list.send_struct(LVM_INSERTCOLUMNW, index, &mut column);
        }
        let mut detail = Control::NONE;
        if table.shows_detail {
            pane.add(STATIC, "Details", 0, 0);
            detail = pane.add(
                EDIT,
                "",
                WS_VISIBLE
                    | WS_TABSTOP
                    | WS_GROUP
                    | WS_VSCROLL
                    | ES_MULTILINE as u32
                    | ES_READONLY as u32
                    | ES_AUTOVSCROLL as u32,
                WS_EX_CLIENTEDGE,
            );
        }
        let buttons = shown_buttons(table, accept)
            .zip(&texts.buttons)
            .enumerate()
            .map(|(index, (button, text))| {
                // The arrow keys move between the buttons of one table.
                let group = if index == 0 { WS_GROUP } else { 0 };
                let style = WS_VISIBLE | WS_TABSTOP | group;
                let control = pane.add(BUTTON, text, style | BS_MULTILINE as u32, 0);
                (button.key, control)
            })
            .collect();
        let searched = table.search.as_ref().map(|own| own.text.clone());
        Self {
            search,
            searched: RefCell::new(searched.unwrap_or_default()),
            filter,
            empty,
            list,
            detail,
            buttons,
            selection: RefCell::new(Echo::new(table.selection().map(|row| row.key))),
            filter_choice: RefCell::new(Echo::new(table.filter)),
            selection_due: Cell::new(false),
            filters: RefCell::default(),
            items: RefCell::default(),
            shares: table.columns.iter().map(|column| column.width).collect(),
            fitted: Cell::new(0),
            checkable: table.checkable,
            sortable: table.sortable,
            order: RefCell::new(Echo::new(table.order)),
            marked: Cell::new(None),
            name: name.into(),
            detail_of: Cell::new(None),
        }
    }

    /// Take the hint and the text of the table's own search field. `answered`
    /// is false for a form that is older than a text the user typed.
    pub(super) fn sync_search(&self, table: &Table, enabled: bool, answered: bool) {
        let Some(own) = &table.search else {
            return;
        };
        if self.search.previous().set_text(&own.hint) {
            self.search.send_text(EM_SETCUEBANNER, 1, &own.hint);
        }
        if answered && *self.searched.borrow() != own.text {
            self.searched.replace(own.text.clone());
            if self.search.set_text(&own.text) && self.search.has_focus() {
                self.search.select([u32::MAX; 2]);
            }
        }
        enable(self.search, enabled, self.list);
    }

    /// Take the values of a new form. True when the texts of controls around
    /// the list changed, which may move them. `query` is the text of the
    /// window's search field.
    pub(super) fn sync(
        &self,
        table: &Table,
        texts: &RowTexts,
        query: &str,
        enabled: bool,
        accept: Option<u16>,
        ruler: &Ruler,
    ) -> bool {
        let mut moves = false;
        if self.filter.exists() {
            if *self.filters.borrow() != table.filters {
                self.filters.replace(table.filters.clone());
                let widest = widest(ruler, &table.filters);
                self.filter.set_options(&table.filters, widest);
                self.filter_choice.replace(Echo::new(table.filter));
                moves = true;
            }
            self.filter_choice.borrow_mut().receive(table.filter);
            self.filter.choose(*self.filter_choice.borrow().latest());
            enable(self.filter, enabled, self.list);
        }
        enable(self.list, enabled, Control::NONE);
        self.order.borrow_mut().receive(table.order);
        self.fill(table, query);
        self.center_empty(ruler);
        self.show_detail(table, ruler);
        for (button, (text, (_, control))) in
            shown_buttons(table, accept).zip(texts.buttons.iter().zip(&self.buttons))
        {
            moves |= control.set_text(text);
            enable(*control, enabled && button.enabled, self.list);
        }
        moves
    }

    /// Show the rows that match `query`, or the text in the table's own search
    /// field, touching only those that changed.
    pub(super) fn fill(&self, table: &Table, query: &str) {
        let own = self.search.exists().then(|| self.search.text());
        let query = own.as_deref().unwrap_or(query);
        let sorted = self.show_order(table);
        let visible: Vec<&TableRow> = table
            .matching(query)
            .into_iter()
            .map(|at| &table.rows[at])
            .collect();
        self.selection
            .borrow_mut()
            .follow(table.selection().map(|row| row.key));
        // The list sends messages while it changes, so no borrow is held.
        let mut items = self.items.take();
        let selected = self.selected_at();
        let in_view = selected.is_some_and(|at| self.is_in_view(at));
        let selected = selected.and_then(|at| items.get(at)).map(|item| item.key);
        let same = items.len() == visible.len()
            && items
                .iter()
                .zip(&visible)
                .all(|(item, row)| item.shows(row));
        if !same {
            self.list.hold(true);
            let top = self.top();
            let top_key = items.get(top).map(|item| item.key);
            self.replace(&mut items, &visible);
            // Rows that arrive above the ones the user reads do not push them
            // away. A list at its top stays there and shows the new ones.
            // A new order starts at its top.
            if top > 0
                && !sorted
                && let Some(now) = items.iter().position(|item| Some(item.key) == top_key)
            {
                self.scroll_to(now);
            }
            self.list.hold(false);
        }
        self.items.replace(items);
        let wanted = *self.selection.borrow().latest();
        self.select(wanted, sorted || wanted != selected || (in_view && !same));
        self.fit();
        let message = if !visible.is_empty() {
            String::new()
        } else if table.rows.is_empty() {
            table.empty.clone()
        } else {
            format!("Nothing matches “{}”.", query.trim())
        };
        self.empty.set_text(&message);
        self.empty.show(!message.is_empty());
    }

    /// Mark the order of `table` in the column titles. True when it is a new
    /// one.
    fn show_order(&self, table: &Table) -> bool {
        if !self.sortable || self.marked.replace(table.order) == table.order {
            return false;
        }
        let titles = self.titles();
        for column in 0..self.shares.len() {
            let mut title = HDITEMW {
                mask: HDI_FORMAT,
                ..HDITEMW::default()
            };
            titles.send_struct(HDM_GETITEMW, column, &mut title);
            title.fmt &= !(HDF_SORTUP | HDF_SORTDOWN);
            if let Some(order) = table.order.filter(|order| order.column == column) {
                title.fmt |= if order.descending {
                    HDF_SORTDOWN
                } else {
                    HDF_SORTUP
                };
            }
            titles.send_struct(HDM_SETITEMW, column, &mut title);
        }
        // The mark is only a picture, so the name of the list says it too.
        let name = match table.order_name() {
            Some(order) => format!("{}, {order}", self.name),
            None => self.name.clone(),
        };
        self.list.previous().set_text(&name);
        // SAFETY: Tells screen readers about a control of this thread.
        unsafe {
            NotifyWinEvent(
                EVENT_OBJECT_NAMECHANGE,
                self.list.0,
                OBJID_CLIENT,
                CHILDID_SELF as i32,
            )
        };
        true
    }

    /// The titles of the columns, when a click on them sorts the list.
    pub(super) fn titles(&self) -> Control {
        if self.sortable {
            Control(self.list.send(LVM_GETHEADER, 0, 0) as _)
        } else {
            Control::NONE
        }
    }

    fn replace(&self, items: &mut Vec<Item>, rows: &[&TableRow]) {
        let old: Vec<u32> = items.iter().map(|item| item.key).collect();
        let new: Vec<u32> = rows.iter().map(|row| row.key).collect();
        match steps(&old, &new) {
            Some(steps) => {
                for step in steps {
                    match step {
                        Step::Remove(at) => {
                            self.list.send(LVM_DELETEITEM, at, 0);
                            items.remove(at);
                        }
                        Step::Insert(at) => items.insert(at, self.insert(at, rows[at])),
                    }
                }
            }
            None => {
                self.list.send(LVM_DELETEALLITEMS, 0, 0);
                items.clear();
                for (at, row) in rows.iter().enumerate() {
                    items.push(self.insert(at, row));
                }
            }
        }
        for (at, (item, row)) in items.iter_mut().zip(rows).enumerate() {
            for column in 0..self.shares.len() {
                let text = row.cells.get(column).map_or("", String::as_str);
                if item.cells.get(column).map_or("", String::as_str) != text {
                    self.set_cell(at, column, text);
                }
            }
            if item.checked != row.checked {
                self.set_check(at, row.checked);
            }
            if !item.shows(row) {
                item.cells.clone_from(&row.cells);
                item.checked = row.checked;
                item.enabled = row.enabled;
            }
        }
    }

    fn insert(&self, at: usize, row: &TableRow) -> Item {
        let first = row.cells.first().map_or("", String::as_str);
        self.list.insert_item(at, &cell(first));
        for (column, text) in row.cells.iter().enumerate().skip(1) {
            if !text.is_empty() {
                self.set_cell(at, column, text);
            }
        }
        if row.checked {
            self.set_check(at, true);
        }
        Item {
            key: row.key,
            cells: row.cells.clone(),
            checked: row.checked,
            enabled: row.enabled,
        }
    }

    fn set_cell(&self, at: usize, column: usize, text: &str) {
        let mut text = wide(&cell(text));
        let mut item = LVITEMW {
            iSubItem: index(column),
            pszText: text.as_mut_ptr(),
            ..LVITEMW::default()
        };
        self.list.send_struct(LVM_SETITEMTEXTW, at, &mut item);
    }

    fn set_check(&self, at: usize, checked: bool) {
        if self.checkable {
            let image = check_image(checked);
            self.list.set_item_state(at, image, LVIS_STATEIMAGEMASK);
        }
    }

    /// Select the row with `key`, or none when the list does not show it.
    /// A new list has no size until its page is arranged. Scrolled before
    /// that, it would start at the selected row and hide those above it.
    pub(super) fn select(&self, key: Option<u32>, reveal: bool) {
        let at = key.and_then(|key| self.items.borrow().iter().position(|item| item.key == key));
        if self.selected_at() != at {
            self.list.select_item(at);
        }
        // The arrow keys start at the focused row.
        if self.list.item_with(LVNI_FOCUSED).is_none() && !self.items.borrow().is_empty() {
            self.list.set_item_state(0, LVIS_FOCUSED, LVIS_FOCUSED);
        }
        if reveal
            && self.fitted.get() > 0
            && let Some(at) = at
        {
            self.list.send(LVM_ENSUREVISIBLE, at, 0);
        }
    }

    /// The key of the row that the list shows as selected.
    pub(super) fn selected(&self) -> Option<u32> {
        let at = self.selected_at()?;
        self.items.borrow().get(at).map(|item| item.key)
    }

    /// Whether the selected row can be used.
    pub(super) fn selected_is_enabled(&self) -> bool {
        self.selected_at()
            .is_some_and(|at| self.items.borrow().get(at).is_some_and(|item| item.enabled))
    }

    /// The first row that can be used.
    pub(super) fn first(&self) -> Option<u32> {
        let items = self.items.borrow();
        items.iter().find(|item| item.enabled).map(|item| item.key)
    }

    /// Show the full text of the selected row.
    pub(super) fn show_detail(&self, table: &Table, ruler: &Ruler) {
        if !self.detail.exists() {
            return;
        }
        let selected = self.selected();
        let text = table
            .rows
            .iter()
            .find(|row| Some(row.key) == selected)
            .map_or("", |row| &row.detail);
        // The workspace sends the text of a row only once it is selected.
        // Until that form comes, the old text stays, so the field does not
        // flash empty at every step through the list.
        if text.is_empty() && selected.is_some() && self.selection.borrow().waits() {
            return;
        }
        let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        // A report that grows keeps the place and the selection of its reader.
        let reads_on = self.detail_of.replace(selected) == selected;
        let line = self.detail.send(EM_GETFIRSTVISIBLELINE, 0, 0);
        let range = self.detail.selection();
        if !self.detail.set_text(&text) {
            return;
        }
        self.fit_detail(ruler);
        if reads_on {
            self.detail.select(range);
            self.detail.send(EM_LINESCROLL, 0, line);
        }
    }

    /// Show the last lines of the full text, for a capture of them.
    #[cfg(feature = "native-capture")]
    pub(super) fn show_detail_end(&self) {
        if self.detail.exists() {
            let lines = self.detail.send(EM_GETLINECOUNT, 0, 0);
            self.detail.send(EM_LINESCROLL, 0, lines);
        }
    }

    /// Put the text of an empty list in the middle of it, where that text
    /// takes one line.
    pub(super) fn center_empty(&self, ruler: &Ruler) {
        let fits = ruler.width(&self.empty.text()) <= self.empty.client_width();
        let middle = if fits { SS_CENTERIMAGE } else { 0 };
        self.empty
            .set_style(self.empty.style() & !SS_CENTERIMAGE | middle);
    }

    /// `height` for the full text, less the part of a line at the end.
    pub(super) fn whole_lines(&self, ruler: &Ruler, height: i32) -> i32 {
        // An edit control keeps the width of a line free inside its border.
        // SAFETY: Reads a system setting.
        let free = unsafe { GetSystemMetrics(SM_CYBORDER) };
        let around = 2 * (self.detail.border()[1] + free);
        height - (height - around).max(0) % ruler.line().max(1)
    }

    /// Show the scroll bar of the full text only when there is more of it
    /// than fits.
    pub(super) fn fit_detail(&self, ruler: &Ruler) {
        let mut room = RECT::default();
        self.detail.send_struct(EM_GETRECT, 0, &mut room);
        let lines = |shown: i32| {
            // SAFETY: Changes the scroll bar of this module's control.
            unsafe { ShowScrollBar(self.detail.0, SB_VERT, shown) };
            self.detail.send(EM_GETLINECOUNT, 0, 0)
        };
        // Painted once, at the end.
        self.detail.hold(true);
        if lines(0) > ((room.bottom - room.top) / ruler.line().max(1)) as isize {
            lines(1);
        }
        self.detail.hold(false);
    }

    /// Divide the list's width among its columns. Widths that the user chose
    /// stay until the list gets another width.
    pub(super) fn fit(&self) {
        let width = self.list.client_width();
        if width <= 0 || self.fitted.replace(width) == width {
            return;
        }
        let total: i32 = self.shares.iter().map(|&share| i32::from(share)).sum();
        let mut left = width;
        for (column, &share) in self.shares.iter().enumerate() {
            let share = if column + 1 == self.shares.len() {
                left
            } else if total == 0 {
                width / index(self.shares.len())
            } else {
                width * i32::from(share) / total
            };
            left -= share;
            self.list
                .send(LVM_SETCOLUMNWIDTH, column, share.max(0) as isize);
        }
    }

    /// The height of the column titles.
    pub(super) fn header_height(&self) -> i32 {
        let header = Control(self.list.send(LVM_GETHEADER, 0, 0) as _);
        if header.exists() && header.is_shown() {
            header.height()
        } else {
            0
        }
    }

    /// The first row in view, to return to it in a new list. None at the
    /// start of the list.
    pub(super) fn top_key(&self) -> Option<u32> {
        match self.top() {
            0 => None,
            top => self.items.borrow().get(top).map(|item| item.key),
        }
    }

    pub(super) fn reveal_top(&self, key: u32) {
        let at = self.items.borrow().iter().position(|item| item.key == key);
        if let Some(at) = at {
            self.scroll_to(at);
        }
    }

    fn scroll_to(&self, at: usize) {
        let mut row = RECT {
            left: LVIR_BOUNDS as i32,
            ..RECT::default()
        };
        self.list.send_struct(LVM_GETITEMRECT, 0, &mut row);
        let rows = at as isize - self.top() as isize;
        let height = (row.bottom - row.top) as isize;
        self.list.send(LVM_SCROLL, 0, rows * height);
    }

    fn top(&self) -> usize {
        usize::try_from(self.list.send(LVM_GETTOPINDEX, 0, 0)).unwrap_or_default()
    }

    fn is_in_view(&self, at: usize) -> bool {
        let top = self.top();
        let page = usize::try_from(self.list.send(LVM_GETCOUNTPERPAGE, 0, 0)).unwrap_or_default();
        (top..top + page).contains(&at)
    }

    fn selected_at(&self) -> Option<usize> {
        self.list.item_with(LVNI_SELECTED)
    }

    /// Read a message of the list. Those that this program causes, while
    /// `quiet`, say nothing about the user.
    ///
    /// # Safety
    ///
    /// `lparam` must come from the list's own `WM_NOTIFY`.
    pub(super) unsafe fn notice(&self, lparam: LPARAM, quiet: bool) -> Notice {
        // SAFETY: Every notification starts with NMHDR. Each code below
        // carries the structure that its definition names.
        let code = unsafe { (*(lparam as *const NMHDR)).code };
        match code {
            NM_CUSTOMDRAW => {
                let draw = unsafe { &mut *(lparam as *mut NMLVCUSTOMDRAW) };
                Notice::Reply(self.color(draw) as isize)
            }
            NM_DBLCLK => {
                let click = unsafe { *(lparam as *const NMITEMACTIVATE) };
                let mut hit = LVHITTESTINFO {
                    pt: click.ptAction,
                    ..LVHITTESTINFO::default()
                };
                self.list.send_struct(LVM_SUBITEMHITTEST, 0, &mut hit);
                if click.iItem < 0 || hit.flags == LVHT_ONITEMSTATEICON {
                    Notice::Nothing
                } else {
                    Notice::Opened
                }
            }
            LVN_COLUMNCLICK if self.sortable => {
                let click = unsafe { *(lparam as *const NMLISTVIEW) };
                usize::try_from(click.iSubItem).map_or(Notice::Nothing, Notice::Titled)
            }
            LVN_ITEMCHANGING | LVN_ITEMCHANGED if !quiet => {
                let change = unsafe { *(lparam as *const NMLISTVIEW) };
                self.change(&change, code == LVN_ITEMCHANGING)
            }
            _ => Notice::Nothing,
        }
    }

    fn change(&self, change: &NMLISTVIEW, asks: bool) -> Notice {
        let [old, new] = [change.uOldState, change.uNewState];
        let boxes = [old, new].map(|state| state & LVIS_STATEIMAGEMASK);
        let checks = boxes[0] != boxes[1] && !boxes.contains(&0);
        let mut items = self.items.borrow_mut();
        let item = usize::try_from(change.iItem)
            .ok()
            .and_then(|at| items.get_mut(at));
        if asks {
            // True refuses the change.
            let refuses = checks && item.is_some_and(|item| !item.enabled);
            return Notice::Reply(isize::from(refuses));
        }
        if checks {
            let on = boxes[1] == check_image(true);
            if let Some(item) = item
                && item.checked != on
            {
                item.checked = on;
                return Notice::Checked { item: item.key, on };
            }
        } else if (old ^ new) & LVIS_SELECTED != 0 {
            return Notice::Selected;
        }
        Notice::Nothing
    }

    /// Draw a row that is turned off in the color of disabled text.
    fn color(&self, draw: &mut NMLVCUSTOMDRAW) -> u32 {
        match draw.nmcd.dwDrawStage {
            CDDS_PREPAINT => CDRF_NOTIFYITEMDRAW,
            CDDS_ITEMPREPAINT => {
                let at = draw.nmcd.dwItemSpec;
                let off = self
                    .items
                    .borrow()
                    .get(at)
                    .is_some_and(|item| !item.enabled);
                // A contrast theme pairs its selection color with one text
                // color, so the selected row keeps that.
                let selected = self.selected_at() == Some(at);
                if off && !(selected && system_contrast_colors().is_some()) {
                    draw.clrText = dark::off();
                }
                if dark::is_on() {
                    dark::color_row(self.list, draw);
                }
                CDRF_DODEFAULT
            }
            _ => CDRF_DODEFAULT,
        }
    }
}

/// The width of a drop-down list that shows its widest option.
pub(super) fn widest(ruler: &Ruler, options: &[String]) -> i32 {
    let text = options.iter().map(|option| ruler.width(option)).max();
    // The arrow, the borders and the space around the text.
    text.unwrap_or(0) + ruler.x(18)
}

fn check_image(checked: bool) -> u32 {
    // The first image of the list's own boxes is empty, the second checked.
    (if checked { 2 } else { 1 }) << 12
}

/// A list has one line per row.
fn cell(text: &str) -> String {
    text.replace("\r\n", " ").replace(['\r', '\n', '\t'], " ")
}
