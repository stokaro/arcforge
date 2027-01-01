//! The rows of a page, as groups of settings under their headings: the
//! label at the left, the control at the right, and the explanation under
//! the label. AppKit has no such container, so this lays its own controls
//! out over plain `NSBox` groups.

use std::cell::RefCell;
use std::rc::Rc;

use arcforge_form::{Accept, Control, Form, FormEvent, Page, Row};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, ProtocolObject};
use objc2::{ClassType, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSBox, NSBoxType, NSButton, NSColor, NSControl, NSControlSize,
    NSControlStateValueOff, NSControlStateValueOn, NSFont, NSLineBreakMode, NSMenuItem,
    NSPopUpButton, NSPopUpButtonCell, NSSearchField, NSSwitch, NSTextField, NSTextInputClient,
    NSTextView, NSTitlePosition, NSView, NSWindow,
};
use objc2_foundation::{MainThreadMarker, NSRange, NSRect, NSSize};

use super::blocks::Block;
use super::host::FormHost;
use super::password::PasswordPane;
use super::table::TablePane;
use super::{rect, tag_of, text};

/// The space around the page, and the width it stops growing at: a label
/// and its control must stay readable as one row.
const MARGIN: f64 = 20.0;
const WIDEST: f64 = 640.0;
/// The space between the edge of a group and what is in it.
pub(super) const INSET: f64 = 10.0;
/// The space over and under the contents of a row.
const ROW_SPACE: f64 = 10.0;
const ROW_LEAST: f64 = 36.0;
const BETWEEN_GROUPS: f64 = 20.0;
const UNDER_HEADING: f64 = 8.0;
const UNDER_LABEL: f64 = 2.0;
/// The least space between a label and its control.
const BESIDE_CONTROL: f64 = 16.0;
/// The share of a row that a control may take, and that a pop-up with long
/// titles may take beside a short label.
const CONTROL_SHARE: f64 = 0.5;
const WIDE_SHARE: f64 = 0.65;
/// The list of a table that shares its page, and the least height of one
/// that takes the rest of the page.
const LIST_HEIGHT: f64 = 200.0;
/// The same for a list with few rows.
const SHORT_LIST_HEIGHT: f64 = 122.0;
/// The last list with its title and buttons gets smaller than this only with
/// the page. The notes of the rows above it take up to three lines.
const LEAST_PANE: f64 = 170.0;
/// The question of an assistant's page: as large as a second title of macOS.
const QUESTION_SIZE: f64 = 17.0;
const UNDER_QUESTION: f64 = 14.0;
/// What a pop-up shows while none of its items is chosen.
const NOT_CHOSEN: &str = "Not Chosen";

/// The views of the page on screen.
pub(super) struct Shown {
    /// The page's position, or None for the results of a search.
    pub(super) place: Option<usize>,
    accept: Option<Accept>,
    /// The question of an assistant's page, over its rows.
    question: Option<Retained<NSTextField>>,
    rows: Vec<RowViews>,
    groups: Vec<Group>,
}

pub(super) enum RowViews {
    Heading(Labels),
    Setting(Box<Setting>),
    Table(Box<TablePane>),
    Block(Box<Block>),
}

/// The surface behind rows that follow each other without a heading.
struct Group {
    rows: std::ops::Range<usize>,
    back: Retained<NSBox>,
    /// One line between each two rows.
    lines: Vec<Retained<NSBox>>,
}

/// A row's label and its explanation. An empty one is hidden.
pub(super) struct Labels {
    title: Retained<NSTextField>,
    detail: Retained<NSTextField>,
}

pub(super) struct Setting {
    key: u16,
    labels: Labels,
    control: ControlView,
}

enum ControlView {
    Toggle(Retained<NSSwitch>),
    Choice {
        button: Retained<NSPopUpButton>,
        options: RefCell<Vec<String>>,
    },
    Button(Retained<NSButton>),
    Text {
        field: Retained<NSTextField>,
        /// What the field said when the form or the user last settled it.
        /// Other text in the field is an edit that has not ended.
        settled: RefCell<String>,
    },
}

/// The view with the keyboard, and the text in it if it is a field.
pub(super) struct Focus {
    pub(super) identifier: String,
    edit: Option<Edit>,
}

struct Edit {
    settled: String,
    typed: String,
    selection: Option<NSRange>,
}

/// The selected option of `row`.
pub(super) fn chosen(row: &Row) -> Option<usize> {
    match &row.control {
        Control::Choice { selected, .. } | Control::Scale { selected, .. } => Some(*selected),
        _ => None,
    }
}

