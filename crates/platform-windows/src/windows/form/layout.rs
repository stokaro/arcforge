//! Where the controls of a page go.
//!
//! Distances follow the layout guidelines for Windows dialogs: 7 dialog units
//! between unrelated controls and to the edge, 4 between related ones, push
//! buttons of at least 50 by 14.

use arcforge_form::{Control as Value, Page, Row};
use windows_sys::Win32::Foundation::{HWND, SIZE};
use windows_sys::Win32::UI::Controls::BCM_GETIDEALSIZE;
use windows_sys::Win32::UI::WindowsAndMessaging::BS_TOP;

use super::controls::{Control, Place, Ruler};
use super::password::PasswordControls;
use super::rows::{Kind, RowControls, shown_buttons};
use super::table::{TableControls, widest};

/// The height of a list that shares its page with other rows.
const LIST: i32 = 90;
/// The same for a list with few rows: five of them.
const SHORT_LIST: i32 = 54;
/// The least height of a list that takes what the page leaves.
const LIST_MIN: i32 = 56;
/// The height of the field with a row's full text.
const DETAIL: i32 = 44;
/// The same under a list with few rows, whose texts are short too.
const SHORT_DETAIL: i32 = 28;
/// A slider with its marks.
const SLIDER_HEIGHT: i32 = 18;

/// The controls of a page and the height that they take.
pub(super) struct Arranged {
    pub(super) places: Vec<Place>,
    pub(super) height: i32,
}

/// The room for a page.
pub(super) struct Room<'a> {
    pub(super) ruler: &'a Ruler,
    pub(super) pane: HWND,
    pub(super) width: i32,
    pub(super) height: i32,
    pub(super) accept: Option<u16>,
    /// The table fills the window, and its filter is in the window's frame.
    pub(super) table_window: bool,
    /// What the last list gets more than it needs when rows follow it.
    pub(super) spare: i32,
}

