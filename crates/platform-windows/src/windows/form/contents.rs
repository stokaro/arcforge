//! The contents of a form window: building the controls of a page, keeping
//! them in line with the form, and scrolling them.

use std::ptr::{null, null_mut};
use std::rc::Rc;

use arcforge_form::{Form, Page, Table};
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Gdi::{RDW_ALLCHILDREN, RDW_ERASE, RDW_INVALIDATE, RedrawWindow};
use windows_sys::Win32::UI::Controls::{EM_SETCUEBANNER, SetScrollInfo};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetFocus, GetKeyState, VK_LBUTTON};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetScrollInfo, IsChild, SB_BOTTOM, SB_LINEDOWN, SB_LINEUP, SB_PAGEDOWN,
    SB_PAGEUP, SB_THUMBPOSITION, SB_THUMBTRACK, SB_TOP, SB_VERT, SCROLLINFO, SIF_PAGE, SIF_POS,
    SIF_RANGE, SIF_TRACKPOS, SM_CXVSCROLL, SPI_GETWHEELSCROLLLINES, SW_ERASE, SW_INVALIDATE,
    SW_SCROLLCHILDREN, ScrollWindowEx, SystemParametersInfoW, WHEEL_DELTA, WM_SETFONT,
};

use super::controls::{Builder, Control, Place};
use super::layout::{Room, button};
use super::rows::{Kind, Part, RowControls, Shape, enable, shape, texts};
use super::session::{ACCEPT, CLOSE, PAGES, ROWS, Session};
use super::table::{TableControls, widest};

/// The number of lines that stands for a page, from winuser.h.
const WHEEL_PAGESCROLL: u32 = u32::MAX;

/// What the pane shows.
#[derive(Clone)]
pub(super) enum Shown {
    Page(Rc<Form>, usize),
    Results(Rc<Page>),
}

impl Shown {
    fn page(&self) -> Option<&Page> {
        match self {
            Self::Page(form, page) => form.pages.get(*page),
            Self::Results(page) => Some(page),
        }
    }

    /// A page is a place of its own: another one starts at its top.
    fn place(&self) -> Option<usize> {
        match self {
            Self::Page(_, page) => Some(*page),
            Self::Results(_) => None,
        }
    }
}

/// The controls in the pane and what they were made for.
#[derive(Default)]
pub(super) struct Rows {
    place: Option<usize>,
    /// The page is one table that fills the window.
    pub(super) table_window: bool,
    shape: Vec<Shape>,
    pub(super) controls: Vec<RowControls>,
}

impl Rows {
    /// The row and the part that `control` is.
    pub(super) fn find(&self, control: Control) -> Option<(&RowControls, Part)> {
        self.controls.iter().find_map(|row| {
            let parts = row.parts();
            let (part, _) = parts.iter().find(|(_, one)| *one == control)?;
            Some((row, *part))
        })
    }

    pub(super) fn tables(&self) -> impl Iterator<Item = (&RowControls, &TableControls)> {
        self.controls.iter().filter_map(|row| match &row.kind {
            Kind::Table(table) => Some((row, &**table)),
            _ => None,
        })
    }
}

/// What the user had in controls that new ones replace.
#[derive(Default)]
struct Kept {
    focus: Option<(u16, Part)>,
    /// The first visible row of each table that was not at its start.
    tops: Vec<(u16, u32)>,
}

/// The text field that the user is in.
struct Typed {
    row: u16,
    text: String,
    /// What the workspace knows, or has been told.
    known: String,
    selection: [u32; 2],
}