/// Whether the rows of a disclosure are shown.
pub(super) fn is_open(row: &Row) -> bool {
    matches!(row.control, Control::Disclosure(true))
}

impl Shown {
    pub(super) fn new(
        host: &FormHost,
        place: Option<usize>,
        page: &Page,
        form: &Form,
        search: Option<&NSSearchField>,
        document: &NSView,
    ) -> Self {
        let mtm = host.mtm();
        let mut groups: Vec<Group> = Vec::new();
        for (index, row) in page.rows.iter().enumerate() {
            if matches!(row.control, Control::Heading | Control::Table(_))
                || !Block::is_grouped(&row.control)
            {
                continue;
            }
            match groups.last_mut().filter(|group| group.rows.end == index) {
                Some(group) => {
                    group.rows.end += 1;
                    group.lines.push(line(mtm));
                }
                None => groups.push(Group {
                    rows: index..index + 1,
                    back: back(mtm),
                    lines: Vec::new(),
                }),
            }
        }
        for group in &groups {
            document.addSubview(&group.back);
            for line in &group.lines {
                document.addSubview(line);
            }
        }
        let rows = page
            .rows
            .iter()
            .map(|row| match &row.control {
                Control::Heading => {
                    let labels = Labels::new(mtm);
                    labels.make_heading();
                    labels.add_to(document);
                    RowViews::Heading(labels)
                }
                Control::Table(table) => {
                    let pane = TablePane::new(host, row, table, form.accept.as_ref(), search);
                    for view in pane.views() {
                        document.addSubview(&view);
                    }
                    RowViews::Table(Box::new(pane))
                }
                _ => {
                    if let Some(block) = Block::new(host, row) {
                        for view in block.views() {
                            document.addSubview(&view);
                        }
                        return RowViews::Block(Box::new(block));
                    }
                    let setting = Setting::new(host, row);
                    setting.labels.add_to(document);
                    document.addSubview(setting.control.view());
                    RowViews::Setting(Box::new(setting))
                }
            })
            .collect();
        let question = form.assistant.as_ref().map(|_| {
            let label = NSTextField::wrappingLabelWithString(&text(&page.question), mtm);
            label.setSelectable(false);
            label.setFont(Some(&NSFont::boldSystemFontOfSize(QUESTION_SIZE)));
            name_heading(&label);
            document.addSubview(&label);
            label
        });
        Self {
            place,
            accept: form.accept.clone(),
            question,
            rows,
            groups,
        }
    }

    /// Whether these views can show `page` with other values in them.
    pub(super) fn fits(&self, place: Option<usize>, page: &Page, form: &Form) -> bool {
        self.place == place
            && self.accept == form.accept
            && self.rows.len() == page.rows.len()
            && self
                .rows
                .iter()
                .zip(&page.rows)
                .all(|(views, row)| match views {
                    RowViews::Heading(_) => matches!(row.control, Control::Heading),
                    RowViews::Setting(setting) => setting.fits(row),
                    RowViews::Table(pane) => pane.fits(row),
                    RowViews::Block(block) => block.fits(row),
                })
    }

    /// Put the values of `page` in the views. `answered` is false for a form
    /// that is older than a text the user typed. True when one of the views
    /// now needs another size.
    pub(super) fn apply(&self, page: &Page, form: &Form, query: &str, answered: bool) -> bool {
        let mut moved = false;
        let mut above = page.title.as_str();
        if let Some(question) = &self.question
            && question.stringValue().to_string() != page.question
        {
            question.setStringValue(&text(&page.question));
            name_heading(question);
            moved = true;
        }
        for (views, row) in self.rows.iter().zip(&page.rows) {
            moved |= match views {
                RowViews::Block(block) => block.apply(row),
                RowViews::Heading(labels) => labels.apply(row),
                RowViews::Setting(setting) => setting.apply(row, answered),
                RowViews::Table(pane) => {
                    // A heading or a title that already names the table.
                    let named = form.is_table() || row.label == above;
                    pane.apply(row, !named, query, answered)
                }
            };
            above = match row.control {
                Control::Heading => &row.label,
                _ => "",
            };
        }
        moved
    }

    pub(super) fn panes(&self) -> impl Iterator<Item = &TablePane> {
        self.rows.iter().filter_map(|views| match views {
            RowViews::Table(pane) => Some(&**pane),
            _ => None,
        })
    }