impl Room<'_> {
    /// Arrange a page whose last list takes the height that the rows leave,
    /// also when rows follow it.
    pub(super) fn arrange_filled(&self, page: &Page, rows: &[RowControls]) -> Arranged {
        let is_table = |row: &RowControls| matches!(row.kind, Kind::Table(_));
        let least = self.arrange(page, rows);
        match rows.iter().rposition(is_table) {
            Some(at) if at + 1 < rows.len() && least.height < self.height => {
                let spare = self.height - least.height;
                Room { spare, ..*self }.arrange(page, rows)
            }
            _ => least,
        }
    }

    pub(super) fn arrange(&self, page: &Page, rows: &[RowControls]) -> Arranged {
        let ruler = self.ruler;
        let mut to = Arranged {
            places: Vec::new(),
            height: 0,
        };
        // Labels share one column, and the fields after it start and end at
        // the same place.
        let beside = |row: &&Row| {
            !row.label.is_empty()
                && matches!(
                    row.control,
                    Value::Choice { .. } | Value::Text { .. } | Value::Button { .. }
                )
        };
        let label = page.rows.iter().filter(beside);
        let label = label.map(|row| ruler.width(&row.label)).max();
        let label = label.unwrap_or(0).min(self.width * 2 / 5);
        let field_x = if label == 0 { 0 } else { label + ruler.x(7) };
        let field = self.width - field_x;
        let wanted = page.rows.iter().filter_map(|row| match &row.control {
            Value::Choice { options, .. } => Some(widest(ruler, options)),
            _ => None,
        });
        let wanted = wanted.max().unwrap_or(0).max(ruler.x(150)).min(field);

        let last_table = rows
            .iter()
            .rposition(|row| matches!(row.kind, Kind::Table(_)));
        let mut after_toggle = false;
        for (index, (row, controls)) in page.rows.iter().zip(rows).enumerate() {
            let toggle = matches!(row.control, Value::Toggle(_));
            if index > 0 {
                to.height += ruler.y(match row.control {
                    Value::Heading => 11,
                    Value::Toggle(_) if after_toggle => 4,
                    _ => 7,
                });
            }
            after_toggle = toggle && row.detail.is_empty();
            match &controls.kind {
                Kind::Heading => {
                    let height = ruler.height(&row.label, self.width, true);
                    self.put(&mut to, controls.label, 0, [self.width, height]);
                    to.height += height;
                }
                Kind::Toggle(_) => {
                    let indent = self.toggle(&mut to, row, controls.control);
                    self.explain(&mut to, row, controls, indent);
                }
                Kind::Choice { .. } | Kind::Text(_) => {
                    let drops = matches!(controls.kind, Kind::Choice { .. });
                    let height = if drops {
                        controls.control.height()
                    } else {
                        ruler.line() + ruler.y(4)
                    };
                    // A text can be longer than any option.
                    let size = [if drops { wanted } else { field }, height];
                    let top = to.height;
                    self.labeled(&mut to, row, controls, [label, field_x], size, drops);
                    if let Kind::Choice {
                        previews: Some(samples),
                        ..
                    } = &controls.kind
                        && row.icon_choices.is_some_and(|choices| !choices.is_empty())
                    {
                        let gap = ruler.x(5);
                        let side = samples.size(controls.control, (field - 2 * gap) / 3);
                        let left = self.width - (3 * side + 2 * gap);
                        let beside = field_x + wanted + gap <= left;
                        // Wrap the explanation before the samples. In a narrow
                        // pane keep the whole field and move the samples below.
                        let prose = Room {
                            width: if beside { left - gap } else { self.width },
                            ..*self
                        };
                        prose.explain(&mut to, row, controls, field_x);
                        let (x, y) = if beside {
                            (left, top + (to.height - top - side).max(0) / 2)
                        } else {
                            (field_x, to.height + ruler.y(4))
                        };
                        let bottom = to.height.max(y + side);
                        to.height = y;
                        for (i, &icon) in samples.slots.iter().enumerate() {
                            self.put(&mut to, icon, x + i as i32 * (side + gap), [side; 2]);
                        }
                        to.height = bottom;
                    } else {
                        self.explain(&mut to, row, controls, field_x);
                    }
                }
                Kind::Button => {
                    let Value::Button { title } = &row.control else {
                        continue;
                    };
                    let x = if row.label.is_empty() { 0 } else { field_x };
                    let size = button(ruler, title, self.width - x);
                    self.labeled(&mut to, row, controls, [label, x], size, false);
                    self.explain(&mut to, row, controls, x);
                }
                Kind::Table(table) => {
                    let last = index + 1 == rows.len();
                    let spare = if last_table == Some(index) {
                        self.spare
                    } else {
                        0
                    };
                    self.table(&mut to, row, controls, table, last, spare);
                }
                Kind::Radio { options, .. } => self.radio(&mut to, row, options),
                Kind::Scale { value, ends, .. } => {
                    self.scale(&mut to, row, controls, *value, *ends);
                }
                Kind::Disclosure(_) => {
                    let size = button(ruler, &row.label, self.width);
                    self.put(&mut to, controls.control, 0, size);
                    to.height += size[1];
                }
                Kind::Note { symbol } => {
                    let view = symbol.as_ref().map(|symbol| symbol.view);
                    self.note(&mut to, row, controls, view);
                }
                Kind::Password(password) => self.password(&mut to, row, controls, password),
            }
        }
        to
    }

    fn put(&self, to: &mut Arranged, control: Control, x: i32, size: [i32; 2]) {
        to.places.push(Place {
            control,
            parent: self.pane,
            at: [x, to.height],
            size,
            drops: false,
        });
    }

    /// A drop-down list. Its window is as tall as the open list.
    fn drop_down(&self, to: &mut Arranged, control: Control, x: i32, width: i32) {
        self.put(to, control, x, [width, self.ruler.y(140)]);
        if let Some(place) = to.places.last_mut() {
            place.drops = true;
        }
    }

    /// A check box as wide as its title. Returns where the title starts.
    fn toggle(&self, to: &mut Arranged, row: &Row, control: Control) -> i32 {
        self.titled(to, &row.label, control)
    }

    /// A check box or a radio button with `title`.
    fn titled(&self, to: &mut Arranged, title: &str, control: Control) -> i32 {
        self.titled_at(to, title, control, 0)
    }

    /// The same at `x`, up to the right edge.
    fn titled_at(&self, to: &mut Arranged, title: &str, control: Control, x: i32) -> i32 {
        let ruler = self.ruler;
        let room = (self.width - x).max(1);
        let text = ruler.width(title);
        let mut ideal = SIZE::default();
        control.send_struct(BCM_GETIDEALSIZE, 0, &mut ideal);
        // The box and the space after it. The same space follows the title.
        let around = (ideal.cx - text).clamp(ruler.x(8), ruler.x(13));
        let indent = around - ruler.x(1);
        let lines = ruler.height(title, room - around, false);
        let one_line = lines <= ruler.line();
        // The box belongs to the first line of a title.
        let top = if one_line { 0 } else { BS_TOP as u32 };
        control.set_style(control.style() & !(BS_TOP as u32) | top);
        let height = lines
            .max(ruler.y(10))
            .max(if one_line { ideal.cy } else { 0 });
        let width = (text + around + ruler.x(2)).min(room);
        self.put(to, control, x, [width, height]);
        to.height += height;
        indent
    }

    /// A label and the field or button after it, centered on the same line.
    fn labeled(
        &self,
        to: &mut Arranged,
        row: &Row,
        controls: &RowControls,
        [label, x]: [i32; 2],
        [width, height]: [i32; 2],
        drops: bool,
    ) {
        let mut below = height;
        if controls.label.exists() && !row.label.is_empty() {
            let offset = ((height - self.ruler.line()) / 2).max(0);
            let lines = self.ruler.height(&row.label, label, false);
            self.put(to, controls.label, 0, [label, lines]);
            if let Some(place) = to.places.last_mut() {
                place.at[1] += offset;
            }
            below = below.max(offset + lines);
        }
        if drops {
            self.drop_down(to, controls.control, x, width);
        } else {
            self.put(to, controls.control, x, [width, height]);
        }
        to.height += below;
    }

    /// Radio buttons under each other, each with its line.
    fn radio(&self, to: &mut Arranged, row: &Row, options: &[(Control, Control)]) {
        let Value::Radio { options: texts, .. } = &row.control else {
            return;
        };
        for (at, ((button, detail), text)) in options.iter().zip(texts).enumerate() {
            if at > 0 {
                to.height += self.ruler.y(5);
            }
            let indent = self.titled(to, &text.title, *button);
            if !text.detail.is_empty() {
                let height = self.ruler.height(&text.detail, self.width - indent, false);
                self.put(to, *detail, indent, [self.width - indent, height]);
                to.height += height;
            }
        }
    }

    /// A slider over the whole width: its label and the name of its stop
    /// over it, what the ends mean and the explanation under it.
    fn scale(
        &self,
        to: &mut Arranged,
        row: &Row,
        controls: &RowControls,
        value: Control,
        ends: [Control; 2],
    ) {
        let ruler = self.ruler;
        let half = self.width / 2;
        let line = ruler.line();
        self.put(to, controls.label, 0, [half, line]);
        self.put(to, value, self.width - half, [half, line]);
        to.height += line + ruler.y(2);
        let height = ruler.y(SLIDER_HEIGHT);
        self.put(to, controls.control, 0, [self.width, height]);
        to.height += height;
        self.put(to, ends[0], 0, [half, line]);
        self.put(to, ends[1], self.width - half, [half, line]);
        to.height += line + ruler.y(2);
        self.explain(to, row, controls, 0);
    }

    /// A text with the way out at its right.
    fn note(&self, to: &mut Arranged, row: &Row, controls: &RowControls, symbol: Option<Control>) {
        let ruler = self.ruler;
        // The small icon of the system, which grows with the display as the
        // text does.
        let icon = ruler.y(10);
        let indent = symbol.map_or(0, |_| icon + ruler.x(4));
        let size = match &row.control {
            Value::Note {
                button: Some(title),
                ..
            } => Some(button(ruler, title, self.width / 2)),
            _ => None,
        };
        let taken = size.map_or(0, |size| size[0] + ruler.x(7));
        let room = (self.width - indent - taken).max(1);
        let text = ruler.height(&row.label, room, false);
        let detail = match row.detail.is_empty() {
            true => 0,
            false => ruler.y(2) + ruler.height(&row.detail, room, false),
        };
        let height = (text + detail)
            .max(size.map_or(0, |size| size[1]))
            .max(symbol.map_or(0, |_| icon));
        let top = to.height;
        let middle = |inner: i32| top + (height - inner) / 2;
        if let Some(symbol) = symbol {
            to.height = middle(icon);
            self.put(to, symbol, 0, [icon, icon]);
        }
        if let Some(size) = size {
            to.height = middle(size[1]);
            self.put(to, controls.control, self.width - size[0], size);
        }
        to.height = middle(text + detail);
        self.put(to, controls.label, indent, [room, text]);
        if detail > 0 {
            to.height += text + ruler.y(2);
            self.put(to, controls.detail, indent, [room, detail - ruler.y(2)]);
        }
        to.height = top + height;
    }

    /// The two fields for a new password with their names, the line that
    /// says whether they are the same, and what belongs to both.
    fn password(
        &self,
        to: &mut Arranged,
        row: &Row,
        controls: &RowControls,
        password: &PasswordControls,
    ) {
        let ruler = self.ruler;
        let Value::NewPassword(form) = &row.control else {
            return;
        };
        let names = [&form.field, &form.repeat];
        let label = names.map(|name| ruler.width(name)).into_iter().max();
        let label = label.unwrap_or(0).min(self.width * 2 / 5);
        let x = label + ruler.x(7);
        let field = (self.width - x).min(ruler.x(180));
        let height = ruler.line() + ruler.y(4);
        for (at, name) in names.into_iter().enumerate() {
            let lines = ruler.height(name, label, false);
            let top = to.height;
            to.height += (height - ruler.line()) / 2;
            self.put(to, password.names[at], 0, [label, lines]);
            to.height = top;
            self.put(to, password.fields[at], x, [field, height]);
            to.height += height.max((height - ruler.line()) / 2 + lines) + ruler.y(4);
        }
        // The line keeps its place while it is empty.
        self.put(to, password.line, x, [field, ruler.line()]);
        to.height += ruler.line() + ruler.y(3);
        let suggest = button(ruler, &form.suggest, field);
        self.put(to, password.suggest, x + field - suggest[0], suggest);
        let top = to.height;
        let room = Room {
            width: x + field - suggest[0] - ruler.x(4),
            ..*self
        };
        to.height += (suggest[1] - ruler.y(10)).max(0) / 2;
        room.titled_at(to, &form.reveal, password.reveal, x);
        to.height = to.height.max(top + suggest[1]);
        if !row.detail.is_empty() {
            to.height += ruler.y(2);
            self.explain(to, row, controls, x);
        }
    }

    /// The line of explanation under a control.
    fn explain(&self, to: &mut Arranged, row: &Row, controls: &RowControls, x: i32) {
        if !row.detail.is_empty() {
            to.height += self.ruler.y(2);
            let height = self.explanation(row, x);
            self.put(to, controls.detail, x, [self.width - x, height]);
            to.height += height;
        }
    }

    fn explanation(&self, row: &Row, x: i32) -> i32 {
        self.ruler.height(&row.detail, self.width - x, false)
    }

    fn table(
        &self,
        to: &mut Arranged,
        row: &Row,
        controls: &RowControls,
        table: &TableControls,
        last: bool,
        spare: i32,
    ) {
        let ruler = self.ruler;
        let Value::Table(contents) = &row.control else {
            return;
        };
        if !self.table_window && !row.label.is_empty() {
            let height = ruler.height(&row.label, self.width, false);
            self.put(to, controls.label, 0, [self.width, height]);
            to.height += height + ruler.y(3);
        }
        if table.search.exists() {
            // One line, as in a window that is a table.
            let mut width = self.width;
            let mut height = ruler.line() + ruler.y(4);
            if table.filter.exists() {
                let filter = widest(ruler, &contents.filters).max(ruler.x(80));
                let filter = filter.min(self.width / 2);
                width -= filter + ruler.x(4);
                height = height.max(table.filter.height());
                self.drop_down(to, table.filter, width + ruler.x(4), filter);
            }
            self.put(to, table.search, 0, [width, height]);
            to.height += height + ruler.y(4);
        } else if table.filter.exists() && !self.table_window {
            let width = widest(ruler, &contents.filters).max(ruler.x(80));
            self.drop_down(to, table.filter, 0, width.min(self.width));
            to.height += table.filter.height() + ruler.y(4);
        }

        // The buttons under the list, in as many lines as they need.
        let gap = ruler.x(4);
        let mut buttons: Vec<([i32; 2], [i32; 2])> = Vec::new();
        let (mut x, mut y, mut line) = (0, 0, 0);
        for one in shown_buttons(contents, self.accept) {
            let size = button(ruler, &one.title, self.width);
            if x > 0 && x + size[0] > self.width {
                (x, y, line) = (0, y + line + gap, 0);
            }
            buttons.push(([x, y], size));
            x += size[0] + gap;
            line = line.max(size[1]);
        }
        let buttons_height = if buttons.is_empty() {
            0
        } else {
            y + line + ruler.y(4)
        };
        let explanation = if !row.detail.is_empty() {
            self.explanation(row, 0) + ruler.y(4)
        } else {
            0
        };
        let has_detail = table.detail.exists();
        let detail_gap = if has_detail { ruler.y(4) } else { 0 };

        // The last row takes the rest of the page. A row's full text gets a
        // third of what it shares with the list.
        let under = buttons_height + explanation + detail_gap;
        let shared = if contents.short { SHORT_LIST } else { LIST };
        let text = if contents.short { SHORT_DETAIL } else { DETAIL };
        let (mut list, mut detail) = (
            ruler.y(shared) + spare,
            table.whole_lines(ruler, ruler.y(text)),
        );
        if last {
            let rest = self.height - to.height - under;
            if has_detail {
                detail = table.whole_lines(ruler, rest / 3).max(detail);
                list = ruler.y(LIST_MIN).max(rest - detail);
            } else {
                list = ruler.y(LIST_MIN).max(rest);
            }
        }
        // The text of an empty list covers everything inside the border and
        // under the column titles, with the lines between the columns.
        let [edge_x, edge_y] = table.list.border();
        let header = edge_y + table.header_height();
        let size = [self.width - 2 * edge_x, (list - header - edge_y).max(0)];
        self.put(to, table.empty, edge_x, size);
        if let Some(place) = to.places.last_mut() {
            place.at[1] += header;
        }
        self.put(to, table.list, 0, [self.width, list]);
        to.height += list;
        if has_detail {
            to.height += detail_gap;
            self.put(to, table.detail, 0, [self.width, detail]);
            to.height += detail;
        }
        for ((at, size), (_, control)) in buttons.into_iter().zip(&table.buttons) {
            self.put(to, *control, at[0], size);
            if let Some(place) = to.places.last_mut() {
                place.at[1] += at[1] + ruler.y(4);
            }
        }
        to.height += buttons_height;
        if !row.detail.is_empty() {
            to.height += ruler.y(4);
            let size = [self.width, self.explanation(row, 0)];
            self.put(to, controls.detail, 0, size);
            to.height += size[1];
        }
    }
}

/// The size of a push button with `title`, no wider than `room`.
pub(super) fn button(ruler: &Ruler, title: &str, room: i32) -> [i32; 2] {
    let padding = ruler.x(14);
    let width = (ruler.width(title) + padding).max(ruler.x(50)).min(room);
    let lines = ruler.height(title, width - ruler.x(8), false);
    [width, ruler.y(14).max(lines + ruler.y(6))]
}
