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
}

impl Room<'_> {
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
                    self.table(&mut to, row, controls, table, last);
                }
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
        let ruler = self.ruler;
        let text = ruler.width(&row.label);
        let mut ideal = SIZE::default();
        control.send_struct(BCM_GETIDEALSIZE, 0, &mut ideal);
        // The box and the space after it. The same space follows the title.
        let around = (ideal.cx - text).clamp(ruler.x(8), ruler.x(13));
        let indent = around - ruler.x(1);
        let lines = ruler.height(&row.label, self.width - around, false);
        let one_line = lines <= ruler.line();
        // The box belongs to the first line of a title.
        let top = if one_line { 0 } else { BS_TOP as u32 };
        control.set_style(control.style() & !(BS_TOP as u32) | top);
        let height = lines
            .max(ruler.y(10))
            .max(if one_line { ideal.cy } else { 0 });
        let width = (text + around + ruler.x(2)).min(self.width);
        self.put(to, control, 0, [width, height]);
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
        let (mut list, mut detail) = (ruler.y(shared), table.whole_lines(ruler, ruler.y(DETAIL)));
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