    pub(super) fn blocks(&self) -> impl Iterator<Item = &Block> {
        self.rows.iter().filter_map(|views| match views {
            RowViews::Block(block) => Some(&**block),
            _ => None,
        })
    }

    /// The fields for a new password, when they are on this page.
    pub(super) fn password(&self) -> Option<&Rc<PasswordPane>> {
        self.blocks().find_map(Block::password)
    }

    fn settings(&self) -> impl Iterator<Item = &Setting> {
        self.rows.iter().filter_map(|views| match views {
            RowViews::Setting(setting) => Some(&**setting),
            _ => None,
        })
    }

    /// Lay the page out `width` wide over a window part `height` high.
    /// Returns the height the page takes.
    pub(super) fn lay_out(&self, width: f64, height: f64, under_bar: bool) -> f64 {
        // The last list takes what the page leaves, also when rows follow
        // it. Their height is known only after they were laid out once.
        let used = self.lay_out_with(width, height, under_bar, 0.0);
        match self.rows.iter().rposition(is_table) {
            Some(at) if at + 1 < self.rows.len() => {
                let least = self.lay_out_with(width, 0.0, under_bar, 0.0);
                self.lay_out_with(width, height, under_bar, (height - least).max(0.0))
            }
            _ => used,
        }
    }

    /// `spare` is what the last list gets more than its least height when
    /// rows follow it.
    fn lay_out_with(&self, width: f64, height: f64, under_bar: bool, spare: f64) -> f64 {
        let table = self.panes().next().is_some();
        let space = (width - 2.0 * MARGIN).max(0.0);
        let inner = if table { space } else { space.min(WIDEST) };
        let left = ((width - inner) / 2.0).floor();
        // A toolbar over the page brings its own space.
        let mut top = if under_bar { 16.0 } else { MARGIN };
        if let Some(question) = &self.question {
            let height = text_size(question, inner).height;
            place(question, rect(left, top, inner, height));
            top += height + UNDER_QUESTION;
        }
        let last_table = self.rows.iter().rposition(is_table);
        let mut groups = self.groups.iter();
        let mut index = 0;
        while let Some(views) = self.rows.get(index) {
            if index > 0 {
                let after_heading = matches!(self.rows[index - 1], RowViews::Heading(_))
                    || is_disclosure(&self.rows[index - 1]);
                top += if after_heading {
                    UNDER_HEADING
                } else {
                    BETWEEN_GROUPS
                };
            }
            match views {
                RowViews::Heading(labels) => {
                    top = labels.lay_out(left + INSET, top, inner - 2.0 * INSET);
                    index += 1;
                }
                RowViews::Table(pane) => {
                    let last = index + 1 == self.rows.len();
                    let rest = height - top - MARGIN;
                    let tall = if last {
                        rest.max(LEAST_PANE)
                    } else {
                        let list = if pane.short {
                            SHORT_LIST_HEIGHT
                        } else {
                            LIST_HEIGHT
                        };
                        let least = pane.height(list, inner);
                        if last_table == Some(index) {
                            least + spare
                        } else {
                            least
                        }
                    };
                    pane.lay_out(rect(left, top, inner, tall));
                    top += tall;
                    index += 1;
                }
                RowViews::Block(block) if is_disclosure(views) => {
                    top += block.lay_out(left + INSET, top, inner - 2.0 * INSET);
                    index += 1;
                }
                RowViews::Setting(_) | RowViews::Block(_) => {
                    let group = groups.next().expect("each run of settings has a group");
                    top = self.lay_out_group(group, left, top, inner);
                    index = group.rows.end;
                }
            }
        }
        top + MARGIN
    }

    fn lay_out_group(&self, group: &Group, left: f64, top: f64, width: f64) -> f64 {
        let mut bottom = top;
        for (position, views) in self.rows[group.rows.clone()].iter().enumerate() {
            if position > 0 {
                place(
                    &group.lines[position - 1],
                    rect(left + INSET, bottom, width - 2.0 * INSET, 1.0),
                );
            }
            bottom += match views {
                RowViews::Setting(setting) => {
                    setting.lay_out(left + INSET, bottom, width - 2.0 * INSET)
                }
                RowViews::Block(block) => block.lay_out(left + INSET, bottom, width - 2.0 * INSET),
                RowViews::Heading(_) | RowViews::Table(_) => 0.0,
            };
        }
        place(&group.back, rect(left, top, width, bottom - top));
        bottom
    }

    /// Take the views off the page.
    pub(super) fn remove(&self) {
        for view in self.views() {
            view.removeFromSuperview();
        }
    }