impl Session<'_> {
    /// Show a new form. What the user is doing stays as it is.
    pub(super) fn take(&self, form: Form) -> Result<(), String> {
        self.flush_selections();
        let brief = form.brief().is_some();
        let switching = self.form().brief().is_some() != brief;
        let before = *self.page.borrow().latest();
        self.page.borrow_mut().follow(form.page);
        let navigates = *self.page.borrow().latest() != before;
        if navigates && !form.is_table() {
            // The workspace opened another page, so the results give way.
            let _quiet = self.quiet();
            self.search.get().set_text("");
        }
        self.form.replace(Rc::new(form));
        self.refresh()?;
        if switching {
            self.center(true);
            // While the pane held WM_SETREDRAW its old rectangle was
            // hidden from Windows. Repaint the exposed dialog background
            // too, including the space beside the list of pages.
            Control(self.dialog.get()).repaint_all();
            if brief {
                self.focus_first();
            }
        }
        Ok(())
    }

    /// Bring the window in line with the form and the search text.
    pub(super) fn refresh(&self) -> Result<(), String> {
        let _quiet = self.quiet();
        let form = self.form();
        let accept = self.accept_key();
        let query = self.search.get().text();
        let page = *self.page.borrow().latest();
        let searches = form.pages.len() > 1 && !query.trim().is_empty();
        let shown = if searches {
            Shown::Results(Rc::new(form.results(&query)))
        } else {
            Shown::Page(Rc::clone(&form), page)
        };
        let mut moves = self.refresh_frame(&form, (!searches).then_some(page));
        moves |= self.refresh_steps(&form, page);

        let nothing = Page::default();
        let contents = shown.page().unwrap_or(&nothing);
        let table_window = form.is_table();
        let wanted = shape(contents, accept);
        let rows = self.rows();
        let other = self.stale.get()
            || rows.place != shown.place()
            || rows.table_window != table_window
            || rows.shape != wanted;
        // New controls would end the unfinished text of an input method.
        self.held
            .set(other && rows.place == shown.place() && self.composes());
        if self.held.get() {
            return Ok(());
        }
        self.stale.set(false);
        let answered = self.is_answered();
        let pane = Control(self.pane.get());
        let mut kept = None;
        if other {
            pane.hold(true);
            kept = Some(self.build(contents, shown.place(), table_window, wanted)?);
            moves = true;
        }
        let rows = self.rows();
        let texts = texts(
            contents,
            accept,
            form.assistant.as_ref(),
            form.detail_button().map(|(title, _)| title),
        );
        let filter = if table_window { query.as_str() } else { "" };
        {
            let ruler = self.ruler();
            for ((row, controls), texts) in contents.rows.iter().zip(&rows.controls).zip(&texts) {
                moves |= controls.sync(row, texts, filter, accept, answered, &ruler);
            }
        }
        self.return_focus();
        self.shown.replace(Some(shown));
        self.query.replace(query);
        self.sync_accept();
        if moves {
            self.arrange();
        }
        if let Some(kept) = kept {
            self.restore(&kept);
            pane.hold(false);
            // SAFETY: Paints the pane and its new controls once.
            unsafe {
                RedrawWindow(
                    pane.0,
                    null(),
                    null_mut(),
                    RDW_ERASE | RDW_INVALIDATE | RDW_ALLCHILDREN,
                )
            };
        }
        Ok(())
    }

    /// The controls around the pane. True when their places may change.
    fn refresh_frame(&self, form: &Form, page: Option<usize>) -> bool {
        let dialog = Control(self.dialog.get());
        dialog.set_text(&form.title);
        let (search, pages) = (self.search.get(), self.pages.get());
        let (has_pages, is_table) = (form.pages.len() > 1, form.is_table());
        let has_steps = form.assistant.is_some();
        let has_search = (has_pages && !has_steps) || is_table;
        let mut moves = search.is_shown() != has_search || pages.0.is_shown() != has_pages;
        search.show(has_search);
        if search.previous().set_text(&form.search_hint) {
            search.send_text(EM_SETCUEBANNER, 1, &form.search_hint);
            moves = true;
        }
        // A screen reader says what was chosen in a step with its name.
        let title = |page: &Page| match has_steps {
            true => format!("{}, {}", page.title, page.state),
            false => page.title.clone(),
        };
        let titles: Vec<String> = form.pages.iter().map(title).collect();
        if *self.titles.borrow() != titles {
            pages.fill(&titles);
            self.titles.replace(titles);
            moves = true;
        }
        pages.0.show(has_pages);
        // No page is selected while the pane shows results, so that a click
        // on any of them, also the last one, goes there.
        pages.select(page);

        if has_steps {
            return moves;
        }
        let (accept, close) = (self.accept.get(), self.close.get());
        moves |= accept.is_shown() != form.accept.is_some();
        accept.show(form.accept.is_some());
        // A window that chooses something can be left without a choice.
        let (default, leave) = match &form.accept {
            Some(choice) => {
                moves |= accept.set_text(&choice.title.replace('&', "&&"));
                (ACCEPT, "Cancel")
            }
            None => (CLOSE, "Close"),
        };
        self.set_default(default);
        moves |= close.set_text(leave);
        moves
    }

    /// Whether an input method has unfinished text in a field of the page.
    fn composes(&self) -> bool {
        // SAFETY: Reads this thread's focus.
        let focus = Control(unsafe { GetFocus() });
        let rows = self.rows();
        let field = rows.find(focus);
        let is_text =
            |(row, part): (&RowControls, Part)| row.typed(part).is_some_and(|_| focus.composes());
        field.is_some_and(is_text)
    }

    /// Make the controls of `page`, without values but for the text that the
    /// user is typing.
    fn build(
        &self,
        page: &Page,
        place: Option<usize>,
        table_window: bool,
        shape: Vec<Shape>,
    ) -> Result<Kept, String> {
        let before = self.rows();
        // SAFETY: Reads this thread's focus.
        let focus = Control(unsafe { GetFocus() });
        let kept = Kept {
            focus: before.find(focus).map(|(row, part)| (row.key, part)),
            tops: before
                .tables()
                .filter_map(|(row, table)| Some((row.key, table.top_key()?)))
                .collect(),
        };
        let answered = self.is_answered();
        let typed = before.find(focus).and_then(|(row, part)| {
            Some(Typed {
                row: row.key,
                text: focus.text(),
                known: row.typed(part)?.borrow().clone(),
                selection: focus.selection(),
            })
        });

        let password = |rows: &Rows| {
            rows.controls.iter().find_map(|row| match &row.kind {
                Kind::Password(password) => Some(password.keep()),
                _ => None,
            })
        };
        if let Some(kept) = password(&before) {
            self.kept_password.replace(kept);
            let has_fields = |row: &arcforge_form::Row| {
                matches!(row.control, arcforge_form::Control::NewPassword(_))
            };
            if before.place == place && !page.rows.iter().any(has_fields) {
                // The user wants no password anymore.
                self.kept_password.take();
            }
        }

        self.rows.replace(Rc::default());
        let pane = Control(self.pane.get());
        if before.table_window {
            for (_, table) in before.tables() {
                if table.filter.exists() {
                    table.filter.previous().destroy();
                    table.filter.destroy();
                }
            }
        }
        for child in pane.children() {
            child.destroy();
        }
        if before.place != place {
            self.scroll.set(0);
        }

        let builder = |parent, next_id| Builder {
            parent,
            font: self.font.get(),
            next_id,
            dark: self.dark.get(),
            failure: None,
        };
        let mut in_pane = builder(pane.0, ROWS);
        let mut in_frame = builder(self.dialog.get(), PAGES + 1);
        let accept = self.accept_key();
        let mut controls = Vec::new();
        let form = self.form();
        let texts = texts(
            page,
            accept,
            form.assistant.as_ref(),
            form.detail_button().map(|(title, _)| title),
        );
        for (row, texts) in page.rows.iter().zip(&texts) {
            let frame = table_window.then_some(&mut in_frame);
            let built = RowControls::build(&mut in_pane, frame, row, texts, accept);
            match &built.kind {
                Kind::Heading => {
                    built.label.send(WM_SETFONT, self.bold.get() as usize, 0);
                }
                Kind::Password(password) => password.restore(&self.kept_password.take()),
                Kind::Table(table) if table_window && table.filter.exists() => {
                    let label = table.filter.previous();
                    label.order_after(self.search.get());
                    table.filter.order_after(label);
                }
                _ => {}
            }
            let field = match &built.kind {
                Kind::Table(table) => (table.search, built.typed(Part::Search)),
                _ => (built.control, built.typed(Part::Main)),
            };
            if let (field, Some(known)) = field
                && let Some(typed) = typed.as_ref().filter(|one| one.row == row.key)
            {
                // The form does not know this text yet.
                if !answered || typed.text != typed.known {
                    known.replace(typed.known.clone());
                    field.set_text(&typed.text);
                }
                self.focus(field);
                if field.text() == typed.text {
                    field.select(typed.selection);
                }
            }
            controls.push(built);
        }
        self.rows.replace(Rc::new(Rows {
            place,
            table_window,
            shape,
            controls,
        }));
        in_pane.failure.or(in_frame.failure).map_or(Ok(kept), Err)
    }

    /// Return to the control and the rows that the user was at.
    fn restore(&self, kept: &Kept) {
        let rows = self.rows();
        for (row, table) in rows.tables() {
            let selected = *table.selection.borrow().latest();
            table.select(selected, true);
            if let Some((_, top)) = kept.tops.iter().find(|(key, _)| *key == row.key) {
                table.reveal_top(*top);
            }
        }
        let Some((key, part)) = kept.focus else {
            return;
        };
        let row = rows.controls.iter().find(|row| row.key == key);
        let parts = row.map(RowControls::parts).unwrap_or_default();
        let same = parts.iter().find(|(one, _)| *one == part).or(parts.first());
        match same {
            Some((_, control)) if control.is_enabled() => {
                if !control.has_focus() {
                    self.focus(*control);
                }
                self.reveal(*control);
            }
            _ => self.focus_first(),
        }
    }

    /// Run `act` for every table on screen and what the form says about it.
    pub(super) fn each_table(&self, mut act: impl FnMut(&RowControls, &TableControls, &Table)) {
        let rows = self.rows();
        let shown = self.shown.borrow().clone();
        let Some(page) = shown.as_ref().and_then(Shown::page) else {
            return;
        };
        for (row, controls) in page.rows.iter().zip(&rows.controls) {
            if let (arcforge_form::Control::Table(table), Kind::Table(list)) =
                (&row.control, &controls.kind)
            {
                act(controls, list, table);
            }
        }
    }

    /// Put every control in its place for the size of the window.
    pub(super) fn arrange(&self) {
        let pane = Control(self.pane.get());
        let dialog = self.dialog.get();
        let shown = self.shown.borrow().clone();
        let Some(page) = shown.as_ref().and_then(Shown::page) else {
            return;
        };
        let _quiet = self.quiet();
        let form = self.form();
        let rows = self.rows();
        let ruler = self.ruler();
        let mut client = RECT::default();
        // SAFETY: Reads the size of this thread's window and system metrics.
        let bar = unsafe {
            GetClientRect(dialog, &raw mut client);
            GetSystemMetricsForDpi(SM_CXVSCROLL, GetDpiForWindow(dialog))
        };
        let [width, height] = [client.right, client.bottom];
        let [edge_x, edge_y] = [ruler.x(7), ruler.y(7)];
        let mut places = Vec::new();
        let mut put = |control: Control, at: [i32; 2], size: [i32; 2], drops: bool| {
            places.push(Place {
                control,
                parent: dialog,
                at,
                size,
                drops,
            });
        };

        let is_assistant = form.assistant.is_some();
        // The default button and the way out, at the lower right.
        let (accept, close) = (self.accept.get(), self.close.get());
        let size = button(&ruler, &close.text(), width);
        let mut right = width - edge_x - size[0];
        let mut bottom = height - edge_y - size[1];
        put(close, [right, bottom], size, false);
        if let Some(choice) = &form.accept {
            let size = button(&ruler, &choice.title, right - edge_x);
            right -= ruler.x(4) + size[0];
            put(accept, [right, bottom], size, false);
        }
        if is_assistant {
            // Back and Next belong together, and so do the two that end it.
            let gaps = [
                (accept, 4),
                (self.steps.next.get(), 7),
                (self.steps.back.get(), 4),
            ];
            for (control, gap) in gaps {
                if !control.is_shown() {
                    continue;
                }
                let size = button(&ruler, &control.text(), right - edge_x);
                right -= ruler.x(gap) + size[0];
                put(control, [right, bottom], size, false);
            }
            let status = self.steps.status.get();
            let room = (right - ruler.x(7) - edge_x).max(1);
            let tall = ruler.height(&status.text(), room, false);
            let tall = tall.clamp(ruler.line(), 2 * ruler.line());
            let top = bottom + (size[1] - tall) / 2;
            put(
                status,
                [edge_x, top.max(bottom - edge_y / 2)],
                [room, tall],
                false,
            );
        }
        bottom -= edge_y;

        let field = ruler.line() + ruler.y(4);
        let mut origin = [edge_x, edge_y];
        if form.pages.len() > 1 {
            let widest = form.pages.iter().map(|page| ruler.width(&page.title)).max();
            let side = (widest.unwrap_or(0) + bar)
                .max(ruler.width(&form.search_hint))
                .saturating_add(ruler.x(8))
                .clamp(ruler.x(80), ruler.x(130))
                .min(width / 3);
            let pages = self.pages.get().0;
            if is_assistant {
                let state = form.pages.iter().map(|page| ruler.width(&page.state));
                let side = side.max(state.max().unwrap_or(0) + ruler.x(12));
                let side = side.clamp(ruler.x(110), ruler.x(150)).min(width / 3);
                put(pages, [edge_x, edge_y], [side, bottom - edge_y], false);
                origin[0] += side + ruler.x(10);
                let question = self.steps.question.get();
                let room = (width - edge_x - origin[0]).max(1);
                let tall = ruler.large_height(&question.text(), room, self.large.get());
                put(question, origin, [room, tall], false);
                origin[1] += tall + ruler.y(7);
            } else {
                put(self.search.get(), origin, [side, field], false);
                let top = edge_y + field + ruler.y(4);
                put(pages, [edge_x, top], [side, bottom - top], false);
                origin[0] += side + ruler.x(10);
            }
        } else if rows.table_window {
            let mut search = width - 2 * edge_x;
            let mut tall = field;
            let filter = rows.tables().next().map(|(_, table)| table.filter);
            if let Some(filter) = filter.filter(|filter| filter.exists()) {
                let mut wanted = 0;
                self.each_table(|_, _, table| wanted = widest(&ruler, &table.filters));
                let size = wanted.max(ruler.x(80)).min(search / 2);
                search -= size + ruler.x(4);
                let at = [edge_x + search + ruler.x(4), edge_y];
                put(filter, at, [size, ruler.y(140)], true);
                tall = tall.max(filter.height());
            }
            put(self.search.get(), origin, [search, tall], false);
            origin[1] += tall + ruler.y(4);
        }
        let room = [
            (width - edge_x - origin[0]).max(1),
            (bottom - origin[1]).max(1),
        ];
        put(pane, origin, room, false);
        for place in places {
            place.apply();
        }

        let mut space = Room {
            ruler: &ruler,
            pane: pane.0,
            width: room[0],
            height: room[1],
            accept: self.accept_key(),
            table_window: rows.table_window,
            spare: 0,
        };
        let mut arranged = space.arrange_filled(page, &rows.controls);
        if arranged.height > room[1] {
            space.width = (room[0] - bar - ruler.x(4)).max(1);
            arranged = space.arrange_filled(page, &rows.controls);
        }
        self.content.set(arranged.height);
        self.line.set(ruler.y(10));
        self.scroll
            .set(self.scroll.get().min(arranged.height - room[1]).max(0));
        self.show_scroll(room[1]);
        for mut place in arranged.places {
            place.at[1] -= self.scroll.get();
            place.apply();
        }
        if form.pages.len() > 1 {
            self.pages.get().fit(&ruler, is_assistant);
        }
        for (_, table) in rows.tables() {
            table.fit();
            table.fit_detail(&ruler);
            table.center_empty(&ruler);
        }
    }

    // Scrolling.

    fn pane_height(&self) -> i32 {
        Control(self.pane.get()).height()
    }

    fn show_scroll(&self, page: i32) {
        let info = SCROLLINFO {
            cbSize: size_of::<SCROLLINFO>() as u32,
            fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
            nMin: 0,
            nMax: (self.content.get() - 1).max(0),
            nPage: page.max(0) as u32,
            nPos: self.scroll.get(),
            nTrackPos: 0,
        };
        // SAFETY: Reads the initialized structure during the call.
        unsafe { SetScrollInfo(self.pane.get(), SB_VERT, &raw const info, 1) };
    }

    /// Scroll so that the contents start at `top`, as far as they go.
    pub(super) fn scroll_to(&self, top: i32) {
        let height = self.pane_height();
        let top = top.min(self.content.get() - height).max(0);
        let before = self.scroll.replace(top);
        if top == before {
            return;
        }
        self.show_scroll(height);
        // SAFETY: Moves the pane's pixels and its controls together.
        unsafe {
            ScrollWindowEx(
                self.pane.get(),
                0,
                before - top,
                null(),
                null(),
                null_mut(),
                null_mut(),
                SW_SCROLLCHILDREN | SW_INVALIDATE | SW_ERASE,
            )
        };
    }

    /// Handle a command of the scroll bar.
    pub(super) fn scroll_by_bar(&self, command: i32) {
        let page = self.pane_height() - self.line.get();
        let now = self.scroll.get();
        self.scroll_to(match command {
            SB_LINEUP => now - self.line.get(),
            SB_LINEDOWN => now + self.line.get(),
            SB_PAGEUP => now - page,
            SB_PAGEDOWN => now + page,
            SB_TOP => 0,
            SB_BOTTOM => i32::MAX,
            SB_THUMBTRACK | SB_THUMBPOSITION => {
                let mut info = SCROLLINFO {
                    cbSize: size_of::<SCROLLINFO>() as u32,
                    fMask: SIF_TRACKPOS,
                    ..SCROLLINFO::default()
                };
                // SAFETY: Fills the structure, which states its size.
                unsafe { GetScrollInfo(self.pane.get(), SB_VERT, &raw mut info) };
                info.nTrackPos
            }
            _ => return,
        });
    }

    /// Scroll by the movement of a mouse wheel.
    pub(super) fn scroll_by_wheel(&self, delta: i32) {
        let mut lines = 3_u32;
        // SAFETY: Writes one number.
        unsafe { SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, (&raw mut lines).cast(), 0) };
        let notch = if lines == WHEEL_PAGESCROLL {
            self.pane_height() - self.line.get()
        } else {
            i32::try_from(lines).unwrap_or(3) * self.line.get()
        };
        // A touchpad sends many movements that are less than a pixel each.
        let moved = self.wheel.get() + delta * notch;
        self.wheel.set(moved % WHEEL_DELTA as i32);
        self.scroll_to(self.scroll.get() - moved / WHEEL_DELTA as i32);
    }

    /// Scroll a control that got the keyboard focus into view, with its label
    /// and explanation where they fit.
    pub(super) fn reveal(&self, control: Control) {
        let pane = self.pane.get();
        // A control under a pressed mouse button is in view, and must not
        // move away from the pointer before the button is released.
        // SAFETY: Reads the window tree and the state of the mouse button.
        if unsafe { IsChild(pane, control.0) == 0 || GetKeyState(i32::from(VK_LBUTTON)) < 0 } {
            return;
        }
        let height = self.pane_height();
        let rows = self.rows();
        let own = control.rect(pane);
        let (mut top, mut bottom) = (own.top, own.bottom);
        if let Some((row, _)) = rows.find(control)
            && !matches!(row.kind, Kind::Table(_))
        {
            for part in [row.label, row.detail] {
                if part.exists() && part.is_shown() {
                    let rect = part.rect(pane);
                    top = top.min(rect.top);
                    bottom = bottom.max(rect.bottom);
                }
            }
            // The short form adds both edits below the focused checkbox.
            // Keep the checkbox in view too, including on smaller displays.
            if matches!(row.kind, Kind::Toggle(_))
                && self.form().brief().is_some()
                && let Some(last) = rows.controls.iter().find_map(|part| match &part.kind {
                    Kind::Password(password) => Some(password.fields[1]),
                    _ => None,
                })
            {
                let end = last.rect(pane).bottom;
                if end - top <= height {
                    bottom = bottom.max(end);
                }
            }
            if bottom - top > height {
                (top, bottom) = (own.top, own.bottom);
            }
        }
        let scroll = self.scroll.get();
        // The first row brings the heading over it along.
        if top < 0 {
            let first = rows.controls.iter().find(|row| row.control.exists());
            let is_first = first.is_some_and(|row| row.control == control);
            self.scroll_to(if is_first { 0 } else { scroll + top });
        } else if bottom > height {
            self.scroll_to(scroll + (bottom - height).min(top));
        }
    }

    /// Turn the default button on when its table has a row to choose.
    pub(super) fn sync_accept(&self) {
        let Some(key) = self.accept_key() else {
            return;
        };
        self.each_table(|_, list, table| {
            let button = table.buttons.iter().find(|button| button.key == key);
            // The workspace turns the button on and off for the selected
            // row. Until it knows about a new selection, the row decides.
            let allowed =
                list.selection.borrow().waits() || button.is_none_or(|button| button.enabled);
            enable(
                self.accept.get(),
                allowed && list.selected_is_enabled(),
                list.list,
            );
        });
    }
}