    pub(super) fn views(&self) -> Vec<Retained<NSView>> {
        let mut views: Vec<Retained<NSView>> = Vec::new();
        for group in &self.groups {
            views.push(super::view(&group.back));
            views.extend(group.lines.iter().map(|line| super::view(line)));
        }
        views.extend(self.question.iter().map(|label| super::view(label)));
        for row in &self.rows {
            match row {
                RowViews::Block(block) => views.extend(block.views()),
                RowViews::Heading(labels) => views.extend(labels.views()),
                RowViews::Setting(setting) => {
                    views.extend(setting.labels.views());
                    views.push(super::view(setting.control.view()));
                }
                RowViews::Table(pane) => views.extend(pane.views()),
            }
        }
        views
    }

    /// The user changed the text of `field`. The event for its row when the
    /// text counts while it is typed.
    pub(super) fn type_text(&self, field: &NSTextField, form: &Form) -> Option<FormEvent> {
        self.settings()
            .find(|setting| setting.is(field))
            .filter(|setting| form.is_live(setting.key))?
            .take_edit()
    }

    /// The user left `field`. The event for its row when the text changed;
    /// otherwise the field shows the form's value again.
    pub(super) fn end_edit(
        &self,
        field: &NSTextField,
        form: &Form,
        answered: bool,
    ) -> Option<FormEvent> {
        let setting = self.settings().find(|setting| setting.is(field))?;
        setting.take_edit().or_else(|| {
            if let Some(row) = form.row(setting.key) {
                setting.apply(row, answered);
            }
            None
        })
    }

    /// Whether an input method has unfinished text in a field of the page.
    pub(super) fn composes(&self) -> bool {
        let texts = self
            .settings()
            .filter_map(|setting| match &setting.control {
                ControlView::Text { field, .. } => field.currentEditor(),
                _ => None,
            });
        let searches = self
            .panes()
            .filter_map(|pane| pane.own_field()?.currentEditor());
        texts.chain(searches).any(|editor| {
            editor
                .downcast_ref::<NSTextView>()
                .is_some_and(|editor| editor.hasMarkedText())
        })
    }

    /// The events of the text fields whose edit has not ended. The edits
    /// count as settled from here on.
    pub(super) fn unfinished_edits(&self) -> Vec<FormEvent> {
        self.settings().filter_map(Setting::take_edit).collect()
    }

    /// Give the field its text from before the edit. False when there was
    /// no edit.
    pub(super) fn take_edit_back(&self, control: &NSControl) -> bool {
        self.settings()
            .find(|setting| setting.is(control))
            .is_some_and(|setting| match &setting.control {
                ControlView::Text { field, settled } => {
                    let settled = settled.borrow();
                    let edited = field.stringValue().to_string() != *settled;
                    if edited {
                        field.setStringValue(&text(&settled));
                    }
                    edited
                }
                _ => false,
            })
    }

    /// The views that take the keyboard.
    fn stops(&self) -> Vec<Retained<NSView>> {
        self.rows
            .iter()
            .flat_map(|views| match views {
                RowViews::Heading(_) => Vec::new(),
                RowViews::Block(block) => block.stops(),
                RowViews::Setting(setting) => vec![super::view(setting.control.view())],
                RowViews::Table(pane) => pane.stops(),
            })
            .collect()
    }

    /// The view that takes the keyboard under this accessibility
    /// identifier, when it is enabled.
    pub(super) fn enabled_stop(&self, identifier: &str) -> Option<Retained<NSView>> {
        self.stops().into_iter().find(|stop| {
            stop.accessibilityIdentifier()
                .is_some_and(|name| name.to_string() == identifier)
                && stop
                    .downcast_ref::<NSControl>()
                    .is_none_or(NSControl::isEnabled)
        })
    }

    /// The first field to type in, for a page that the user came to with
    /// the button that goes on.
    pub(super) fn first_text(&self) -> Option<Retained<NSView>> {
        self.stops().into_iter().find(|stop| {
            stop.downcast_ref::<NSTextField>()
                .is_some_and(|field| field.isEnabled())
        })
    }

    /// Where the keyboard is on this page.
    pub(super) fn focus(&self, window: &NSWindow) -> Option<Focus> {
        let focused = window.firstResponder()?.downcast::<NSView>().ok()?;
        let stop = self
            .stops()
            .into_iter()
            .find(|stop| focused.isDescendantOf(stop))?;
        let identifier = stop.accessibilityIdentifier()?.to_string();
        let edit = self.settings().find_map(|setting| match &setting.control {
            ControlView::Text { field, settled } if is_same(field, &stop) => Some(Edit {
                settled: settled.borrow().clone(),
                typed: field.stringValue().to_string(),
                selection: field.currentEditor().map(|editor| editor.selectedRange()),
            }),
            _ => None,
        });
        let edit = edit.or_else(|| {
            let field = self
                .panes()
                .filter_map(TablePane::own_field)
                .find(|field| is_same(field, &stop))?;
            // Every change of a search is reported at once.
            let typed = field.stringValue().to_string();
            Some(Edit {
                settled: typed.clone(),
                typed,
                selection: field.currentEditor().map(|editor| editor.selectedRange()),
            })
        });
        Some(Focus { identifier, edit })
    }

    /// Give the keyboard, and the edit, to the same control of these views.
    pub(super) fn restore_focus(&self, window: &NSWindow, focus: Focus, answered: bool) {
        let Some(stop) = self.stops().into_iter().find(|stop| {
            stop.accessibilityIdentifier()
                .is_some_and(|identifier| identifier.to_string() == focus.identifier)
        }) else {
            return;
        };
        window.makeFirstResponder(Some(&stop));
        let Some(edit) = focus.edit else {
            return;
        };
        for setting in self.settings() {
            if let ControlView::Text { field, settled } = &setting.control
                && is_same(field, &stop)
            {
                // The form does not know this text yet.
                if !answered || edit.typed != edit.settled {
                    settled.replace(edit.settled.clone());
                    field.setStringValue(&text(&edit.typed));
                }
                edit.select(field);
            }
        }
        for pane in self.panes() {
            if let Some(field) = pane.own_field()
                && is_same(field, &stop)
            {
                if !answered {
                    pane.restore_query(&edit.settled, &edit.typed);
                }
                edit.select(field);
            }
        }
    }
}

fn is_table(views: &RowViews) -> bool {
    matches!(views, RowViews::Table(_))
}

fn is_disclosure(views: &RowViews) -> bool {
    matches!(views, RowViews::Block(block) if block.is_disclosure())
}

impl Edit {
    /// Select in `field` what was selected in the field before it.
    fn select(&self, field: &NSTextField) {
        if let Some(editor) = field.currentEditor()
            && let Some(selection) = self.selection
            && field.stringValue().to_string() == self.typed
        {
            editor.setSelectedRange(selection);
        }
    }
}

/// Make a heading of `label` for VoiceOver. It does not read the text of an
/// element with this role, only its name.
fn name_heading(label: &NSTextField) {
    // AppKit names this role from macOS 26; VoiceOver knows it before.
    label.setAccessibilityRole(Some(&text("AXHeading")));
    label.setAccessibilityLabel(Some(&label.stringValue()));
}

fn is_heading(label: &NSTextField) -> bool {
    label
        .accessibilityRole()
        .is_some_and(|role| role.to_string() == "AXHeading")
}

impl Labels {
    pub(super) fn new(mtm: MainThreadMarker) -> Self {
        let label = |size: f64, color: &NSColor| {
            let label = NSTextField::wrappingLabelWithString(&text(""), mtm);
            label.setSelectable(false);
            label.setFont(Some(&NSFont::systemFontOfSize(size)));
            label.setTextColor(Some(color));
            label.setHidden(true);
            label
        };
        Self {
            title: label(NSFont::systemFontSize(), &NSColor::labelColor()),
            detail: label(
                NSFont::smallSystemFontSize(),
                &NSColor::secondaryLabelColor(),
            ),
        }
    }

    /// Bold, and a heading to VoiceOver.
    pub(super) fn make_heading(&self) {
        let bold = NSFont::boldSystemFontOfSize(NSFont::systemFontSize());
        self.title.setFont(Some(&bold));
        name_heading(&self.title);
    }

    fn add_to(&self, parent: &NSView) {
        for view in self.views() {
            parent.addSubview(&view);
        }
    }

    pub(super) fn views(&self) -> [Retained<NSView>; 2] {
        [super::view(&self.title), super::view(&self.detail)]
    }

    fn apply(&self, row: &Row) -> bool {
        let (title, detail) = if row.enabled {
            (NSColor::labelColor(), NSColor::secondaryLabelColor())
        } else {
            let disabled = NSColor::disabledControlTextColor();
            (disabled.clone(), disabled)
        };
        self.title.setTextColor(Some(&title));
        self.detail.setTextColor(Some(&detail));
        self.set(&row.label, &row.detail)
    }

    /// True when a text changed.
    pub(super) fn set(&self, title: &str, detail: &str) -> bool {
        let mut changed = false;
        for (label, value) in [(&self.title, title), (&self.detail, detail)] {
            if label.stringValue().to_string() != value {
                label.setStringValue(&text(value));
                if is_heading(label) {
                    name_heading(label);
                }
                changed = true;
            }
            label.setHidden(value.is_empty());
        }
        changed
    }

    /// The bottom of the texts, which start at `top`.
    pub(super) fn lay_out(&self, left: f64, top: f64, width: f64) -> f64 {
        let mut bottom = top;
        for label in [&self.title, &self.detail] {
            if label.isHidden() {
                continue;
            }
            if bottom > top {
                bottom += UNDER_LABEL;
            }
            let height = text_size(label, width).height;
            place(label, rect(left, bottom, width, height));
            bottom += height;
        }
        bottom
    }

    /// The title alone. Returns its bottom.
    pub(super) fn lay_out_title(&self, left: f64, top: f64, width: f64) -> f64 {
        let height = text_size(&self.title, width).height;
        place(&self.title, rect(left, top, width, height));
        top + height
    }

    /// The explanation alone, where it does not stand under the title.
    pub(super) fn lay_out_detail(&self, left: f64, top: f64, width: f64) -> f64 {
        if self.detail.isHidden() {
            return top;
        }
        let height = text_size(&self.detail, width).height;
        place(&self.detail, rect(left, top, width, height));
        top + height
    }

    pub(super) fn height(&self, width: f64) -> f64 {
        let shown = [&self.title, &self.detail].map(|label| !label.isHidden());
        let heights = [&self.title, &self.detail]
            .into_iter()
            .filter(|label| !label.isHidden())
            .map(|label| text_size(label, width).height)
            .sum::<f64>();
        heights
            + if shown == [true, true] {
                UNDER_LABEL
            } else {
                0.0
            }
    }

    fn first_line(&self) -> Option<&NSTextField> {
        [&self.title, &self.detail]
            .into_iter()
            .find(|label| !label.isHidden())
            .map(|label| &**label)
    }
}

impl Setting {
    fn new(host: &FormHost, row: &Row) -> Self {
        let control = ControlView::new(host, &row.control);
        let view = control.view();
        view.setTag(tag_of(row.key));
        view.setAccessibilityIdentifier(Some(&text(&format!("row.{}", row.key))));
        Self {
            key: row.key,
            labels: Labels::new(host.mtm()),
            control,
        }
    }

    fn fits(&self, row: &Row) -> bool {
        self.key == row.key
            && matches!(
                (&self.control, &row.control),
                (ControlView::Toggle(_), Control::Toggle(_))
                    | (ControlView::Choice { .. }, Control::Choice { .. })
                    | (ControlView::Button(_), Control::Button { .. })
                    | (ControlView::Text { .. }, Control::Text { .. })
            )
    }

    fn apply(&self, row: &Row, answered: bool) -> bool {
        let moved = self.labels.apply(row) | self.control.apply(&row.control, answered);
        let view = self.control.view();
        if view.isEnabled() != row.enabled {
            view.setEnabled(row.enabled);
        }
        // The label and the explanation stand apart from the control.
        // Say them with it. A button keeps its own title too.
        let label = match (&row.control, row.label.is_empty()) {
            (Control::Button { title }, true) => title.clone(),
            (Control::Button { title }, false) => format!("{}, {title}", row.label),
            _ => row.label.clone(),
        };
        view.setAccessibilityLabel(Some(&text(&label)));
        view.setAccessibilityHelp(
            (!row.detail.is_empty())
                .then(|| text(&row.detail))
                .as_deref(),
        );
        moved
    }

    /// Lay the row out from `top` down. Returns its height.
    fn lay_out(&self, left: f64, top: f64, width: f64) -> f64 {
        let view = self.control.view();
        let natural = view.intrinsicContentSize();
        let share = (width * CONTROL_SHARE).floor();
        let label = text_size(&self.labels.title, 10_000.0).width + BESIDE_CONTROL;
        let wide = (width * WIDE_SHARE).min(width - label).floor().max(share);
        let size = match &self.control {
            ControlView::Text { .. } => NSSize::new(share, natural.height),
            _ => NSSize::new(natural.width.ceil().min(wide), natural.height),
        };
        let beside = (width - size.width - BESIDE_CONTROL).max(0.0);
        let texts = self.labels.height(beside);
        // The control stands on the first line of the text: how far below
        // the top of the text it begins. A tall control begins above it.
        let first = self.labels.first_line();
        let offset = match first {
            Some(label) if !matches!(self.control, ControlView::Toggle(_)) => {
                place(label, rect(left, top, beside, label.frame().size.height));
                place(view, rect(left, top, size.width, size.height));
                label.firstBaselineOffsetFromTop() - view.firstBaselineOffsetFromTop()
            }
            Some(label) => (text_size(label, 10_000.0).height - size.height) / 2.0,
            None => (texts - size.height) / 2.0,
        };
        let above = (-offset).max(0.0);
        let content = above + texts.max(offset + size.height);
        let height = (content + 2.0 * ROW_SPACE).max(ROW_LEAST).ceil();
        let text_top = (top + (height - content) / 2.0 + above).round();
        self.labels.lay_out(left, text_top, beside);
        place(
            view,
            rect(
                left + width - size.width,
                (text_top + offset).round(),
                size.width,
                size.height,
            ),
        );
        height
    }

    fn is(&self, control: &NSControl) -> bool {
        is_same(self.control.view(), control)
    }

    /// The event of a text that differs from the settled one.
    fn take_edit(&self) -> Option<FormEvent> {
        let ControlView::Text { field, settled } = &self.control else {
            return None;
        };
        let typed = field.stringValue().to_string();
        if typed == *settled.borrow() {
            return None;
        }
        settled.replace(typed.clone());
        Some(FormEvent::Edit {
            row: self.key,
            text: typed,
        })
    }
}

impl ControlView {
    fn new(host: &FormHost, control: &Control) -> Self {
        let mtm = host.mtm();
        // SAFETY: The host outlives the window's use of these controls,
        // which hold it weakly. Each action takes a sender of the class it
        // is installed on.
        unsafe {
            match control {
                Control::Toggle(_) => {
                    let switch = NSSwitch::new(mtm);
                    switch.setControlSize(NSControlSize::Mini);
                    switch.setTarget(Some(host));
                    switch.setAction(Some(sel!(formToggle:)));
                    Self::Toggle(switch)
                }
                Control::Choice { .. } => {
                    let button = Retained::into_super(ChoiceButton::new(mtm));
                    button.setTarget(Some(host));
                    button.setAction(Some(sel!(formChoose:)));
                    // The end of a path says more than its middle.
                    button.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
                    Self::Choice {
                        button,
                        options: RefCell::new(Vec::new()),
                    }
                }
                Control::Text { .. } => {
                    let field = NSTextField::textFieldWithString(&text(""), mtm);
                    field.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
                    field.setDelegate(Some(ProtocolObject::from_ref(host)));
                    Self::Text {
                        field,
                        settled: RefCell::new(String::new()),
                    }
                }
                // The others have views of their own.
                _ => Self::Button(NSButton::buttonWithTitle_target_action(
                    &text(""),
                    Some(host),
                    Some(sel!(formPress:)),
                    mtm,
                )),
            }
        }
    }

    fn view(&self) -> &NSControl {
        match self {
            Self::Toggle(view) => view,
            Self::Choice { button, .. } => button,
            Self::Button(view) => view,
            Self::Text { field, .. } => field,
        }
    }

    fn apply(&self, control: &Control, answered: bool) -> bool {
        match (self, control) {
            (Self::Toggle(switch), Control::Toggle(on)) => {
                let state = if *on {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                };
                if switch.state() != state {
                    switch.setState(state);
                }
                false
            }
            (
                Self::Choice { button, options },
                Control::Choice {
                    options: new,
                    selected,
                },
            ) => {
                let changed = *options.borrow() != *new;
                if changed {
                    options.replace(new.clone());
                    set_options(button, new);
                }
                let selected = isize::try_from(*selected)
                    .ok()
                    .filter(|selected| *selected < button.numberOfItems());
                choose(button, selected);
                changed
            }
            (Self::Button(button), Control::Button { title }) => {
                let changed = button.title().to_string() != *title;
                if changed {
                    button.setTitle(&text(title));
                }
                changed
            }
            (Self::Text { field, settled }, Control::Text { value, hint, .. }) => {
                let unfinished = field.stringValue().to_string() != *settled.borrow();
                if answered && !unfinished && *settled.borrow() != *value {
                    field.setStringValue(&text(value));
                    settled.replace(value.clone());
                }
                if field
                    .placeholderString()
                    .is_none_or(|old| old.to_string() != *hint)
                {
                    field.setPlaceholderString(Some(&text(hint)));
                }
                false
            }
            _ => false,
        }
    }
}

define_class!(
    // SAFETY: NSPopUpButtonCell has no subclassing requirements.
    #[unsafe(super = NSPopUpButtonCell)]
    #[thread_kind = MainThreadOnly]
    struct ChoiceCell;

    impl ChoiceCell {
        /// AppKit takes the spoken value from the menu alone.
        #[unsafe(method_id(accessibilityValue))]
        fn value(&self) -> Option<Retained<AnyObject>> {
            if self.usesItemFromMenu() {
                // SAFETY: This is the signature of the method in NSCell.
                return unsafe { msg_send![super(self), accessibilityValue] };
            }
            self.menuItem()
                .map(|item| Retained::into_super(Retained::into_super(item.title())))
        }
    }
);

define_class!(
    // SAFETY: NSPopUpButton has no subclassing requirements. Its cell is of a
    // subclass of the class that it has by itself.
    #[unsafe(super = NSPopUpButton)]
    #[thread_kind = MainThreadOnly]
    struct ChoiceButton;

    impl ChoiceButton {
        #[unsafe(method(cellClass))]
        fn cell_class() -> Option<&'static AnyClass> {
            Some(ChoiceCell::class())
        }
    }
);

impl ChoiceButton {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let frame = rect(0.0, 0.0, 120.0, 25.0);
        // SAFETY: This is the designated initializer of NSPopUpButton.
        unsafe {
            msg_send![super(Self::alloc(mtm).set_ivars(())), initWithFrame: frame, pullsDown: false]
        }
    }
}

/// Choose the item at `index`. A pop-up without a chosen item is empty, so
/// with `None` it shows a title that is not in its menu.
fn choose(button: &NSPopUpButton, index: Option<isize>) {
    let cell = button
        .cell()
        .and_then(|cell| cell.downcast::<NSPopUpButtonCell>().ok());
    let Some(cell) = cell else {
        return;
    };
    if let Some(index) = index {
        if !cell.usesItemFromMenu() {
            cell.setUsesItemFromMenu(true);
            // The title follows only a change of the chosen item.
            button.selectItemAtIndex(-1);
        }
        if button.indexOfSelectedItem() != index {
            button.selectItemAtIndex(index);
        }
        return;
    }
    if button.indexOfSelectedItem() != -1 {
        button.selectItemAtIndex(-1);
    }
    if cell.usesItemFromMenu() {
        cell.setUsesItemFromMenu(false);
        let item = NSMenuItem::new(button.mtm());
        item.setTitle(&text(NOT_CHOSEN));
        cell.setMenuItem(Some(&item));
    }
}

/// Fill a pop-up with `options`. `addItemWithTitle:` drops a title that is
/// there already, so this goes through the menu.
pub(super) fn set_options(button: &NSPopUpButton, options: &[String]) {
    button.removeAllItems();
    let Some(menu) = button.menu() else {
        return;
    };
    for option in options {
        let item = NSMenuItem::new(button.mtm());
        item.setTitle(&text(option));
        menu.addItem(&item);
    }
}

/// The surface behind a group.
fn back(mtm: MainThreadMarker) -> Retained<NSBox> {
    let back = NSBox::new(mtm);
    back.setBoxType(NSBoxType::Primary);
    back.setTitlePosition(NSTitlePosition::NoTitle);
    back.setAccessibilityElement(false);
    back
}

fn line(mtm: MainThreadMarker) -> Retained<NSBox> {
    let line = NSBox::new(mtm);
    line.setBoxType(NSBoxType::Separator);
    line.setAccessibilityElement(false);
    line
}

/// Put what `view` draws in `rect`. Some controls draw smaller than their
/// frame.
pub(super) fn place(view: &NSView, rect: NSRect) {
    let frame = view.frameForAlignmentRect(rect);
    if view.frame() != frame {
        view.setFrame(frame);
    }
}

fn is_same(one: &NSView, other: &NSView) -> bool {
    std::ptr::eq(one, other)
}

/// The size of a label's text, wrapped at `width`. A label is a little
/// wider than its text, and wraps at its own width.
pub(super) fn text_size(label: &NSTextField, width: f64) -> NSSize {
    let bounds = label.frameForAlignmentRect(rect(0.0, 0.0, width, 100_000.0));
    let size = label.cell().map_or(NSSize::ZERO, |cell| {
        cell.cellSizeForBounds(rect(0.0, 0.0, bounds.size.width, 100_000.0))
    });
    NSSize::new(size.width.ceil(), size.height.ceil())
}
